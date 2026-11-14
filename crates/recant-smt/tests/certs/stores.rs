//! Stores at a run-time index (#387) on the trusted side
//! (`recant_smt::llvm_store`): the checker's reading of the workload
//! suite's code-length count (`huffman::count_lengths`) and of the
//! hand-written store forms (the lifter's twins are in recant-lift
//! `tests/stores.rs`), each certified by the whole-program `lift`
//! certificate (stores read as SMT `store`, every index bound proven by
//! its `oob` claim) and by `lift-mem` (the shadows in the layout). The
//! structural check takes each store as its template (`stores_struct`),
//! and `lift-sim` relates the memories at each cut (`stores_sim`). The near
//! misses: each store rule refused by name; a store past its array whose
//! effect no result shows, refuted by `oob` alone; and lifted programs
//! changed (a store one word off, an exchange made an MXOR, the shadow
//! not filled, a copy out of the array in place of its shadow), refuted.

use crate::support::stores_ir::{
    RMW_FORMS, at, branch_ir, global_fixed_store_ir, global_store_ir, mixed_ir, poison_ir, put_ir,
    rmw_ir, scoped_ir, store_fn, update_ir,
};
use crate::support::{arrays_ir, demangled, prove, z3};
use recant_lift::Lifted;
use recant_smt::cert::{Certificate, Outcome};
use recant_smt::cert_lift::{self, Io};
use recant_smt::llvm_ir::{self, Func, Kind};
use recant_smt::{lift_mem, lift_struct};
use recant_syntax::ast::{Expr, ExprKind, MemOp, Stmt, StmtKind};

pub(crate) const KERNEL: &str = "arrays::huffman::count_lengths";

/// The checker's reading and the lifted program of `path` in `text`.
pub(crate) fn both_in(text: &str, path: &str) -> (Func, Lifted) {
    let sym = llvm_ir::defines(text)
        .into_iter()
        .find(|s| s == path || demangled(s) == path)
        .unwrap_or_else(|| panic!("no symbol for {path}"));
    let f = llvm_ir::read(text, &sym).unwrap_or_else(|e| panic!("{path}: {e}"));
    let l = recant_lift::lift(text, &sym).unwrap_or_else(|e| panic!("{path}: {e}"));
    (f, l)
}

pub(crate) fn lift(f: &Func, l: &Lifted, what: &str) -> Certificate {
    let c = l.checked().expect("checked");
    cert_lift::lift(f, &c, &Io::of(l), what).unwrap_or_else(|e| panic!("{what}: {e}"))
}

fn stores(f: &Func) -> usize {
    let insts = f.blocks.iter().flat_map(|b| &b.insts);
    insts
        .filter(|i| matches!(i.kind, Kind::Store { .. }))
        .count()
}

/// The structural check of `l`: its store, history and store bound
/// lemmas, the value lemmas of loads of a written array, and its
/// read-modify-write lemmas (#432), by count.
pub(crate) fn structural(f: &Func, l: &Lifted, what: &str) -> [usize; 5] {
    let found = lift_struct::check(f, l).unwrap_or_else(|e| panic!("{what}: {e}"));
    let named = |n: &str| found.lemmas.iter().filter(|c| c.name == n).count();
    [
        named("lift-rule store"),
        named("lift-rule store history"),
        named("lift-rule store bound"),
        named("lift-rule load of a written array"),
        named("lift-rule read-modify-write"),
    ]
}

/// The checker reads the kernel and the store forms: each written array's
/// words are parameters and results, its shadow after the arrays; the
/// structural check takes each store, and `lift-mem`'s layout rule
/// refuses a shadow the lifter put elsewhere.
#[test]
fn the_checker_reads_run_time_stores() {
    let (f, l) = both_in(arrays_ir(), KERNEL);
    let m = f.memory.as_ref().expect("arrays");
    assert_eq!(
        (stores(&f), m.msize, m.arrays[1].shadow),
        (16, 48, Some(32))
    );
    assert_eq!(f.rets, [16; 16]);
    assert_eq!(f.params.len(), 32);
    // 16-bit words: every store is a narrow read-modify-write (#482)
    assert_eq!(structural(&f, &l, KERNEL), [0, 0, 1, 0, 1]);
    // `lift` checks each goal alone (#423), after the premises: the run
    // ends, no bound passed, no panic, not `oob`, the memory, and each
    // variable (16 result words, every other one as it started)
    let checks = lift(&f, &l, KERNEL).query.matches("(check-sat)").count();
    assert_eq!(checks, 6 + l.module.vars.len(), "{checks}");
    let mut moved = l.clone();
    moved.memory.as_mut().expect("memory").memory.arrays[1].shadow = Some(33);
    let e = lift_mem::wrapper(&f, &moved, KERNEL).expect_err("refused");
    assert!(e.to_string().contains("is not the checker's"), "{e}");
    for (ir, n) in [
        (put_ir(7), 1),
        (update_ir(), 3),
        (branch_ir(), 1),
        (scoped_ir(), 3),
    ] {
        let f = llvm_ir::read(&ir, "f").unwrap_or_else(|e| panic!("{e}"));
        let m = f.memory.as_ref().expect("arrays");
        assert_eq!((stores(&f), m.msize, m.arrays[0].shadow), (n, 24, Some(16)));
        let (_, l) = both_in(&ir, "f");
        // the updates' `+= v` is a read-modify-write (#432)
        let more = usize::from(n == 3);
        assert_eq!(structural(&f, &l, "form"), [1, 1, 1, more, more], "{ir}");
        let names: Vec<&str> = f.params.iter().map(|p| p.name.as_str()).collect();
        assert_eq!(names[..3], ["i", "v", "t@0"]);
        assert_eq!(f.rets.len(), 8);
    }
    // each read-modify-write form (#432, #482): of 8-, 16- or 32-bit words
    // its lemma, else (a second use of the load) a store with its history
    for (w, k, twice) in RMW_FORMS {
        let (f, l) = both_in(&rmw_ir(w, k, twice), "f");
        let [store, _, bound, _, rmw] = structural(&f, &l, "rmw");
        let one = !twice;
        assert_eq!(
            (store, bound, rmw),
            (usize::from(!one), 1, usize::from(one))
        );
    }
}

/// Each store rule's near miss is refused by the checker by name: a step
/// that is not the store's width, an array stored at a run-time index and
/// read at a constant one, a store into a constant global, and a
/// malformed `noalias` scope declaration.
#[test]
fn near_misses_of_the_store_rules_are_refused_by_the_checker() {
    let refused = |ir: &str, want: &str| {
        let e = llvm_ir::read(ir, "f").expect_err("refused");
        assert!(e.contains(want), "{want:?} not in {e:?}");
    };
    refused(
        &store_fn(&format!(
            "{}  store i32 %v, ptr %p, align 4\n  ret void\n",
            at(7, "i8")
        )),
        "in steps of 1 bytes",
    );
    refused(
        &mixed_ir(),
        "at a constant index and stored at a run-time index",
    );
    refused(&global_store_ir(), "a store into constant global @G");
    refused(&global_fixed_store_ir(), "a store into constant global @G");
    refused(
        &scoped_ir().replace("(metadata !3)", "(i32 %i)"),
        // the scope production takes only `metadata !N` (#509)
        "a line of no allowed shape: `tail call void @llvm.experimental.noalias.scope.decl(i32 %i)`",
    );
}

/// The read-modify-write forms (#432) that the certificate tests prove:
/// `t[i & 7] += c` of 32-bit words (`c` a value or a constant), and two
/// that keep a history word (16-bit words, and a second use of the load).
pub(crate) fn rmw_forms() -> Vec<(String, (Func, Lifted))> {
    [
        (32, None, false),
        (32, Some(-1), false),
        (16, None, false),
        (16, Some(-1), false),
        (8, None, false),
        (8, Some(1), false),
        (16, Some(1), true),
        (32, Some(1), true),
    ]
    .into_iter()
    .map(|(w, k, twice)| {
        let ir = rmw_ir(w, k, twice);
        (format!("stores::rmw{w} {k:?} {twice}"), both_in(&ir, "f"))
    })
    .collect()
}

/// `l` (with read-modify-writes and no other run-time exchange, as
/// `rmw_ir(32, None, false)`) with its first read-modify-write's second
/// exchange, and that exchange's mirror in the uncompute half, one word
/// on: still reversible, and wrong (the sum lands in the next word, and
/// that word's old word in the carrier).
pub(crate) fn moved(l: &Lifted) -> Lifted {
    edited(l, |body| {
        let at: Vec<usize> = (0..body.len())
            .filter(|i| at_run_time(&body[*i], MemOp::Exch))
            .collect();
        let n = at.len();
        assert!(n >= 4 && n.is_multiple_of(4), "{at:?}");
        for i in [at[1], at[n - 2]] {
            if let StmtKind::Mem { e, .. } = &mut body[i].kind {
                *e = recant_lift::ops::bin(
                    recant_syntax::ast::BinOp::Add,
                    e.clone(),
                    recant_lift::ops::lit(1),
                );
            }
        }
    })
}

/// Needs Z3 (scripts/smt/setup.sh): the kernel and every store form are
/// certified by `lift` and `lift-mem`. The kernel's `lift`, one check per
/// goal (#423), stays below half the attempt limit (it proved at
/// 87,200,751 as one check, at 39,493,017 per goal); kept answers spend 0.
#[test]
#[ignore = "needs Z3: scripts/smt/setup.sh"]
fn store_kernels_are_certified() {
    let z3 = z3();
    let mut all = Vec::new();
    for (n, ir) in [
        ("put", put_ir(7)),
        ("update", update_ir()),
        ("branch", branch_ir()),
        ("scoped", scoped_ir()),
        ("poison", poison_ir(true, false)),
    ] {
        all.push((format!("stores::{n}"), both_in(&ir, "f")));
    }
    all.push((KERNEL.to_string(), both_in(arrays_ir(), KERNEL)));
    all.extend(rmw_forms());
    for (name, (f, l)) in &all {
        let mem = lift_mem::wrapper(f, l, name).expect("lift-mem");
        for c in [lift(f, l, name), mem] {
            let v = prove(&z3, &c).unwrap_or_else(|e| panic!("{name}: {e}"));
            println!(
                "{name} {:?} {}: {:?} rlimit {}",
                c.claim, c.name, v.outcome, v.rlimit
            );
            assert!(
                matches!(v.outcome, Outcome::Proved),
                "{name} {:?}: {:?}",
                c.claim,
                v.outcome
            );
            assert!(v.rlimit < 50_000_000, "{name} {:?}: {}", c.claim, v.rlimit);
        }
    }
}

/// `l` with each statement of its `main`s (scalar and wrapped) changed by
/// `change`: a lifter that wrote them so.
pub(crate) fn edited(l: &Lifted, change: impl Fn(&mut Vec<Stmt>)) -> Lifted {
    let mut l = l.clone();
    for proc in l.program.procs.iter_mut().filter(|p| p.name.text == "main") {
        change(&mut proc.body);
    }
    l.module = recant_mir::lower::lower(&l.program).expect("lowers");
    let w = l.memory.as_mut().expect("memory");
    for proc in w.program.procs.iter_mut().filter(|p| p.name.text == "main") {
        change(&mut proc.body);
    }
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

/// Is `s` a memory statement `op` at a run-time address (not a literal)?
pub(crate) fn at_run_time(s: &Stmt, op: MemOp) -> bool {
    matches!(&s.kind, StmtKind::Mem { op: o, e, .. } if *o == op && !matches!(e.kind, ExprKind::Lit(_)))
}

/// Needs Z3 (scripts/smt/setup.sh): the near misses of the store
/// certificates. A store past its array (`t[(i & 7) | 8] = 0`, which only
/// changes words past `t`) is refuted by the `oob` claim alone. A word
/// after a poison store (`t[i & 7] = v +nuw u[0]`, then `t[(i >> 3) & 7] =
/// v`, against a program whose second word is `v ^ 1` where the add
/// wraps) is refuted: only the stored word is poison. Programs
/// changed: each store's exchange one word off, an exchange made an MXOR
/// (the store never lands), the shadow not filled (the stores land on the
/// shadow's old words), and the copy out read from the array in place of
/// its shadow: `lift` refutes each.
#[test]
#[ignore = "needs Z3: scripts/smt/setup.sh"]
fn near_misses_of_run_time_stores_are_refuted() {
    let (_, put) = both_in(&put_ir(7), "f");
    let past = put_ir(7).replace(
        "  ret void\n",
        "  %m8 = or disjoint i32 %m, 8\n  %k8 = zext nneg i32 %m8 to i64\n  %p8 = getelementptr inbounds nuw [4 x i8], ptr %t, i64 %k8\n  store i32 %v, ptr %p8, align 4\n  ret void\n",
    );
    let g = llvm_ir::read(&past, "f").expect("reads");
    refuted(&lift(&g, &put, "past"), "a store past its array");
    // LLVM poisons only the word a poison value is stored into: the
    // program that gives the second word `v ^ 1` where the add wraps is
    // refuted against the reading where that word is `v` on every run
    let (_, flagged) = both_in(&poison_ir(false, true), "f");
    let nuw = llvm_ir::read(&poison_ir(true, false), "f").expect("reads");
    refuted(
        &lift(&nuw, &flagged, "poison"),
        "a word after a poison store",
    );
    let (f, l) = both_in(&update_ir(), "f");
    let off = edited(&l, |body| {
        for s in body.iter_mut().filter(|s| at_run_time(s, MemOp::Exch)) {
            if let StmtKind::Mem { e, .. } = &mut s.kind {
                let x = std::mem::replace(
                    e,
                    Expr {
                        kind: ExprKind::Lit(1),
                        span: e.span,
                    },
                );
                *e = recant_lift::ops::bin(
                    recant_syntax::ast::BinOp::Add,
                    x,
                    recant_lift::ops::lit(1),
                );
            }
        }
    });
    refuted(&lift(&f, &off, "off"), "a store one word off");
    let mxor = edited(&l, |body| {
        for s in body.iter_mut().filter(|s| at_run_time(s, MemOp::Exch)) {
            if let StmtKind::Mem { op, .. } = &mut s.kind {
                *op = MemOp::Xor;
            }
        }
    });
    refuted(&lift(&f, &mxor, "mxor"), "an exchange made an MXOR");
    let lit_exch = |s: &Stmt| matches!(&s.kind, StmtKind::Mem { op: MemOp::Exch, e, .. } if matches!(e.kind, ExprKind::Lit(_)));
    let unfilled = edited(&l, |body| body.retain(|s| !lit_exch(s)));
    refuted(&lift(&f, &unfilled, "unfilled"), "the shadow not filled");
    let from_array = edited(&l, |body| {
        for s in body.iter_mut() {
            if let StmtKind::Mem {
                op: MemOp::Xor, e, ..
            } = &mut s.kind
                && let ExprKind::Lit(a) = &mut e.kind
                && *a >= 16
            {
                *a -= 16;
            }
        }
    });
    refuted(
        &lift(&f, &from_array, "from the array"),
        "a copy out of the array",
    );
    let (f, l) = both_in(&rmw_ir(32, None, false), "f");
    refuted(
        &lift(&f, &moved(&l), "moved"),
        "a read-modify-write's second exchange one word on",
    );
}

/// #490: mutating the power-of-two region index mask on `store` and `rmw`
/// (`len = 8`, `8 + (x & 7)` at `msize = 16` -> `& 3` too narrow, `& 15`
/// too wide). `lift_struct` refuses every mutated mask; `lift` and
/// `lift-sim` refute `& 3` on both `store` and `rmw`; `& 15` reaches 23
/// (`>= msize 16`) and forces backend trap stubs, whereas the real `& 7`
/// compiles with zero stubs.
#[test]
#[ignore = "needs Z3: scripts/smt/setup.sh"]
fn mutated_power_of_two_store_and_rmw_masks_are_refused_and_refuted() {
    use crate::tables::relit;
    use recant_smt::{lift_struct, sim_lift};
    for (tag, ir) in [("store", put_ir(7)), ("rmw", rmw_ir(32, None, false))] {
        let (f, l) = both_in(&ir, "f");
        let w = l.memory.as_ref().expect("wrapped");
        let real =
            recant_backend::compile_mem(&recant_mir::wf::check(&w.module).expect("wf"), w.msize())
                .expect("compiles");
        assert!(
            real.stubs().is_empty(),
            "{tag}: real & 7 needs no bounds guard"
        );

        let re_mask = |to: u32| {
            edited(&l, |body| {
                for s in body.iter_mut().filter(|s| at_run_time(s, MemOp::Exch)) {
                    if let StmtKind::Mem { e, .. } = &mut s.kind {
                        relit(e, 7, to);
                    }
                }
            })
        };

        let narrow = re_mask(3);
        assert!(
            lift_struct::check(&f, &narrow).is_err(),
            "{tag}: & 3 refused by lift_struct"
        );
        refuted(&lift(&f, &narrow, tag), &format!("{tag}: lift on & 3"));
        refuted(
            &sim_lift::lift(&f, &narrow, tag).expect("lift-sim"),
            &format!("{tag}: lift-sim on & 3"),
        );

        let wide = re_mask(15);
        assert!(
            lift_struct::check(&f, &wide).is_err(),
            "{tag}: & 15 refused by lift_struct"
        );
        let ww = wide.memory.as_ref().expect("wrapped");
        let b_wide = recant_backend::compile_mem(
            &recant_mir::wf::check(&ww.module).expect("wf"),
            ww.msize(),
        )
        .expect("compiles");
        assert!(
            !b_wide.stubs().is_empty(),
            "{tag}: 8 + (x & 15) exceeds msize 16 and forces guards"
        );
    }
}
