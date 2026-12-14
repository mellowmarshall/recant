//! The division chain (#158, #366, `lift_div`): the structural check
//! refuses a lifted division whose steps do not chain (a step missing, a
//! carry at the wrong bit, a take of the wrong bit, the wrong end, a wrong
//! comparison, two steps swapped), and, with Z3, every chain lemma of a
//! 32-bit run-time `udiv` and `urem` proves, and the Euclid reading is
//! SMT-LIB's at 8 bits. The divisions by a constant are `lift_div_const`.

use crate::lift_checker::{loop_free, phis};
use crate::proofs::prove_all;
use recant_ast::ast::{BinOp, Expr, ExprKind, Stmt, StmtKind};
use recant_lift::Lifted;
use recant_smt::cert::{self, Outcome};
use recant_smt::lift_cfg::inv;
use recant_smt::lift_struct::check;
use recant_smt::llvm_ir::{self, Func};

/// A loop-free function with a 32-bit run-time `udiv` and `urem`.
const DIV32: &str = r#"target datalayout = "e-m:e-p270:32:32-p271:32:32-p272:64:64-i64:64-i128:128-f80:128-n8:16:32:64-S128"
define noundef i32 @div32(i32 noundef %a, i32 noundef %b) unnamed_addr {
start:
  %q = udiv i32 %a, %b
  %r = urem i32 %a, %b
  %s = add i32 %q, %r
  ret i32 %s
}
"#;

fn div32() -> (Func, Lifted) {
    let l = recant_lift::lift(DIV32, "div32").unwrap_or_else(|e| panic!("{e}"));
    let f = llvm_ir::read(DIV32, "div32").unwrap_or_else(|e| panic!("{e}"));
    (f, l)
}

/// Apply `f` to `e` and to every expression under it.
pub(crate) fn each_expr(e: &mut Expr, f: &mut dyn FnMut(&mut Expr)) {
    f(e);
    match &mut e.kind {
        ExprKind::Not(a) | ExprKind::Shift(_, a, _) => each_expr(a, f),
        ExprKind::Bin(_, a, b) => {
            each_expr(a, f);
            each_expr(b, f);
        }
        ExprKind::Wide(_, args) => args.iter_mut().for_each(|a| each_expr(a, f)),
        ExprKind::Lit(_) | ExprKind::Var(_) => {}
    }
}

fn target(s: &Stmt) -> String {
    match &s.kind {
        StmtKind::Update { x, .. } => x.text.clone(),
        _ => panic!("not an update"),
    }
}

/// The `udiv`'s copy in `div32`'s compute half: its load is at 0, the
/// carry of bit `k` at [`carry`] and its take next, its uncompute at
/// 66..=130 (the twin of step `j` at [`twin`]).
const COPY: usize = 65;

fn carry(k: usize) -> usize {
    1 + 2 * (31 - k)
}

fn twin(j: usize) -> usize {
    2 * COPY - j
}

/// `div32` with its compute half changed by `change`, the body rebuilt
/// `C; out ^= r; inv(C)` and the module lowered again: refused.
fn refuse(what: &str, change: &dyn Fn(&mut Vec<Stmt>)) {
    let (f, mut l) = div32();
    assert!(check(&f, &l).is_ok(), "div32 passes");
    let body = &l.program.procs[0].body;
    let n = (body.len() - 1) / 2;
    let mut c = body[..n].to_vec();
    let copy = body[n].clone();
    change(&mut c);
    let mut body = c.clone();
    body.push(copy);
    body.extend(inv(&c).expect("no burn"));
    l.program.procs[0].body = body;
    l.module = recant_mir::lower::lower(&l.program).expect("lowers");
    let e = check(&f, &l).expect_err(what);
    println!("lift-div: {what}: refused: {e}");
}

/// Step `j` of the `udiv` and its twin in the uncompute (the same
/// expression, the inverse update), changed alike.
fn both(c: &mut [Stmt], j: usize, f: &mut dyn FnMut(&mut Expr)) {
    for j in [j, twin(j)] {
        if let StmtKind::Update { e, .. } = &mut c[j].kind {
            each_expr(e, f);
        }
    }
}

#[test]
fn near_misses_of_the_division_chain_are_refused() {
    refuse("a step missing", &|c| {
        c.remove(twin(carry(5)));
        c.remove(carry(5));
    });
    refuse("a carry at the bit above its own", &|c| {
        both(c, carry(5), &mut |e| {
            if let ExprKind::Shift(recant_ast::ast::ShiftOp::Right, _, k) = &mut e.kind {
                *k += 1;
            }
        });
    });
    refuse("a take of the bit above its own", &|c| {
        both(c, carry(5) + 1, &mut |e| {
            if let ExprKind::Lit(k) = &mut e.kind {
                *k <<= 1;
            }
        });
    });
    refuse("b > R >> i for R >> i >= b", &|c| {
        both(c, carry(5), &mut |e| {
            if let ExprKind::Bin(BinOp::Lt, a, b) = &mut e.kind {
                std::mem::swap(a, b);
            }
        });
    });
    refuse("the udiv's end as urem's", &|c| {
        let rem = target(&c[0]);
        if let StmtKind::Update { e, .. } = &mut c[COPY].kind {
            *e = recant_lift::ops::var(&rem);
        }
    });
    refuse("two steps swapped", &|c| {
        c.swap(carry(5), carry(5) + 1);
        c.swap(twin(carry(5)), twin(carry(5) + 1));
    });
}

/// With Z3: every lemma of the divisions of `div32`, [`phis`] and the
/// loop-free fixtures proves: the step, floor and end lemmas.
#[test]
#[ignore = "needs Z3: scripts/smt/setup.sh"]
fn every_division_chain_lemma_proves() {
    let (f, l) = div32();
    let mut certs = check(&f, &l).expect("checked").lemmas;
    let (_, pf, pl) = phis();
    certs.extend(check(&pf, &pl).expect("checked").lemmas);
    for (n, f, l) in loop_free() {
        certs.extend(check(&f, &l).unwrap_or_else(|e| panic!("{n}: {e}")).lemmas);
    }
    certs.retain(|c| c.name.starts_with("lift-div"));
    certs.sort_by(|a, b| a.query.cmp(&b.query));
    certs.dedup_by(|a, b| a.query == b.query);
    let t = std::time::Instant::now();
    let n = prove_all("lift-div", &certs, &|_, _| String::new());
    println!(
        "lift-div: {n} lemmas proved in {:.1} s",
        t.elapsed().as_secs_f64()
    );
    assert_eq!(n, certs.len());
    assert!(certs.iter().any(|c| c.name == "lift-div urem step 0/32"));
}

/// With Z3: the Euclid reading is SMT-LIB's `bvudiv`/`bvurem` for `b !=
/// 0`, at 8 bits (the reading's own pin).
#[test]
#[ignore = "needs Z3: scripts/smt/setup.sh"]
fn the_euclid_reading_is_smtlib_division_at_8_bits() {
    let c = recant_smt::lift_div::reading_pin(8);
    let v = cert::prove(&crate::support::z3(), &c).expect("ran");
    assert_eq!(v.outcome, Outcome::Proved);
}

/// With Z3: the end lemma reads the chain's own result. A `udiv` whose
/// end reads the remainder's scratch (the steps unchanged, so the
/// structural check alone would not see it if the lifter did the same) is
/// refuted by the end lemma (review of #158).
#[test]
#[ignore = "needs Z3: scripts/smt/setup.sh"]
fn an_end_reading_the_remainder_is_refuted() {
    use recant_smt::lift_rules::{self, Template};
    let (f, _) = div32();
    let i = f.blocks[0].insts.first().expect("the udiv");
    let mut m = lift_rules::matched(i).expect("matched");
    let Template::Divide(steps, result) = &m.template else {
        panic!("not a division");
    };
    let bad = recant_lift::ops::var(&lift_rules::scratch(0));
    assert_ne!(&bad, result);
    m.template = Template::Divide(steps.clone(), bad);
    let z3 = crate::support::z3();
    let end = lift_rules::lemmas(i, &m)
        .expect("built")
        .into_iter()
        .find(|c| c.name == "lift-div udiv end")
        .expect("the end lemma");
    let v = cert::prove(&z3, &end).expect("ran");
    assert!(matches!(v.outcome, Outcome::Refuted(_)), "{:?}", v.outcome);
}

/// With Z3: the step lemma proves the remainder. A take that reads the
/// whole quotient word, not its bit `i` (`b * Q` for `b * (Q & 2^i)`),
/// leaves the carries right and the remainder wrong; only the step
/// lemma's remainder claim sees it (the end lemma takes `R = r` as a
/// premise), and `step 5/32` is refuted.
#[test]
#[ignore = "needs Z3: scripts/smt/setup.sh"]
fn a_take_of_the_whole_quotient_is_refuted_by_its_step() {
    use recant_smt::lift_rules::{self, Template};
    let (f, _) = div32();
    let i = f.blocks[0].insts.first().expect("the udiv");
    let mut m = lift_rules::matched(i).expect("matched");
    let Template::Divide(steps, result) = &m.template else {
        panic!("not a division");
    };
    // `b * Q` on the template's placeholders, whatever the take is now
    let mut bad = steps.clone();
    let StmtKind::Update { e, .. } = &mut bad[carry(5) + 1].kind else {
        panic!("not an update");
    };
    let (b, q) = (lift_rules::operand(1), lift_rules::scratch(1));
    *e = recant_lift::ops::bin(
        BinOp::Mul,
        recant_lift::ops::var(&b),
        recant_lift::ops::var(&q),
    );
    m.template = Template::Divide(bad, result.clone());
    let z3 = crate::support::z3();
    let step = lift_rules::lemmas(i, &m)
        .expect("built")
        .into_iter()
        .find(|c| c.name == "lift-div udiv step 5/32")
        .expect("the step lemma");
    let v = cert::prove(&z3, &step).expect("ran");
    assert!(matches!(v.outcome, Outcome::Refuted(_)), "{:?}", v.outcome);
}

/// Loop-free divisions by constants: each kind of `div_const` form (a
/// shift and a mask at 32 bits; at 16 bits the reciprocal, whose product
/// fits in the word, for 255, 10 and 65521, written `-15`), and two that
/// take the steps: a 32-bit `udiv` by 7, and a 16-bit one by 7, whose
/// product would pass the word.
const DIVC: &str = r#"target datalayout = "e-m:e-p270:32:32-p271:32:32-p272:64:64-i64:64-i128:128-f80:128-n8:16:32:64-S128"
define noundef i32 @divc(i32 noundef %a, i16 noundef %h) unnamed_addr {
start:
  %q8 = udiv i32 %a, 8
  %r8 = urem i32 %a, 8
  %q7 = udiv i32 %a, 7
  %h255 = urem i16 %h, 255
  %h7 = udiv i16 %h, 7
  %h10 = udiv i16 %h, 10
  %hp = urem i16 %h, -15
  %x0 = xor i32 %q8, %r8
  %x1 = xor i32 %x0, %q7
  %y0 = xor i16 %h255, %h7
  %y1 = xor i16 %y0, %h10
  %y2 = xor i16 %y1, %hp
  %z = zext i16 %y2 to i32
  %s = xor i32 %x1, %z
  ret i32 %s
}
"#;

fn divc() -> (Func, Lifted) {
    let l = recant_lift::lift(DIVC, "divc").unwrap_or_else(|e| panic!("{e}"));
    let f = llvm_ir::read(DIVC, "divc").unwrap_or_else(|e| panic!("{e}"));
    (f, l)
}

/// A division by a constant is one statement, with no scratch, and the
/// structural check takes it; both `udiv`s by 7 are chains.
#[test]
fn a_division_by_a_constant_is_one_checked_statement() {
    let (f, l) = divc();
    let lemmas = check(&f, &l).expect("checked").lemmas;
    let by = lemmas.iter().filter(|c| c.name.ends_with("by a constant"));
    assert_eq!(by.count(), 5);
    assert!(lemmas.iter().any(|c| c.name == "lift-div udiv step 0/32"));
    assert!(lemmas.iter().any(|c| c.name == "lift-div udiv step 0/16"));
    let scratch =
        |s: &Stmt| matches!(&s.kind, StmtKind::Update { x, .. } if x.text.contains("_div_"));
    let n = l.program.procs[0]
        .body
        .iter()
        .filter(|s| scratch(s))
        .count();
    // only the udivs by 7 have steps: with their undo, in both halves
    assert_eq!(n, 4 * (1 + 2 * 32) + 4 * (1 + 2 * 16));
}

/// With Z3: every division of [`DIVC`] by a constant proves, each by its
/// one lemma, and so does the chain of the 32-bit one.
#[test]
#[ignore = "needs Z3: scripts/smt/setup.sh"]
fn every_division_by_a_constant_proves() {
    let (f, l) = divc();
    let mut certs = check(&f, &l).expect("checked").lemmas;
    certs.retain(|c| c.name.starts_with("lift-div"));
    let n = prove_all("lift-div-const", &certs, &|_, _| String::new());
    assert_eq!(n, certs.len());
}

/// The lemmas of `DIVC`'s instruction `name` matched to its rule, with its
/// result changed by `f`.
fn divc_lemmas(name: &str, f: &mut dyn FnMut(&mut Expr)) -> Vec<recant_smt::cert::Certificate> {
    use recant_smt::lift_rules::{self, Template};
    let (fun, _) = divc();
    let i = fun.blocks[0]
        .insts
        .iter()
        .find(|i| i.name.as_deref() == Some(name))
        .expect("the division");
    let mut m = lift_rules::matched(i).expect("matched");
    let Template::Divide(steps, result) = &m.template else {
        panic!("not a division");
    };
    let mut bad = result.clone();
    f(&mut bad);
    m.template = Template::Divide(steps.clone(), bad);
    lift_rules::lemmas(i, &m).expect("built")
}

/// A `urem` by a reciprocal has exactly its two lemmas, the quotient's and
/// the end's from it; a `udiv` by one, and a power of two's `urem`, one.
#[test]
fn each_division_by_a_constant_has_its_lemmas() {
    let names = |n: &str| -> Vec<String> {
        divc_lemmas(n, &mut |_| {})
            .into_iter()
            .map(|c| c.name)
            .collect()
    };
    let split = [
        "lift-div urem quotient by a constant",
        "lift-div urem by a constant from its quotient",
    ];
    assert_eq!(names("h255"), split);
    assert_eq!(names("hp"), split);
    assert_eq!(names("h10"), ["lift-div udiv by a constant"]);
    assert_eq!(names("r8"), ["lift-div urem by a constant"]);
}

/// With Z3: the end lemma of a `urem` by a reciprocal carries the
/// remainder. `a - qe * 254` for `urem i16 %h, 255` (its quotient left as
/// it is) is refuted by "by a constant from its quotient", and its
/// quotient lemma still proves.
#[test]
#[ignore = "needs Z3: scripts/smt/setup.sh"]
fn a_remainder_by_the_wrong_constant_is_refuted_by_its_end() {
    let lemmas = divc_lemmas("h255", &mut |e| {
        if let ExprKind::Bin(BinOp::Sub, _, p) = &mut e.kind
            && let ExprKind::Bin(BinOp::Mul, _, k) = &mut p.kind
        {
            **k = recant_lift::ops::lit(254);
        }
    });
    assert_eq!(lemmas.len(), 2, "still split");
    let z3 = crate::support::z3();
    let v: Vec<Outcome> = lemmas
        .iter()
        .map(|c| cert::prove(&z3, c).expect("ran").outcome)
        .collect();
    assert_eq!(v[0], Outcome::Proved, "the quotient");
    assert!(matches!(v[1], Outcome::Refuted(_)), "{:?}", v[1]);
}

/// With Z3: the quotient lemma covers every word below `2^w`, the scope
/// the end lemma assumes of `c0`. A quotient wrong on the top word alone
/// (`qe + (x0 == 0xffff)`) is refuted by it.
#[test]
#[ignore = "needs Z3: scripts/smt/setup.sh"]
fn a_quotient_wrong_on_the_top_word_is_refuted() {
    use recant_lift::ops;
    let lemmas = divc_lemmas("h255", &mut |e| {
        if let ExprKind::Bin(BinOp::Sub, _, p) = &mut e.kind
            && let ExprKind::Bin(BinOp::Mul, qe, _) = &mut p.kind
        {
            let top = ops::bin(BinOp::Eq, ops::var("x0"), ops::lit(0xffff));
            **qe = ops::bin(BinOp::Add, (**qe).clone(), top);
        }
    });
    assert_eq!(lemmas[0].name, "lift-div urem quotient by a constant");
    let v = cert::prove(&crate::support::z3(), &lemmas[0]).expect("ran");
    assert!(matches!(v.outcome, Outcome::Refuted(_)), "{:?}", v.outcome);
}

/// With Z3: a magic number changed by one (`udiv i16 %h, 10`'s and `urem
/// i16 %h, 255`'s) is refuted by the division's lemma.
#[test]
#[ignore = "needs Z3: scripts/smt/setup.sh"]
fn a_reciprocal_off_by_one_is_refuted() {
    use recant_smt::lift_rules::{self, Template};
    let (f, _) = divc();
    let z3 = crate::support::z3();
    for name in ["h10", "h255"] {
        let i = f.blocks[0]
            .insts
            .iter()
            .find(|i| i.name.as_deref() == Some(name))
            .expect("the division");
        let mut m = lift_rules::matched(i).expect("matched");
        let Template::Divide(steps, result) = &m.template else {
            panic!("not a division");
        };
        let mut bad = result.clone();
        let mut done = false;
        each_expr(&mut bad, &mut |e| {
            if let ExprKind::Lit(k) = &mut e.kind
                && *k > 255
                && !done
            {
                *k -= 1;
                done = true;
            }
        });
        assert!(done, "{name}: a magic number");
        m.template = Template::Divide(steps.clone(), bad);
        let c = lift_rules::lemmas(i, &m).expect("built");
        let v = cert::prove(&z3, &c[0]).expect("ran");
        assert!(
            matches!(v.outcome, Outcome::Refuted(_)),
            "{name}: {:?}",
            v.outcome
        );
    }
}
