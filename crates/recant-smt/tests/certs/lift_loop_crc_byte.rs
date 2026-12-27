//! The reflected-CRC byte step of an in-place loop (#765, #777,
//! `recant_lift::inplace`'s `crc_byte`, `recant_smt::lift_loop_crc_byte`)
//! on RV32IM's `kernels::crc32::checksum`: eight form-A steps on bits 0
//! to 7 of one loaded byte, lifted as `x ^= m[base + bounded(i)]` (the
//! byte loaded straight into the state, #777) and 8 zero-data steps (33
//! statements, one memory access). Tier 1: the lifter takes it and
//! `lift-struct` checks it; where the byte is read outside the chain or
//! another instruction sits between the load and the chain, the lifter
//! falls back to the bracketed `x ^= b` form, which passes; each near
//! miss of the chain (bits in another order, a wrong mask, a byte that is
//! no load) is lifted as single steps that pass, and the byte step's
//! statements against it are refused; the near misses of the statements
//! and of the walk (a destination that is no open state variable, a wrong
//! base, mask or index, the index reading the state, a statement between
//! the load and the steps, 32 or 34 statements, bit 31 clear, a dirty
//! control bit, a wrong rule cited for a value the walk skips, a read of
//! one, of the byte or of a data bit; on the bracket, the bracket closed
//! before the chain and the byte read from `kp`) are refused by name.
//! Tier 3: Z3 proves the chain's lemma (with `k` held and literal) and
//! refutes its near misses.

use crate::lift_loop_crc::{
    CHECKSUM, KERNELS, LOAD, STEP, both, checked, edit, is_mem, kept, last, mutant, rename, sym,
    top, var_named,
};
use crate::support::{prove, z3};
use recant_ast::ast::{ExprKind, Stmt, StmtKind, UpdateOp};
use recant_lift::Lifted;
use recant_smt::cert::Outcome;
use recant_smt::llvm_ir;
use recant_smt::{lift_loop_crc_byte, lift_struct};

/// Step 0's last instruction of `checksum`.
const FIN0: &str = "_0.sroa.0.0.i.i.i.i";
/// A step's last instruction the walk skips (step 3's).
const FIN3: &str = "_0.sroa.0.0.i.3.i.i.i";
/// `checksum`'s polynomial and its value with bit 31 clear.
const K: &str = "-306674912";
const K31: &str = "1840808736";

fn lemmas(ir: &str, l: &Lifted, name: &str) -> usize {
    let f = llvm_ir::read_with(ir, &sym(ir, CHECKSUM), &[("data.0", 43)]).expect("reads");
    let found = lift_struct::check(&f, l).unwrap_or_else(|e| panic!("{e}"));
    found.lemmas.iter().filter(|c| c.name == name).count()
}

/// `ir` with every `from` of `checksum` replaced by `to`.
fn edit_all(ir: &str, from: &str, to: &str) -> String {
    let def = ir
        .find(&format!("@{}(", sym(ir, CHECKSUM)))
        .expect("define");
    let end = def + ir[def..].find("\n}\n").expect("function end");
    assert!(ir[def..end].matches(from).count() >= 1, "{from}");
    format!(
        "{}{}{}",
        &ir[..def],
        ir[def..end].replace(from, to),
        &ir[end..]
    )
}

/// The near misses of the chain: `checksum` with each edit lifts as
/// single steps (no byte step), and its checker refuses the original
/// lift's byte step.
fn near_chain(ir: &str, l: &Lifted, cite: &[(&str, &'static str)]) {
    let lifted = recant_lift::lift_with(ir, &sym(ir, CHECKSUM), &[("data.0", 43)]);
    let lifted = lifted.unwrap_or_else(|e| panic!("{e}"));
    assert!(lifted.unrolled.is_empty());
    assert_eq!(lemmas(ir, &lifted, "lift-rule reflected-CRC byte step"), 0);
    assert!(lemmas(ir, &lifted, "lift-rule reflected-CRC step") >= 1);
    let mut cited = l.clone();
    for (n, r) in cite {
        cited.rules.insert((*n).into(), r);
    }
    let e = checked(ir, CHECKSUM, &cited).expect_err("byte step on a near miss");
    assert!(e.contains("a direct load that feeds no byte step"), "{e}");
}

fn is_rotr(s: &Stmt) -> bool {
    matches!(
        s.kind,
        StmtKind::Update {
            op: UpdateOp::Rotr,
            ..
        }
    )
}

/// The first loop's body of `l`.
fn body_of(l: &Lifted) -> Vec<Stmt> {
    let mut b = Vec::new();
    mutant(l, |body| b = body.clone());
    b
}

#[test]
#[ignore = "audit: periodic kernel SMT proof"]
fn opt_in_the_lifter_takes_the_byte_step_and_the_checker_checks_it() {
    let (f, l) = both(KERNELS, CHECKSUM);
    let b = body_of(&l);
    // `k += 1; x ^= m[..]; 8 × 4; i += 1`: 35 statements, one memory
    // access and no byte temporary (#777; 39 with `kp` and a bracket)
    assert_eq!(b.iter().filter(|s| is_rotr(s)).count(), 8);
    assert_eq!(b.iter().filter(|s| is_mem(s)).count(), 1);
    assert_eq!(b.len(), 35, "{b:#?}");
    assert!(!l.program.vars.iter().any(|v| v.text.contains("load_b")));
    let x = var_named(&l, "init_sroa");
    assert!(matches!(&b[1].kind, StmtKind::Mem { x: y, .. } if y.text == x));
    let found = lift_struct::check(&f, &l).unwrap_or_else(|e| panic!("{e}"));
    let n = |p: &str| found.lemmas.iter().filter(|c| c.name == p).count();
    assert_eq!(n("lift-rule reflected-CRC byte step"), 1);
    assert_eq!(n("lift-rule reflected-CRC step"), 0);
    assert_eq!(n("lift-rule load"), 1);
    assert_eq!(n("lift-rule slice load loop bound"), 1);
}

#[test]
#[ignore = "audit: periodic kernel SMT proof"]
fn opt_in_the_lifter_falls_back_to_the_bracket_and_the_checker_checks_it() {
    // the byte read outside the chain, and an instruction between the
    // load and the chain: `k += 1; b ^= m[..]; x ^= b; 8 × 4; b ^= m[..];
    // i += 1` (37 statements, a byte temporary)
    let line = KERNELS
        .lines()
        .find(|l| l.contains(LOAD))
        .expect("the load");
    let pad = edit(
        KERNELS,
        CHECKSUM,
        LOAD,
        &format!("{line}\n  %pad = add i32 %i.sroa.0.0.i, 0"),
    );
    for (what, ir) in [("byte read", kept()), ("instruction between", pad)] {
        let (f, l) = both(&ir, CHECKSUM);
        assert!(l.unrolled.is_empty(), "{what}");
        let b = body_of(&l);
        assert_eq!(b.iter().filter(|s| is_mem(s)).count(), 2, "{what}");
        assert_eq!(b.len(), 37, "{what}: {b:#?}");
        let found = lift_struct::check(&f, &l).unwrap_or_else(|e| panic!("{what}: {e}"));
        let n = |p: &str| found.lemmas.iter().filter(|c| c.name == p).count();
        assert_eq!(n("lift-rule reflected-CRC byte step"), 1, "{what}");
        // the direct form against it: the load's next instruction is no
        // chain's
        let (_, direct) = both(KERNELS, CHECKSUM);
        let mut cited = direct.clone();
        cited.rules.insert("kept".into(), "zext");
        cited.rules.insert("pad".into(), "add");
        let e = checked(&ir, CHECKSUM, &cited).expect_err(what);
        assert!(
            e.contains("a direct load that feeds no byte step"),
            "{what}: {e}"
        );
    }
}

#[test]
#[ignore = "audit: periodic kernel SMT proof"]
fn opt_in_near_misses_of_the_chain_lift_as_single_steps_and_refuse_the_byte_step() {
    let (_, l) = both(KERNELS, CHECKSUM);
    // bits 1 and 2 in the other order
    let swapped = edit(
        &edit(
            KERNELS,
            CHECKSUM,
            "%2 = and i8 %b.i.i, 2",
            "  %2 = and i8 %b.i.i, 4",
        ),
        CHECKSUM,
        "%4 = and i8 %b.i.i, 4",
        "  %4 = and i8 %b.i.i, 2",
    );
    near_chain(&swapped, &l, &[]);
    // a mask of two bits
    let mask = edit(
        KERNELS,
        CHECKSUM,
        "%2 = and i8 %b.i.i, 2",
        "  %2 = and i8 %b.i.i, 3",
    );
    near_chain(&mask, &l, &[]);
    // a byte that is no load: the load's value xored with 0
    let xored = edit(
        KERNELS,
        CHECKSUM,
        "%b.i.i = load i8, ptr %_40.i",
        "  %b.0 = load i8, ptr %_40.i, align 1\n  %b.i.i = xor i8 %b.0, 0",
    );
    near_chain(&xored, &l, &[("b.0", "load"), ("b.i.i", "xor")]);
}

/// The index of `b`'s load statement.
fn load_at(b: &[Stmt]) -> usize {
    b.iter().position(is_mem).expect("the load")
}

#[test]
#[ignore = "audit: periodic kernel SMT proof"]
fn opt_in_near_misses_of_the_direct_byte_step_are_refused() {
    let (f, l) = both(KERNELS, CHECKSUM);
    let refused = |what: &str, m: &Lifted, want: &str| {
        let e = lift_struct::check(&f, m).expect_err(what);
        assert!(e.contains(want), "{what}: want {want:?}, got {e:?}");
    };
    let x = var_named(&l, "init_sroa");
    let set_dst = |to: String| {
        mutant(&l, move |b| {
            let at = load_at(b);
            if let StmtKind::Mem { x, .. } = &mut b[at].kind {
                x.text = to;
            }
        })
    };
    // the destination no open state variable: `kp` (no fresh temporary,
    // so no bracket either); or the counter phi's state variable, which
    // the index reads (R-CHK SelfUpdate)
    let kp = var_named(&l, "crc_k");
    refused("into kp", &set_dst(kp), "is not a fresh clean temporary");
    let i = var_named(&l, "i_sroa");
    refused(
        "into i",
        &set_dst(i.clone()),
        "the load's index reads its destination",
    );
    // a wrong base, mask or index, and an index that reads the state
    let addr = |base: u32, len: u32, idx: &str| {
        let idx = recant_lift::ops::var(idx);
        let e = recant_lift::store::bounded_address(base, len, idx);
        mutant(&l, move |b| {
            let at = load_at(b);
            if let StmtKind::Mem { e: old, .. } = &mut b[at].kind {
                *old = e;
            }
        })
    };
    for (what, m) in [
        ("base 1", addr(1, 64, &i)),
        ("mask 31", addr(0, 32, &i)),
        ("index k", addr(0, 64, &var_named(&l, "_k_bb8"))),
    ] {
        refused(what, &m, "not its rule load's instance");
    }
    refused("index x", &addr(0, 64, &x), "not its rule load's instance");
    // a statement between the load and the steps, 32 or 34 statements
    let m = mutant(&l, |b| {
        let at = load_at(b);
        let s = recant_lift::walk::update(UpdateOp::Xor, &x, recant_lift::ops::lit(0));
        b.insert(at + 1, s);
    });
    // (it moves the third statement, so `t` there is the state variable)
    refused(
        "a statement between",
        &m,
        &format!("`{x}` is not a fresh clean temporary"),
    );
    let m = mutant(&l, |b| {
        let i = b
            .iter_mut()
            .rposition(|s| top(s).is_some())
            .expect("t's last");
        b.remove(i);
    });
    refused("32 statements", &m, "not the reflected-CRC byte step's");
    let m = mutant(&l, |b| {
        let i = b
            .iter_mut()
            .rposition(|s| top(s).is_some())
            .expect("t's last");
        let s = b[i].clone();
        b.insert(i + 1, s);
    });
    refused("34 statements", &m, "the body has statements left over");
    // a control bit read from bit 30 in one zero-data step
    let m = mutant(&l, |b| {
        let k = b.iter_mut().find_map(top).expect("t's first");
        *k = 30;
    });
    refused("bit 30 read", &m, "not the reflected-CRC byte step's");
    // the byte injected from a literal, not loaded: no load statement
    let m = mutant(&l, |b| {
        let at = load_at(b);
        b[at] = recant_lift::walk::update(UpdateOp::Xor, &x, recant_lift::ops::lit(0));
    });
    refused("literal byte", &m, "no load statement");
    // a dirty control bit: `t` is the branch's written ancilla
    let t = var_named(&l, "crc_t");
    let m = mutant(&l, |b| rename(b, &t, "t0_0"));
    refused("dirty t", &m, "is not a fresh clean temporary");
    // bit 31 of K clear in all 8 steps (the lifter's `k` is the same)
    let k31 = edit_all(KERNELS, K, K31);
    let e = checked(&k31, CHECKSUM, &l).expect_err("bit 31 clear");
    assert!(e.contains("byte step whose K has bit 31 clear"), "{e}");
    // another rule cited for a value the walk skips (step 0's data bit
    // and step 3's last instruction)
    for n in ["_10.i.i.i", FIN3] {
        let mut cited = l.clone();
        cited.rules.insert(n.into(), "xor");
        let e = lift_struct::check(&f, &cited).expect_err("skipped value's rule");
        assert!(e.contains(&format!("`%{n}`: the lifter cites")), "{e}");
    }
    // a read of a value the walk skips, of the byte, or of a data bit,
    // after the chain: none is in the path's environment
    for (n, read) in [
        (FIN3, format!("xor i32 %{FIN3}, 1")),
        ("b.i.i", "zext i8 %b.i.i to i32".to_string()),
        ("2", "xor i8 %2, 1".to_string()),
    ] {
        let late = edit(
            KERNELS,
            CHECKSUM,
            STEP,
            &format!("  {STEP}\n  %late = {read}"),
        );
        let rule = if read.starts_with("zext") {
            "zext"
        } else {
            "xor"
        };
        let mut cited = l.clone();
        cited.rules.insert("late".into(), rule);
        let e = checked(&late, CHECKSUM, &cited).expect_err("read of a skipped value");
        assert!(e.contains(&format!("`%{n}` is not defined")), "{n}: {e}");
    }
    // a second load after the byte step
    let again = edit(
        KERNELS,
        CHECKSUM,
        STEP,
        &format!("  %b2 = load i8, ptr %_40.i, align 1\n  {STEP}"),
    );
    let mut cited = l.clone();
    cited.rules.insert("b2".into(), "load");
    let e = checked(&again, CHECKSUM, &cited).expect_err("second load");
    assert!(e.contains("a second load in one in-place loop"), "{e}");
    // the lifter itself takes no byte step where step 3's value is read
    // after the chain, and what it lifts passes `lift-struct`
    let late = edit(
        KERNELS,
        CHECKSUM,
        STEP,
        &format!("  %late = xor i32 %{FIN3}, 1\n  {STEP}"),
    );
    let s = sym(&late, CHECKSUM);
    let relifted = recant_lift::lift_with(&late, &s, &[("data.0", 43)])
        .expect("lifter falls back from byte step on late read");
    assert_eq!(
        lemmas(&late, &relifted, "lift-rule reflected-CRC byte step"),
        0
    );
}

#[test]
#[ignore = "audit: periodic kernel SMT proof"]
fn opt_in_near_misses_of_the_bracketed_byte_step_are_refused() {
    let ir = kept();
    let (f, l) = both(&ir, CHECKSUM);
    // the byte's bracket closed before the chain: the byte's first bit
    // reads a closed temporary
    let m = mutant(&l, |b| {
        let close = b.iter().rposition(is_mem).expect("close");
        let s = b.remove(close);
        let inject = b.iter().position(is_rotr).expect("rotr") - 1;
        b.insert(inject, s);
    });
    let e = lift_struct::check(&f, &m).expect_err("bracket closed early");
    assert!(e.contains("`%b.i.i` is read after"), "{e}");
    // the byte injected as a literal, not its temporary: no chain taken,
    // the single step refuses it
    let m = mutant(&l, |b| {
        let inject = b.iter().position(is_rotr).expect("rotr") - 1;
        match &mut b[inject].kind {
            StmtKind::Update { e, .. } => e.kind = ExprKind::Lit(0),
            _ => panic!("no `x ^= b`"),
        }
    });
    let e = lift_struct::check(&f, &m).expect_err("literal byte");
    assert!(e.contains("not the reflected-CRC step's"), "{e}");
    // the byte injected from `kp`, not the open bracket's temporary: the
    // chain is taken (a variable), and step 7 refuses it
    let kp = var_named(&l, "crc_k");
    let m = mutant(&l, |b| {
        let inject = b.iter().position(is_rotr).expect("rotr") - 1;
        match &mut b[inject].kind {
            StmtKind::Update { e, .. } => *e = recant_lift::ops::var(&kp),
            _ => panic!("no `x ^= b`"),
        }
    });
    let e = lift_struct::check(&f, &m).expect_err("byte from kp");
    assert!(e.contains("state or byte is not held"), "{e}");
}

#[test]
#[ignore = "audit: periodic kernel SMT proof"]
fn opt_in_the_byte_step_is_proved_and_its_near_misses_refuted() {
    let z3 = z3();
    let verdict = |c: &recant_smt::cert::Certificate| {
        let v = prove(&z3, c).expect("z3");
        println!(
            "{}: {:?} rlimit {} in {:.2}s",
            c.name, v.outcome, v.rlimit, v.secs
        );
        v.outcome
    };
    let (f, _) = both(KERNELS, CHECKSUM);
    let (b, i) = last(&f, FIN0);
    for hoisted in [false, true] {
        let c = lift_loop_crc_byte::lemma(&f, b, i, hoisted, None).expect("lemma");
        assert_eq!(verdict(&c), Outcome::Proved, "hoisted {hoisted}");
    }
    // bit 31 of K clear in the LLVM steps
    let k31 = edit_all(KERNELS, K, K31);
    let g = llvm_ir::read_with(&k31, &sym(&k31, CHECKSUM), &[("data.0", 43)]).expect("reads");
    let c = lift_loop_crc_byte::lemma(&g, b, i, false, None).expect("lemma");
    assert!(matches!(verdict(&c), Outcome::Refuted(_)));
    // a wrong `k`, a zero-data step gone, the byte injected shifted (its
    // bits one step late), and a control bit not given back its 0
    let k = 0x6db8_8320;
    let x2 = || recant_lift::ops::var("x2");
    let wrong_k = recant_lift::rules::crc_byte("x0", "x1", x2(), recant_lift::ops::lit(k ^ 1));
    let mut short = recant_lift::rules::crc_byte("x0", "x1", x2(), recant_lift::ops::lit(k));
    short.truncate(29);
    let shifted = recant_lift::ops::bin(recant_ast::ast::BinOp::Add, x2(), x2());
    let late = recant_lift::rules::crc_byte("x0", "x1", shifted, recant_lift::ops::lit(k));
    let mut dirty = recant_lift::rules::crc_byte("x0", "x1", x2(), recant_lift::ops::lit(k));
    dirty.pop();
    for (what, stmts) in [
        ("wrong k", wrong_k),
        ("7 steps", short),
        ("late", late),
        ("dirty", dirty),
    ] {
        let c = lift_loop_crc_byte::lemma(&f, b, i, false, Some(stmts)).expect("lemma");
        assert!(matches!(verdict(&c), Outcome::Refuted(_)), "{what}");
    }
}
