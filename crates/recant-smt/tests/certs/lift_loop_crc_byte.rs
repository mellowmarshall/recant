//! The reflected-CRC byte step of an in-place loop (#765,
//! `recant_lift::inplace`'s `crc_byte`, `recant_smt::lift_loop_crc_byte`)
//! on RV32IM's `kernels::crc32::checksum`: eight form-A steps on bits 0
//! to 7 of one loaded byte, lifted as `x ^= b` and 8 zero-data steps (33
//! statements). Tier 1: the lifter takes it and `lift-struct` checks it;
//! each near miss of the chain (bits in another order, a wrong mask, a
//! byte that is no load) is lifted as single steps that pass, and the
//! byte step's statements against it are refused; the near misses of the
//! statements and of the walk (the bracket closed before the chain, a
//! statement gone, bit 31 clear, the byte read from `kp`, a wrong rule
//! cited for a value the walk skips, a read of one) are refused by name.
//! Tier 3: Z3 proves the chain's lemma (with `k` held and literal) and
//! refutes its near misses.

use crate::lift_loop_crc::{
    CHECKSUM, KERNELS, both, checked, edit, is_mem, last, mutant, sym, top,
};
use crate::support::{prove, z3};
use recant_lift::Lifted;
use recant_smt::cert::Outcome;
use recant_smt::llvm_ir;
use recant_smt::{lift_loop_crc_byte, lift_struct};
use recant_syntax::ast::{ExprKind, Stmt, StmtKind, UpdateOp};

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
    assert!(e.contains("not the reflected-CRC step's"), "{e}");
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

#[test]
fn the_lifter_takes_the_byte_step_and_the_checker_checks_it() {
    let (f, l) = both(KERNELS, CHECKSUM);
    let mut b = Vec::new();
    mutant(&l, |body| b = body.clone());
    // `k += 1; kp ^= k; b ^= m[..]; x ^= b; 8 × 4; b ^= m[..]; i += 1;
    // kp ^= k`: 39 statements (8 single steps were 8 × 5)
    assert_eq!(b.iter().filter(|s| is_rotr(s)).count(), 8);
    assert_eq!(b.iter().filter(|s| is_mem(s)).count(), 2);
    assert_eq!(b.len(), 39, "{b:#?}");
    let found = lift_struct::check(&f, &l).unwrap_or_else(|e| panic!("{e}"));
    let n = |p: &str| found.lemmas.iter().filter(|c| c.name == p).count();
    assert_eq!(n("lift-rule reflected-CRC byte step"), 1);
    assert_eq!(n("lift-rule reflected-CRC step"), 0);
}

#[test]
fn near_misses_of_the_chain_lift_as_single_steps_and_refuse_the_byte_step() {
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

#[test]
fn near_misses_of_the_byte_steps_statements_and_walk_are_refused() {
    let (f, l) = both(KERNELS, CHECKSUM);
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
    // one statement gone: the last zero-data step's last `t ^= x >> 31`
    let m = mutant(&l, |b| {
        let i = b
            .iter_mut()
            .rposition(|s| top(s).is_some())
            .expect("t's last");
        b.remove(i);
    });
    let e = lift_struct::check(&f, &m).expect_err("32 statements");
    assert!(e.contains("not the reflected-CRC byte step's"), "{e}");
    // a control bit read from bit 30 in one zero-data step
    let m = mutant(&l, |b| {
        let k = b.iter_mut().find_map(top).expect("t's first");
        *k = 30;
    });
    let e = lift_struct::check(&f, &m).expect_err("bit 30 read");
    assert!(e.contains("not the reflected-CRC byte step's"), "{e}");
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
    // bit 31 of K clear in all 8 steps (the lifter's `k` is the same)
    let k31 = edit_all(KERNELS, K, K31);
    let e = checked(&k31, CHECKSUM, &l).expect_err("bit 31 clear");
    assert!(e.contains("byte step whose K has bit 31 clear"), "{e}");
    // the byte injected from `kp`, not the open bracket's temporary: the
    // chain is taken (a variable), and step 7 refuses it
    let m = mutant(&l, |b| {
        let kp = match &b[1].kind {
            StmtKind::Update { x, .. } => x.text.clone(),
            _ => panic!("no `kp ^= k` second"),
        };
        let inject = b.iter().position(is_rotr).expect("rotr") - 1;
        match &mut b[inject].kind {
            StmtKind::Update { e, .. } => *e = recant_lift::ops::var(&kp),
            _ => panic!("no `x ^= b`"),
        }
    });
    let e = lift_struct::check(&f, &m).expect_err("byte from kp");
    assert!(e.contains("state or byte is not held"), "{e}");
    // another rule cited for a value the walk skips
    let mut cited = l.clone();
    cited.rules.insert(FIN3.into(), "xor");
    let e = lift_struct::check(&f, &cited).expect_err("skipped value's rule");
    assert!(e.contains(&format!("`%{FIN3}`: the lifter cites")), "{e}");
    // a read of a value the walk skips, after the chain
    let late = edit(
        KERNELS,
        CHECKSUM,
        "%_24.i = add nuw nsw i32 %i.sroa.0.0.i, 1",
        &format!("  %late = xor i32 %{FIN3}, 1\n  %_24.i = add nuw nsw i32 %i.sroa.0.0.i, 1"),
    );
    let mut cited = l.clone();
    cited.rules.insert("late".into(), "xor");
    let e = checked(&late, CHECKSUM, &cited).expect_err("read of a skipped value");
    assert!(e.contains(&format!("`%{FIN3}`")), "{e}");
    assert!(!e.contains("the lifter cites"), "{e}");
    // the lifter itself takes no byte step there (step 3's value is read
    // after the chain), and what it lifts passes `lift-struct`
    let s = sym(&late, CHECKSUM);
    let relifted = recant_lift::lift_with(&late, &s, &[("data.0", 43)])
        .expect("lifter falls back from byte step on late read");
    assert_eq!(
        lemmas(&late, &relifted, "lift-rule reflected-CRC byte step"),
        0
    );
}

#[test]
#[ignore = "needs Z3: scripts/smt/setup.sh"]
fn the_byte_step_is_proved_and_its_near_misses_refuted() {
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
    let shifted = recant_lift::ops::bin(recant_syntax::ast::BinOp::Add, x2(), x2());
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
