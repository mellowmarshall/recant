//! Run-time indexes and constant global tables (#361) on the trusted
//! side: the fixture's `lookup` (`t[i & 7]`) and the workload suite's
//! table-driven CRC-32 of a block (`crc32::update_block`) are certified by
//! the whole-program `lift` certificate with the data memory (the index
//! bounds proven by its `oob` claim), by `lift-mem` (the table's words
//! and base), and (#368) by the structural check (a value and a bound
//! lemma per load) and `lift-sim` (segments with the data memory).
//! The near misses: an index bound one too large and an MXOR one word off
//! are refuted, and a changed table entry is refused by the layout rule.

use crate::support::tables_ir::{
    NARROW_TAKEN, NOT_DEFINITIVE, global_def, global_ir, lookup_ir, narrow_ir, stored_ir,
};
use crate::support::{arrays_ir, demangled, prove, z3};
use recant_lift::Lifted;
use recant_lift::ops;
use recant_smt::cert::{Certificate, Claim, LiftError, Outcome};
use recant_smt::cert_lift::{self, Io};
use recant_smt::llvm_ir::{self, Func};
use recant_smt::llvm_mem;
use recant_smt::smtlib::{Script, Sort};
use recant_smt::{lift_mem, lift_struct, sim_lift};
use recant_syntax::ast::{BinOp, Expr, ExprKind, MemOp, Stmt, StmtKind};

/// The checker's reading and the lifted program of `path` in `text`
/// (a Rust path of the fixture, or a symbol).
fn both_in(text: &str, path: &str) -> (Func, Lifted) {
    let sym = llvm_ir::defines(text)
        .into_iter()
        .find(|s| s == path || demangled(s) == path)
        .unwrap_or_else(|| panic!("no symbol for {path}"));
    let f = llvm_ir::read(text, &sym).unwrap_or_else(|e| panic!("{path}: {e}"));
    let l = recant_lift::lift(text, &sym).unwrap_or_else(|e| panic!("{path}: {e}"));
    (f, l)
}

fn lift(f: &Func, l: &Lifted, what: &str) -> Certificate {
    let c = l.checked().expect("checked");
    cert_lift::lift(f, &c, &Io::of(l), what).unwrap_or_else(|e| panic!("{what}: {e}"))
}

/// `t[i & mask] ^ u[0]`: the lookup with a second array after it, so an
/// index past `t` stays inside the data memory.
fn two_ir(mask: u32) -> String {
    format!(
        "target datalayout = \"e-m:e-p270:32:32-p271:32:32-p272:64:64-i64:64-i128:128-f80:128-n8:16:32:64-S128\"\ndefine noundef i32 @f(ptr noalias noundef readonly align 4 dereferenceable(32) %t, ptr noalias noundef readonly align 4 dereferenceable(32) %u, i32 noundef %i) {{\nstart:\n  %y = load i32, ptr %u, align 4\n  %m = and i32 %i, {mask}\n  %k = zext nneg i32 %m to i64\n  %p = getelementptr inbounds nuw [4 x i8], ptr %t, i64 %k\n  %x = load i32, ptr %p, align 4\n  %r = xor i32 %x, %y\n  ret i32 %r\n}}\n"
    )
}

/// rustc's data layout line (#509: one for every function).
const LAYOUT: &str = "target datalayout = \"e-m:e-p270:32:32-p271:32:32-p272:64:64-i64:64-i128:128-f80:128-n8:16:32:64-S128\"";

/// The two-array lookup with the load on one arm of a branch
/// (`branch`), or after a phi of the index (`phi`), so the out-of-bounds
/// load is in no entry block.
fn shaped_ir(shape: &str, mask: u32) -> String {
    let head = "define noundef i32 @f(ptr noalias noundef readonly align 4 dereferenceable(32) %t, ptr noalias noundef readonly align 4 dereferenceable(32) %u, i32 noundef %i) {\nstart:\n  %y = load i32, ptr %u, align 4\n  %c = icmp ult i32 %i, 100\n  br i1 %c, label %a, label %j\n";
    let load = |q: &str| {
        format!(
            "  %m = and i32 %{q}, {mask}\n  %k = zext nneg i32 %m to i64\n  %p = getelementptr inbounds nuw [4 x i8], ptr %t, i64 %k\n  %x = load i32, ptr %p, align 4\n"
        )
    };
    let body = match shape {
        "branch" => format!(
            "a:\n{}  br label %j\nj:\n  %v = phi i32 [ %x, %a ], [ 0, %start ]\n  %r = xor i32 %v, %y\n  ret i32 %r\n",
            load("i")
        ),
        _ => format!(
            "a:\n  %h = add i32 %i, 1\n  br label %j\nj:\n  %q = phi i32 [ %h, %a ], [ %i, %start ]\n{}  %r = xor i32 %x, %y\n  ret i32 %r\n",
            load("q")
        ),
    };
    format!("{LAYOUT}\n{head}{body}}}\n")
}

/// The checker's own refusals of #361: a run-time index into an array the
/// function stores (`t[i & 7]` read, then `t[7]` stored: the wrapper's
/// load moves would zero the stored word before the body reads it), and a
/// constant global whose initializer is not definitive.
#[test]
fn the_checker_refuses_stored_and_non_definitive_arrays() {
    let e = llvm_ir::read(&stored_ir(), "f").expect_err("refused");
    assert!(e.contains("which the function stores"), "{e}");
    let f = llvm_ir::read(&global_ir(&global_def("")), "f").expect("a definitive table");
    let init = f.memory.and_then(|m| m.arrays[0].init.clone());
    assert_eq!(init, Some(vec![0x0101_0101; 8]));
    // since #509 the gate refuses such a definition line first (#361's
    // rule stays as a second line behind it)
    for attr in NOT_DEFINITIVE {
        let e = llvm_ir::read(&global_ir(&global_def(attr)), "f").expect_err(attr);
        let gated =
            format!("the definition of `@G`: a line of no allowed shape: `@G = {attr} constant");
        assert!(e.contains(&gated), "{attr}: {e}");
    }
}

const KERNELS: [&str; 3] = [
    "arrays::lookup",
    "arrays::crc32::update_block",
    "arrays::aes128::sub_bytes_table",
];

/// The structural check and `lift-sim` model the data memory (#368): each
/// kernel passes the structural check with a value and a bound lemma per
/// run-time load (one per distinct query), and its `lift-sim` query reads the data memory.
#[test]
fn the_scalar_certificates_take_run_time_loads() {
    for path in KERNELS {
        let (f, l) = both_in(arrays_ir(), path);
        let m = f.memory.as_ref().expect("memory");
        assert!(m.indexed, "{path}");
        let found = lift_struct::check(&f, &l).unwrap_or_else(|e| panic!("{path}: {e}"));
        let named = |n: &str| found.lemmas.iter().filter(|c| c.name == n).count();
        assert!(named("lift-rule load bound") >= 1, "{path}");
        assert!(named("lift-rule load") >= 1, "{path}");
        let c = sim_lift::lift(&f, &l, path).unwrap_or_else(|e| panic!("{path}: {e}"));
        assert!(c.query.contains("(declare-const data "), "{path}");
    }
    let (f, _) = both_in(arrays_ir(), "arrays::crc32::update_block");
    let m = f.memory.expect("memory");
    let table = &m.arrays[1];
    assert_eq!((table.base, table.bytes, m.msize), (8, 1024, 264));
    assert_eq!(table.init.as_ref().map(|t| t[1]), Some(0x7707_3096));
}

#[test]
#[ignore = "needs Z3: scripts/smt/setup.sh"]
fn table_kernels_are_certified() {
    let z3 = z3();
    for path in KERNELS {
        let (f, l) = both_in(arrays_ir(), path);
        let structural = lift_struct::certificate(&f, &l, path).expect("structural");
        for c in [
            lift(&f, &l, path),
            lift_mem::wrapper(&f, &l, path).expect("lift-mem"),
            sim_lift::lift(&f, &l, path).expect("lift-sim"),
        ]
        .into_iter()
        .chain(structural.lemmas)
        {
            let v = prove(&z3, &c).unwrap_or_else(|e| panic!("{path}: {e}"));
            println!(
                "{path} {:?} {}: {:?} in {:.2} s, rlimit {}",
                c.claim, c.name, v.outcome, v.secs, v.rlimit
            );
            assert!(
                matches!(v.outcome, Outcome::Proved),
                "{path} {:?} {}: {:?}",
                c.claim,
                c.name,
                v.outcome
            );
        }
    }
}

/// `l` with the address of each run-time MXOR of its scalar `main` (and
/// of the wrapped `main`, which inlines it), and with `updates` each
/// update's expression too, changed by `change`: a lifter that wrote them
/// so.
fn readdressed(l: &Lifted, updates: bool, change: impl Fn(&mut Expr)) -> Lifted {
    let mut l = l.clone();
    fn stmts(body: &mut [Stmt], updates: bool, change: &dyn Fn(&mut Expr)) {
        for s in body {
            match &mut s.kind {
                StmtKind::Mem { e, .. } if !matches!(e.kind, ExprKind::Lit(_)) => change(e),
                StmtKind::Update { e, .. } if updates => change(e),
                StmtKind::If { t, f, .. } => {
                    stmts(t, updates, change);
                    stmts(f, updates, change);
                }
                _ => {}
            }
        }
    }
    let edit = |p: &mut recant_syntax::ast::Program| {
        for proc in p.procs.iter_mut().filter(|p| p.name.text == "main") {
            stmts(&mut proc.body, updates, &change);
        }
    };
    edit(&mut l.program);
    l.module = recant_mir::lower::lower(&l.program).expect("lowers");
    let w = l.memory.as_mut().expect("memory");
    edit(&mut w.program);
    w.module = recant_mir::lower::lower(&w.program).expect("lowers");
    l
}

fn refuted(c: &Certificate, what: &str) {
    let v = prove(&z3(), c).expect("ran");
    assert!(
        matches!(v.outcome, Outcome::Refuted(_)),
        "{what}: {:?}",
        v.outcome
    );
}

/// Each literal `from` in `e` replaced by `to`.
pub(crate) fn relit(e: &mut Expr, from: u32, to: u32) {
    match &mut e.kind {
        ExprKind::Lit(v) if *v == from => *v = to,
        ExprKind::Bin(_, a, b) => {
            relit(a, from, to);
            relit(b, from, to);
        }
        ExprKind::Not(a) | ExprKind::Shift(_, a, _) => relit(a, from, to),
        _ => {}
    }
}

/// The near misses. An index bound one too large: the checker's reading
/// of `t[i & 8]` against a program reading `m[i & 8]` (the lifter itself
/// refuses it) is refuted by the `oob` claim. An MXOR one word off
/// (`m[9 + x]` for the table at word 8) is refuted. A table entry changed
/// (the lifter's words, or the module's initializer) is refused by
/// `lift-mem`'s layout rule. A store at a run-time index is read by both
/// readers (#387).
#[test]
#[ignore = "needs Z3: scripts/smt/setup.sh"]
fn near_misses_of_run_time_loads_are_refuted() {
    let (f7, l7) = both_in(&lookup_ir(7), "f");
    let wide = readdressed(&l7, true, |e| relit(e, 7, 8));
    let f8 = llvm_ir::read(&lookup_ir(8), "f").expect("the checker reads it");
    refuted(&lift(&f8, &wide, "bound 8"), "bound 8");
    // past `t` into `u`, inside msize: the R-MIR run does not stop, both
    // runs read the same word, and only the bound claim `oob` refutes it
    let (g7, m7) = both_in(&two_ir(7), "f");
    let g8 = llvm_ir::read(&two_ir(8), "f").expect("the checker reads it");
    assert_eq!(g8.memory.as_ref().map(|m| m.msize), Some(16));
    let into = readdressed(&m7, true, |e| relit(e, 7, 8));
    refuted(
        &lift(&g8, &into, "into the next array"),
        "into the next array",
    );
    let v = prove(&z3(), &lift(&g7, &m7, "two")).expect("ran");
    assert!(matches!(v.outcome, Outcome::Proved), "two: {:?}", v.outcome);
    // the same overflow with the load on a branch, and after a phi: the
    // bound is claimed wherever the load runs, not only in the entry
    for shape in ["branch", "phi"] {
        let (s7, n7) = both_in(&shaped_ir(shape, 7), "f");
        let v = prove(&z3(), &lift(&s7, &n7, shape)).expect("ran");
        assert!(
            matches!(v.outcome, Outcome::Proved),
            "{shape}: {:?}",
            v.outcome
        );
        let s8 = llvm_ir::read(&shaped_ir(shape, 8), "f").expect("the checker reads it");
        let into = readdressed(&n7, true, |e| relit(e, 7, 8));
        assert_ne!(into.module, n7.module, "{shape}: the mask changed");
        refuted(
            &lift(&s8, &into, &format!("{shape} into the next array")),
            shape,
        );
    }
    refuted(&lift(&f7, &wide, "bound 8 on mask 7"), "bound 8 on mask 7");
    assert_ne!(wide.module, l7.module, "the mask changed");
    let (f, l) = both_in(arrays_ir(), "arrays::crc32::update_block");
    let off = readdressed(&l, false, |e| relit(e, 8, 9));
    refuted(&lift(&f, &off, "off by one"), "off by one");
    let mut changed = l.clone();
    let w = changed.memory.as_mut().expect("memory");
    w.memory.arrays[1].init.as_mut().expect("table")[7] ^= 1;
    let e = lift_mem::wrapper(&f, &changed, "entry").expect_err("refused");
    assert!(e.to_string().contains("is not the checker's"), "{e}");
    let text = arrays_ir();
    let at = text.find("crc325TABLE = ").expect("the table");
    let quote = at + text[at..].find("c\"").expect("bytes") + 2;
    let mut flipped = text.to_string();
    assert_eq!(&text[quote..quote + 3], "\\00");
    flipped.replace_range(quote..quote + 3, "\\01");
    let (g, _) = both_in(&flipped, "arrays::crc32::update_block");
    let e = lift_mem::wrapper(&g, &l, "initializer").expect_err("refused");
    assert!(e.to_string().contains("is not the checker's"), "{e}");
    let store = lookup_ir(7).replace("readonly ", "").replace(
        "  %x = load i32, ptr %p, align 4\n  ret i32 %x",
        "  store i32 %i, ptr %p, align 4\n  ret i32 %i",
    );
    // a store at a run-time index: both readers read it (#387, `stores`)
    assert!(llvm_ir::read(&store, "f").is_ok());
    assert!(recant_lift::lift(&store, "f").is_ok());
}

/// `l` with each run-time MXOR of its scalar `main` changed by `change`
/// (its operator and variable): a lifter that wrote it so.
fn remem(l: &Lifted, change: impl Fn(&mut MemOp, &mut String)) -> Lifted {
    let mut l = l.clone();
    for proc in l.program.procs.iter_mut().filter(|p| p.name.text == "main") {
        for s in &mut proc.body {
            if let StmtKind::Mem { op, x, .. } = &mut s.kind {
                change(op, &mut x.text);
            }
        }
    }
    l.module = recant_mir::lower::lower(&l.program).expect("lowers");
    l
}

/// The near misses of the structural check and `lift-sim` with the data
/// memory (#368). The overflow into the next array (the checker's reading
/// of `t[i & 8]`, a program reading `m[i & 8]`, inside msize): the
/// structural check's bound lemma and `lift-sim`'s `oob` claim are refuted,
/// while every other lemma proves. The MXOR one word off: the structural
/// check refuses it (not the rule's instance), `lift-sim` is refuted. An
/// EXCH for the MXOR, and an MXOR into the output variable: both refused.
#[test]
#[ignore = "needs Z3: scripts/smt/setup.sh"]
fn near_misses_of_the_scalar_certificates_are_refuted() {
    let (_, m7) = both_in(&two_ir(7), "f");
    let g8 = llvm_ir::read(&two_ir(8), "f").expect("the checker reads it");
    let mut into = m7.clone();
    let edit_updates = |p: &mut recant_syntax::ast::Program| {
        for proc in p.procs.iter_mut().filter(|p| p.name.text == "main") {
            for s in &mut proc.body {
                if let StmtKind::Update { e, .. } = &mut s.kind {
                    relit(e, 7, 8);
                }
            }
        }
    };
    edit_updates(&mut into.program);
    into.module = recant_mir::lower::lower(&into.program).expect("lowers");
    let w = into.memory.as_mut().expect("memory");
    edit_updates(&mut w.program);
    w.module = recant_mir::lower::lower(&w.program).expect("lowers");
    let found = lift_struct::check(&g8, &into).expect("the structure holds");
    let z3 = z3();
    for c in &found.lemmas {
        let v = prove(&z3, c).expect("ran");
        let bound = c.name == "lift-rule load bound";
        let ok = match bound {
            true => matches!(v.outcome, Outcome::Refuted(_)),
            false => matches!(v.outcome, Outcome::Proved),
        };
        assert!(ok, "{}: {:?}", c.name, v.outcome);
    }
    assert!(
        found
            .lemmas
            .iter()
            .any(|c| c.name == "lift-rule load bound")
    );
    let sim = sim_lift::lift(&g8, &into, "into").expect("lift-sim");
    refuted(&sim, "lift-sim into the next array");
    let (f, l) = both_in(arrays_ir(), "arrays::crc32::update_block");
    let off = readdressed(&l, false, |e| relit(e, 8, 9));
    let e = lift_struct::check(&f, &off).expect_err("refused");
    assert!(e.contains("not its rule load's instance"), "{e}");
    refuted(
        &sim_lift::lift(&f, &off, "off").expect("lift-sim"),
        "lift-sim off by one",
    );
    let (g7, _) = both_in(&two_ir(7), "f");
    let exch = remem(&m7, |op, _| *op = MemOp::Exch);
    let e = lift_struct::check(&g7, &exch).expect_err("refused");
    assert!(e.contains("not its rule load's instance"), "{e}");
    match sim_lift::lift(&g7, &exch, "exch") {
        Err(LiftError::Refused(e)) => assert!(e.contains("exchanges a word"), "{e}"),
        other => panic!("exch: {other:?}"),
    }
    let out = m7.program.vars[m7.outputs[0]].text.clone();
    // the address reads the output: 0 in the compute half, so it reads
    // the right word, but `r` in the uncompute half, so its ancilla is not
    // cleared (`m[x + r]`): refused at the split, refuted by `lift`
    let plus_out = readdressed(&m7, false, |e| {
        *e = ops::bin(BinOp::Add, e.clone(), ops::var(&out));
    });
    assert_ne!(plus_out.module, m7.module, "the address changed");
    match sim_lift::lift(&g7, &plus_out, "x + out") {
        Err(LiftError::Refused(e)) => assert!(e.contains("outside its copy"), "{e}"),
        other => panic!("x + out: {other:?}"),
    }
    refuted(&lift(&g7, &plus_out, "x + out"), "lift x + out");
    let into_out = remem(&m7, |_, x| *x = out.clone());
    assert!(lift_struct::check(&g7, &into_out).is_err());
    // Since #683 allows `out ^= m[addr]` as a forwarded-load copy statement,
    // writing `out` with an MXOR in the compute half AND at the copy is refused
    // as changing the output twice.
    match sim_lift::lift(&g7, &into_out, "out") {
        Err(LiftError::Refused(e)) => assert!(e.contains("an output is changed twice"), "{e}"),
        other => panic!("out: {other:?}"),
    }
}

/// The checker's own refusals of narrow and offset run-time loads (#368):
/// a step that is not the load's width, and a misaligned offset. The
/// forms it takes read their array's width and element offset, with the
/// layout's premise on a narrow parameter array.
#[test]
fn the_checker_reads_narrow_and_offset_loads() {
    let e = llvm_ir::read(&narrow_ir("i8", "[4 x i8]", 0, 7), "f").expect_err("refused");
    assert!(e.contains("in steps of 4 bytes"), "{e}");
    let e = llvm_ir::read(&narrow_ir("i16", "[2 x i8]", 1, 3), "f").expect_err("refused");
    assert!(e.contains("at byte 1"), "{e}");
    for ((ty, step, off, mask), (base, len)) in
        NARROW_TAKEN.into_iter().zip([(1, 31), (1, 15), (1, 7)])
    {
        let (f, l) = both_in(&narrow_ir(ty, step, off, mask), "f");
        let load = f.blocks[0].insts.iter().find_map(|i| match i.kind {
            llvm_ir::Kind::Load { base, len, .. } => Some((base, len)),
            _ => None,
        });
        assert_eq!(load, Some((base, len)), "{ty}");
        let c = lift(&f, &l, ty);
        assert_eq!(c.query.contains("pre_narrow_0"), ty != "i32", "{ty}");
    }
}

/// Narrow and offset loads certified (#368): each of [`NARROW_TAKEN`] by
/// `lift`, `lift-sim` and the structural check's lemmas. The near miss:
/// the byte from byte 1 with its index bound one past the 31 bytes left
/// (`i & 31`, the lifter refuses it; read past `t` into `u`, inside
/// msize): `lift`, `lift-sim` and the structural bound lemma are refuted.
#[test]
#[ignore = "needs Z3: scripts/smt/setup.sh"]
fn narrow_and_offset_loads_are_certified() {
    let z3 = z3();
    for (ty, step, off, mask) in NARROW_TAKEN {
        let (f, l) = both_in(&narrow_ir(ty, step, off, mask), "f");
        let structural = lift_struct::certificate(&f, &l, ty).expect("structural");
        let sim = sim_lift::lift(&f, &l, ty).expect("lift-sim");
        for c in [lift(&f, &l, ty), sim].into_iter().chain(structural.lemmas) {
            let v = prove(&z3, &c).expect("ran");
            assert!(
                matches!(v.outcome, Outcome::Proved),
                "{ty} {}: {:?}",
                c.name,
                v.outcome
            );
        }
    }
    let (_, l15) = both_in(&narrow_ir("i8", "i8", 1, 15), "f");
    let f31 = llvm_ir::read(&narrow_ir("i8", "i8", 1, 31), "f").expect("the checker reads it");
    let past = readdressed(&l15, true, |e| relit(e, 15, 31));
    assert_ne!(past.module, l15.module, "the mask changed");
    refuted(&lift(&f31, &past, "past"), "lift past the bytes left");
    refuted(
        &sim_lift::lift(&f31, &past, "past").expect("lift-sim"),
        "lift-sim past",
    );
    let found = lift_struct::check(&f31, &past).expect("the structure holds");
    let bound = found
        .lemmas
        .iter()
        .find(|c| c.name == "lift-rule load bound");
    refuted(bound.expect("a bound lemma"), "the bound lemma past");
}

/// `t[(i +nuw j) & 7] ^ u[0]`: the index is poison when `i + j` wraps.
fn poison_ir() -> String {
    "target datalayout = \"e-m:e-p270:32:32-p271:32:32-p272:64:64-i64:64-i128:128-f80:128-n8:16:32:64-S128\"\ndefine noundef i32 @f(ptr noalias noundef readonly align 4 dereferenceable(32) %t, ptr noalias noundef readonly align 4 dereferenceable(32) %u, i32 noundef %i, i32 noundef %j) {\nstart:\n  %y = load i32, ptr %u, align 4\n  %s = add nuw i32 %i, %j\n  %m = and i32 %s, 7\n  %k = zext nneg i32 %m to i64\n  %p = getelementptr inbounds nuw [4 x i8], ptr %t, i64 %k\n  %x = load i32, ptr %p, align 4\n  %r = xor i32 %x, %y\n  ret i32 %r\n}\n".into()
}

/// A load at a poison index (#368 review): the structural lemmas prove it
/// (a load at a poison index is undefined behaviour, a precondition of
/// that reading), while `lift` and `lift-sim` refute it by the poison half
/// of their `oob` claim (the index wraps when `i + j` does).
#[test]
#[ignore = "needs Z3: scripts/smt/setup.sh"]
fn a_poison_index_is_refuted_by_the_whole_run_certificates() {
    let (f, l) = both_in(&poison_ir(), "f");
    let z3 = z3();
    let found = lift_struct::check(&f, &l).expect("the structure holds");
    for c in &found.lemmas {
        let v = prove(&z3, c).expect("ran");
        assert!(
            matches!(v.outcome, Outcome::Proved),
            "{}: {:?}",
            c.name,
            v.outcome
        );
    }
    refuted(&lift(&f, &l, "poison index"), "lift at a poison index");
    let sim = sim_lift::lift(&f, &l, "poison index").expect("lift-sim");
    refuted(&sim, "lift-sim at a poison index");
}

/// A check of the premises `pre` with the last byte word of `t` (data word
/// 31) equal to `word`: when `allowed`, it is proved when the premises with
/// that word are satisfiable; else, when no memory meeting them has it.
fn word_check(pre: &[(String, String)], word: u32, allowed: bool) -> Certificate {
    let mut s = Script::new();
    s.declare(llvm_mem::DATA, Sort::Mem);
    let w = s.declare("w", Sort::Bv(32));
    s.assert(&format!("(= w (select {} (_ bv31 32)))", llvm_mem::DATA));
    for (n, t) in pre {
        s.assert_named(n, t);
    }
    let at = format!("(= w (_ bv{word} 32))");
    if allowed {
        s.assert(&at);
    }
    let premises = s.clone();
    s.assert(if allowed { "false" } else { &at });
    Certificate {
        claim: Claim::LiftMem,
        name: format!("narrow premise at {word}"),
        query: format!(
            "{}(check-sat)\n(reset)\n{}(check-sat)\n",
            premises.text(),
            s.text()
        ),
        inputs: vec![w],
        lemmas: Vec::new(),
        refine: None,
    }
}

/// The narrow premise (#368 review) bounds each word of a narrow array
/// read at a run-time index at exactly `2^w`: a byte array's word may be
/// 255 (the premises with it are satisfiable), and may not be 256. The
/// same premise is in `lift-mem`'s premises and claim text, beside
/// `pre_word_*`.
#[test]
#[ignore = "needs Z3: scripts/smt/setup.sh"]
fn the_narrow_premise_is_the_layout_bound() {
    let (f, l) = both_in(&narrow_ir("i8", "i8", 1, 15), "f");
    let pre = llvm_mem::narrow(&f, llvm_mem::DATA);
    assert_eq!(pre.len(), 1);
    let z3 = z3();
    // 255 allowed: the premises with it are sat (the check's `false` is unsat)
    let v = prove(&z3, &word_check(&pre, 255, true)).expect("ran");
    assert!(matches!(v.outcome, Outcome::Proved), "255: {:?}", v.outcome);
    // 256 not allowed
    let v = prove(&z3, &word_check(&pre, 256, false)).expect("ran");
    assert!(matches!(v.outcome, Outcome::Proved), "256: {:?}", v.outcome);
    let c = lift_mem::wrapper(&f, &l, "narrow").expect("lift-mem");
    assert!(c.query.contains("pre_narrow_0") && c.query.contains("pre_narrow_, the caller's"));
    let v = prove(&z3, &c).expect("ran");
    assert!(
        matches!(v.outcome, Outcome::Proved),
        "lift-mem: {:?}",
        v.outcome
    );
}

/// #490: mutating the power-of-two region index mask on `load` (`len = 8`,
/// `& 7` -> `& 3` too narrow, `& 15` too wide). Both are refused by
/// `lift_struct`; `& 3` is refuted by `lift` and `lift-sim` (at `i = 4`,
/// `t[0]` is read for `t[4]`); `& 15` forces the backend to re-emit bounds
/// guards (`msize = 8`), whereas the real `& 7` compiles with zero stubs.
#[test]
#[ignore = "needs Z3: scripts/smt/setup.sh"]
fn mutated_power_of_two_load_masks_are_refused_and_refuted() {
    let (f, l) = both_in(&lookup_ir(7), "f");
    let w = l.memory.as_ref().expect("wrapped");
    let real =
        recant_backend::compile_mem(&recant_mir::wf::check(&w.module).expect("wf"), w.msize())
            .expect("compiles");
    assert!(real.stubs().is_empty(), "real & 7 needs no bounds guard");

    let narrow = readdressed(&l, false, |e| relit(e, 7, 3));
    assert!(
        lift_struct::check(&f, &narrow).is_err(),
        "& 3 refused by lift_struct"
    );
    refuted(&lift(&f, &narrow, "load mask & 3"), "lift on & 3");
    refuted(
        &sim_lift::lift(&f, &narrow, "load mask & 3").expect("lift-sim"),
        "lift-sim on & 3",
    );

    let wide = readdressed(&l, false, |e| relit(e, 7, 15));
    assert!(
        lift_struct::check(&f, &wide).is_err(),
        "& 15 refused by lift_struct"
    );
    let ww = wide.memory.as_ref().expect("wrapped");
    let b_wide =
        recant_backend::compile_mem(&recant_mir::wf::check(&ww.module).expect("wf"), ww.msize())
            .expect("compiles");
    assert!(
        !b_wide.stubs().is_empty(),
        "& 15 exceeds msize 8 and forces guards"
    );
}

/// Mixed return with a forwarded read-only load (`%x = t[i & 7]`) followed by
/// an XOR of its index (`%j = i ^ 1`), returning `{ %x, %j }` (#683).
fn pinned_load_ir() -> String {
    format!(
        "{LAYOUT}\ndefine {{ i32, i32 }} @f(ptr noalias noundef readonly align 4 dereferenceable(32) %t, i32 noundef %i) {{\nstart:\n  %m = and i32 %i, 7\n  %k = zext nneg i32 %m to i64\n  %p = getelementptr inbounds nuw [4 x i8], ptr %t, i64 %k\n  %x = load i32, ptr %p, align 4\n  %j = xor i32 %i, 1\n  %r0 = insertvalue {{ i32, i32 }} poison, i32 %x, 0\n  %r1 = insertvalue {{ i32, i32 }} %r0, i32 %j, 1\n  ret {{ i32, i32 }} %r1\n}}\n"
    )
}

/// Structural near-misses for forwarded read-only table loads (#683):
/// 1. Mutating the load's index variable in place before `Term::Ret` is refused
///    (`was updated`).
/// 2. Reading a forwarded load outside `Term::Ret` is refused (`is a forwarded
///    load and may only be returned`).
/// 3. Forwarding a load of a written array (`shadow.is_some()`) is refused
///    (`cannot forward a load of written array`).
/// 4. Changing a forwarded copy from `MemOp::Xor` to `MemOp::Exch`, or
///    offsetting its address, is refused.
/// 5. Forwarded load under `Contract::Consume` is refused (`is a forwarded load
///    under the consuming contract`).
#[test]
fn forwarded_return_load_near_misses_are_refused() {
    // 1. Stale index variable updated in place before the forwarded return copy.
    let (fp, lp) = both_in(&pinned_load_ir(), "f");
    lift_struct::check(&fp, &lp).expect("real pinned load passes structural check");
    let mut stale = lp.clone();
    // Rewrite `%j = xor i32 %i, 1` into an in-place update `i ^= 1` (which
    // `straight` accepts on `%j`, mutating `p.cur["i"] = "j"`), so `i` is
    // stale when `read_ret` checks the forwarded load `%x` at `Term::Ret`.
    stale.values.remove("m");
    let i_var = lp.program.vars[0].text.clone();
    stale.values.insert("j".to_string(), i_var.clone());
    let out0 = lp.program.vars[lp.outputs[0]].text.clone();
    let out1 = lp.program.vars[lp.outputs[1]].text.clone();
    stale.program.procs[0].body = vec![
        recant_lift::walk::update(recant_syntax::ast::UpdateOp::Xor, &i_var, ops::lit(1)),
        recant_lift::rules::load(&out0, (0, 8), ops::var(&i_var)),
        recant_lift::walk::update(recant_syntax::ast::UpdateOp::Xor, &out1, ops::var(&i_var)),
        recant_lift::walk::update(recant_syntax::ast::UpdateOp::Xor, &i_var, ops::lit(1)),
    ];
    stale.module = recant_mir::lower::lower(&stale.program).expect("lowers");
    let e = lift_struct::check(&fp, &stale).expect_err("stale idx refused");
    assert!(e.contains("was updated"), "{e}");

    // 2. Forwarded load read by arithmetic outside `Term::Ret`.
    let (g7, m7) = both_in(&two_ir(7), "f");
    let mut non_ret = m7.clone();
    non_ret.values.remove("x");
    let e = lift_struct::check(&g7, &non_ret).expect_err("non-ret load refused");
    assert!(
        e.contains("is a forwarded load and may only be returned"),
        "{e}"
    );

    // 3. Forwarding a load of a written array (`shadow.is_some()`).
    let written_ir = format!(
        "{LAYOUT}\ndefine noundef i32 @f(ptr noalias noundef align 4 dereferenceable(32) %t, i32 noundef %i, i32 noundef %j) {{\nstart:\n  %mi = and i32 %i, 7\n  %ki = zext nneg i32 %mi to i64\n  %pi = getelementptr inbounds nuw [4 x i8], ptr %t, i64 %ki\n  %x = load i32, ptr %pi, align 4\n  %mj = and i32 %j, 7\n  %kj = zext nneg i32 %mj to i64\n  %pj = getelementptr inbounds nuw [4 x i8], ptr %t, i64 %kj\n  store i32 99, ptr %pj, align 4\n  ret i32 %x\n}}\n"
    );
    let (fw, lw) = both_in(&written_ir, "f");
    let mut fwd_written = lw.clone();
    fwd_written.values.remove("x");
    let e = lift_struct::check(&fw, &fwd_written).expect_err("written-array forward refused");
    assert!(e.contains("cannot forward a load of written array"), "{e}");

    // 4. Wrong copy op (`MemOp::Exch`) or wrong copy address on forwarded load.
    let (fl, ll) = both_in(&lookup_ir(7), "f");
    let exch_copy = remem(&ll, |op, _| *op = MemOp::Exch);
    assert!(
        lift_struct::check(&fl, &exch_copy).is_err(),
        "EXCH copy refused"
    );
    match sim_lift::lift(&fl, &exch_copy, "exch_copy") {
        Err(LiftError::Refused(e)) => assert!(e.contains("outside its copy"), "{e}"),
        other => panic!("exch_copy: {other:?}"),
    }
    let off_copy = readdressed(&ll, false, |e| {
        *e = ops::bin(BinOp::Add, ops::lit(1), e.clone());
    });
    assert!(
        lift_struct::check(&fl, &off_copy).is_err(),
        "offset forwarded copy refused"
    );

    // 5. Forwarded load under `Contract::Consume`.
    let mut consume = ll.clone();
    consume.contract = recant_lift::Contract::Consume;
    consume.values.remove("m");
    consume.outputs = vec![0];
    consume.program.vars.truncate(1);
    consume.program.procs[0].body.clear();
    consume.module = recant_mir::lower::lower(&consume.program).expect("lowers");
    let e = lift_struct::check(&fl, &consume).expect_err("consume forwarded load refused");
    assert!(
        e.contains("is a forwarded load under the consuming contract"),
        "{e}"
    );

    // 6. Forwarded copy address reading another output variable is refused by
    // both `lift_struct` and `sim_lift` (`lift_split`).
    let mut reads_other_out = lp.clone();
    let out1_name = lp.program.vars[lp.outputs[1]].text.clone();
    for s in &mut reads_other_out.program.procs[0].body {
        if let StmtKind::Mem { e, .. } = &mut s.kind {
            *e = ops::bin(BinOp::And, ops::var(&out1_name), ops::lit(7));
        }
    }
    reads_other_out.module = recant_mir::lower::lower(&reads_other_out.program).expect("lowers");
    assert!(lift_struct::check(&fp, &reads_other_out).is_err());
    match sim_lift::lift(&fp, &reads_other_out, "reads_other_out") {
        Err(LiftError::Refused(e)) => assert!(e.contains("outside its copy"), "{e}"),
        other => panic!("reads_other_out: {other:?}"),
    }

    // 7. Forwarded copies separated by a non-copy statement are refused by
    // `sim_lift` (`lift_split`: "not one run").
    let mut split_copies = lp.clone();
    let first_copy = split_copies.program.procs[0]
        .body
        .iter()
        .position(|s| matches!(s.kind, StmtKind::Mem { .. }))
        .expect("forwarded copy");
    let spacer = recant_lift::walk::update(
        recant_syntax::ast::UpdateOp::Xor,
        &lp.program.vars[0].text,
        ops::lit(0),
    );
    split_copies.program.procs[0]
        .body
        .insert(first_copy + 1, spacer);
    split_copies.module = recant_mir::lower::lower(&split_copies.program).expect("lowers");
    match sim_lift::lift(&fp, &split_copies, "split_copies") {
        Err(LiftError::Refused(e)) => assert!(e.contains("not one run"), "{e}"),
        other => panic!("split_copies: {other:?}"),
    }
}

/// Certify a mixed `{ forwarded load, expression }` return with pinned index
/// through all four certificates (`lift`, `lift-mem`, `lift-sim`, `lift_struct`),
/// confirm a narrowed copy mask is refuted by Z3, and confirm a dead
/// out-of-bounds forwarded load still attaches a bound lemma that Z3 refutes
/// (alongside `lift` and `sim_lift`) (#683).
#[test]
#[ignore = "needs Z3: scripts/smt/setup.sh"]
fn forwarded_return_load_mixed_return_is_certified() {
    let z3 = z3();
    let (f, l) = both_in(&pinned_load_ir(), "f");
    let structural = lift_struct::certificate(&f, &l, "pinned_load").expect("structural");
    for c in [
        lift(&f, &l, "pinned_load"),
        lift_mem::wrapper(&f, &l, "pinned_load").expect("lift-mem"),
        sim_lift::lift(&f, &l, "pinned_load").expect("lift-sim"),
    ]
    .into_iter()
    .chain(structural.lemmas)
    {
        let v = prove(&z3, &c).expect("ran");
        assert!(
            matches!(v.outcome, Outcome::Proved),
            "{}: {:?}",
            c.name,
            v.outcome
        );
    }
    let bad = readdressed(&l, false, |e| relit(e, 7, 3));
    assert!(lift_struct::check(&f, &bad).is_err());
    refuted(&lift(&f, &bad, "pinned_load & 3"), "lift & 3");
    refuted(
        &sim_lift::lift(&f, &bad, "pinned_load & 3").expect("lift-sim"),
        "lift-sim & 3",
    );

    // Dead out-of-bounds forwarded load (mask 15 on an 8-word array): even if an
    // adversarial lifter drops the unused load statement, `lift_struct` still
    // attaches `lift-rule load bound` which Z3 refutes, and `lift`/`sim_lift`
    // refute the OOB load as well.
    let dead_ir = |mask: u32| {
        format!(
            "{LAYOUT}\ndefine noundef i32 @f(ptr noalias noundef readonly align 4 dereferenceable(32) %t, i32 noundef %i) {{\nstart:\n  %m = and i32 %i, {mask}\n  %k = zext nneg i32 %m to i64\n  %p = getelementptr inbounds nuw [4 x i8], ptr %t, i64 %k\n  %dead = load i32, ptr %p, align 4\n  ret i32 %i\n}}\n"
        )
    };
    let (_, l_in) = both_in(&dead_ir(7), "f");
    let f_oob = llvm_ir::read(&dead_ir(15), "f").expect("checker reads dead OOB load");
    let mut dropped = l_in.clone();
    dropped.values.remove("m");
    dropped.values.remove("dead");
    let out_name = dropped.program.vars[dropped.outputs[0]].text.clone();
    let i_name = dropped.program.vars[0].text.clone();
    dropped.program.procs[0].body = vec![recant_lift::walk::update(
        recant_syntax::ast::UpdateOp::Xor,
        &out_name,
        ops::var(&i_name),
    )];
    dropped.module = recant_mir::lower::lower(&dropped.program).expect("lowers");
    let found = lift_struct::check(&f_oob, &dropped).expect("structure holds for dead load");
    let bound = found
        .lemmas
        .iter()
        .find(|c| c.name == "lift-rule load bound")
        .expect("bound lemma attached for dead forwarded load");
    refuted(bound, "dead OOB forwarded load bound lemma");
    refuted(&lift(&f_oob, &dropped, "dead OOB lift"), "dead OOB lift");
    refuted(
        &sim_lift::lift(&f_oob, &dropped, "dead OOB sim").expect("lift-sim"),
        "dead OOB sim",
    );
}
