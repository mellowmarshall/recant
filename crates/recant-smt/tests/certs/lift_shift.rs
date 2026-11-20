//! The shifts by a value (#367, `lift_shift`): the structural check
//! refuses a lifted shift whose steps are not the rule's (a rotation the
//! wrong way, the mask of the low bits for the high ones, the sign word
//! left out, a step missing, a value's ancilla for `2^n`), and, with Z3,
//! every shift lemma of each op at each width proves, and each op's lemma
//! refutes a changed template: so each lemma's claim is exercised. A shift
//! by a value in a loop lifted in place is its one expression, as before
//! #367, and the `2^n` word of one before the loop is no LLVM value at the
//! loop's top ([`a_shift_by_a_value_in_a_loop_lifted_in_place_is_checked`]).

use recant_lift::Lifted;
use recant_smt::cert::{self, Certificate, Outcome};
use recant_smt::lift_cfg::inv;
use recant_smt::lift_rules::{self, Template};
use recant_smt::lift_struct::check;
use recant_smt::llvm_ir::{self, Func};
use recant_syntax::ast::{BinOp, Expr, ExprKind, Stmt, StmtKind, UpdateOp};

// `native` is the recant-lift test's
#[allow(dead_code)]
#[path = "../../../recant-lift/tests/support/shift_loop.rs"]
mod shift_loop;

fn looped() -> (Func, Lifted) {
    let ir = shift_loop::SHIFT_LOOP;
    let l = recant_lift::lift(ir, "shift_loop").unwrap_or_else(|e| panic!("{e}"));
    let f = llvm_ir::read(ir, "shift_loop").unwrap_or_else(|e| panic!("{e}"));
    (f, l)
}

/// The loop fixture passes the structural check: the shift before the
/// loop as its steps, the one in the loop as its sum, and the loop's
/// relation, which states the steps' `2^n` word as no LLVM value (a `0`
/// there is refused: the relation would not hold).
#[test]
fn a_shift_by_a_value_in_a_loop_lifted_in_place_is_checked() {
    let (f, l) = looped();
    assert!(l.unrolled.is_empty() && l.headers.len() == 1, "in place");
    let found = check(&f, &l).unwrap_or_else(|e| panic!("{e}"));
    let lshr = |c: &&Certificate| c.name == "lift-rule lshr";
    assert_eq!(
        found.lemmas.iter().filter(lshr).count(),
        2,
        "the steps and the sum"
    );
}

/// With Z3: every lemma of the loop fixture proves (the step form's and
/// the sum's `lshr`, the loop's update lemmas).
#[test]
#[ignore = "needs Z3: scripts/smt/setup.sh"]
fn every_lemma_of_the_loop_fixture_proves() {
    let (f, l) = looped();
    let certs = check(&f, &l).expect("checked").lemmas;
    let n = crate::proofs::prove_all("lift-shift-loop", &certs, &|_, _| String::new());
    assert_eq!(n, certs.len());
}

/// A loop-free function with each shift by a value at each width the
/// lifter takes, one by a constant (one expression, no steps), and a
/// run-time `urem` after them (its steps write two scratch words from 0).
const SHIFTS: &str = r#"target datalayout = "e-m:e-p270:32:32-p271:32:32-p272:64:64-i64:64-i128:128-f80:128-n8:16:32:64-S128"
define noundef i32 @shifts(i32 noundef %a, i32 noundef %n, i16 noundef %h, i16 noundef %k, i8 noundef %b, i8 noundef %j, i1 noundef %c, i1 noundef %d) unnamed_addr {
start:
  %s0 = shl i32 %a, %n
  %s1 = lshr i32 %a, %n
  %s2 = ashr i32 %a, %n
  %s3 = lshr i32 %a, 7
  %t0 = shl i16 %h, %k
  %t1 = lshr i16 %h, %k
  %t2 = ashr i16 %h, %k
  %u0 = shl i8 %b, %j
  %u1 = lshr i8 %b, %j
  %u2 = ashr i8 %b, %j
  %v0 = shl i1 %c, %d
  %v1 = lshr i1 %c, %d
  %v2 = ashr i1 %c, %d
  %q = urem i32 %a, %n
  %x0 = xor i32 %s0, %s1
  %x1 = xor i32 %x0, %s2
  %x2 = xor i32 %x1, %s3
  %y0 = xor i16 %t0, %t1
  %y1 = xor i16 %y0, %t2
  %z0 = xor i8 %u0, %u1
  %z1 = xor i8 %z0, %u2
  %w0 = xor i1 %v0, %v1
  %w1 = xor i1 %w0, %v2
  %e0 = zext i16 %y1 to i32
  %e1 = zext i8 %z1 to i32
  %e2 = zext i1 %w1 to i32
  %r0 = xor i32 %x2, %e0
  %r1 = xor i32 %r0, %e1
  %r2 = xor i32 %r1, %e2
  %r3 = xor i32 %r2, %q
  ret i32 %r3
}
"#;

fn shifts() -> (Func, Lifted) {
    let l = recant_lift::lift(SHIFTS, "shifts").unwrap_or_else(|e| panic!("{e}"));
    let f = llvm_ir::read(SHIFTS, "shifts").unwrap_or_else(|e| panic!("{e}"));
    (f, l)
}

/// The steps of the 32-bit `shl` (`%s0`) are at 0..3, the `lshr`'s at
/// 3..7, the `ashr`'s at 7..12, the shift by 7 at 12.
const LSHR: usize = 3;
const ASHR: usize = 7;

/// `shifts` with its compute half changed by `change`, the body rebuilt
/// `C; out ^= r; inv(C)` and the module lowered again: refused.
fn refuse(what: &str, change: &dyn Fn(&mut Vec<Stmt>)) {
    refuse_for(what, "", change);
}

/// [`refuse`], the refusal naming `why`.
fn refuse_for(what: &str, why: &str, change: &dyn Fn(&mut Vec<Stmt>)) {
    let (f, l) = changed(change);
    let e = check(&f, &l).expect_err(what);
    assert!(e.contains(why), "{what}: {e}");
    println!("lift-shift: {what}: refused: {e}");
}

/// `shifts` with its compute half changed by `change`, the body rebuilt
/// `C; out ^= r; inv(C)` and the module lowered again.
fn changed(change: &dyn Fn(&mut Vec<Stmt>)) -> (Func, Lifted) {
    let (f, mut l) = shifts();
    assert!(check(&f, &l).is_ok(), "shifts passes");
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
    (f, l)
}

/// The variable step `k` of `c` writes.
fn target(c: &[Stmt], k: usize) -> String {
    match &c[k].kind {
        StmtKind::Update { x, .. } => x.text.clone(),
        _ => panic!("not an update"),
    }
}

/// Every write and read of `from` in `c` made one of `to`.
fn renamed(c: &mut [Stmt], from: &str, to: &str) {
    let by = |x: &str| (x == from).then(|| recant_lift::ops::var(to));
    for s in c {
        if let StmtKind::Update { x, e, .. } = &mut s.kind {
            if x.text == from {
                x.text = to.to_string();
            }
            *e = lift_rules::subst(e, &by);
        }
    }
}

fn op_of(s: &mut Stmt) -> &mut UpdateOp {
    match &mut s.kind {
        StmtKind::Update { op, .. } => op,
        _ => panic!("not an update"),
    }
}

fn expr_of(s: &mut Stmt) -> &mut Expr {
    match &mut s.kind {
        StmtKind::Update { e, .. } => e,
        _ => panic!("not an update"),
    }
}

/// `0 - m` in `e` made `m - 1` (the low bits' mask for the high ones).
fn low_mask(e: &mut Expr) {
    if let ExprKind::Bin(BinOp::And, _, high) = &mut e.kind
        && let ExprKind::Bin(BinOp::Sub, z, m) = &mut high.kind
    {
        std::mem::swap(z, m);
        if let ExprKind::Lit(k) = &mut m.kind {
            *k = 1;
        }
    }
}

#[test]
fn near_misses_of_a_shift_are_refused() {
    let (_, l) = shifts();
    let c = &l.program.procs[0].body;
    // `%s3` (shift by constant 7) is a single-use pure expression folded into
    // `%x2` without an ancilla or stepped shift (#648).
    assert!(!l.values.contains_key("s3"), "constant shift folds pure");
    assert!(
        c.iter().any(|s| matches!(
            &s.kind,
            StmtKind::Update { e, .. } if matches!(e.kind, ExprKind::Shift(..))
        )),
        "the shift by 7 is folded as one shift expression"
    );
    refuse("2^n turned the wrong way", &|c| {
        *op_of(&mut c[1]) = UpdateOp::Rotr;
    });
    refuse("the lshr's word turned the wrong way", &|c| {
        *op_of(&mut c[LSHR + 3]) = UpdateOp::Rotl;
    });
    refuse("the low bits' mask for the high ones", &|c| {
        low_mask(expr_of(&mut c[LSHR + 2]));
    });
    refuse("the ashr's sign word left out", &|c| {
        c.remove(ASHR + 4);
    });
    // `m` starts at 0 (the lemma's premise): the shl's 2^n word taken
    // again for the lshr's (`%s1` would shift by `n + k`), refused at the
    // lshr; and the urem's remainder scratch written from that word (its
    // remainder would start at 2^n), refused at the urem
    refuse_for("another shift's 2^n word for this one's", "`%s1`:", &|c| {
        let (m0, m1) = (target(c, 0), target(c, LSHR));
        renamed(&mut c[LSHR..ASHR], &m1, &m0);
    });
    refuse_for(
        "a later write from 0 into a used 2^n word",
        "`%q`: scratch",
        &|c| {
            let m0 = target(c, 0);
            let k = (0..c.len())
                .find(|&k| target(c, k).contains("div_0"))
                .expect("the urem's remainder scratch");
            let r = target(c, k);
            renamed(c, &r, &m0);
        },
    );
    refuse("the lshr's turn missing", &|c| {
        c.remove(LSHR + 3);
    });
    // refused at the shift itself, not only at the later value's own
    // write of its ancilla
    let v = l.values["t0"].clone();
    let why = format!("`%s0`: `{v}` is not a fresh ancilla of no value");
    refuse_for("a value's ancilla for 2^n", &why, &|c| {
        let m = match &c[0].kind {
            StmtKind::Update { x, .. } => x.text.clone(),
            _ => panic!("not an update"),
        };
        let to = |x: &str| (x == m).then(|| recant_lift::ops::var(&v));
        for s in &mut c[..3] {
            if let StmtKind::Update { x, e, .. } = &mut s.kind {
                if x.text == m {
                    x.text = v.clone();
                }
                *e = lift_rules::subst(e, &to);
            }
        }
    });
}

/// The sum over every amount, a shift by a value's one expression, is
/// checked in straight-line code too (`lift_shift::chosen` takes the steps
/// only when the statement is not it): the lshr's steps replaced by the
/// sum into its ancilla pass, with the sum's own lemma. The lifter emits
/// the sum only in loops lifted in place; this keeps the check of the two
/// forms the same everywhere.
#[test]
fn the_sum_in_straight_code_is_its_rule_instance() {
    let (f, l) = changed(&|c| {
        let t = target(c, LSHR + 2);
        let (a, n) = match (&c[LSHR + 2].kind, &c[LSHR + 3].kind) {
            (StmtKind::Update { e: and, .. }, StmtKind::Update { e: n, .. }) => match &and.kind {
                ExprKind::Bin(BinOp::And, a, _) => ((**a).clone(), n.clone()),
                _ => panic!("not the lshr's mask"),
            },
            _ => panic!("not updates"),
        };
        let arg = |e: Expr| recant_lift::ops::Arg { e, k: None };
        let sum = recant_lift::ops::shifted(recant_lift::llvm::Bin::Lshr, 32, &arg(a), &arg(n));
        let s = recant_lift::walk::update(UpdateOp::Xor, &t, sum);
        c.splice(LSHR..ASHR, [s]);
    });
    let found = check(&f, &l).unwrap_or_else(|e| panic!("{e}"));
    let lshr = |c: &&Certificate| c.name == "lift-rule lshr";
    // the i32 sum's, the i16, i8 and i1 steps', the shift by 7's
    assert_eq!(found.lemmas.iter().filter(lshr).count(), 5);
}

/// The shift lemmas of `shifts`, sorted by query and deduplicated.
fn lemmas() -> Vec<Certificate> {
    let (f, l) = shifts();
    let mut certs = check(&f, &l).expect("checked").lemmas;
    certs.retain(|c| {
        ["shl", "lshr", "ashr"]
            .iter()
            .any(|r| c.name == format!("lift-rule {r}"))
    });
    certs.sort_by(|a, b| a.query.cmp(&b.query));
    certs.dedup_by(|a, b| a.query == b.query);
    certs
}

/// With Z3: every shift lemma of `shifts` proves, 3 ops at 4 widths by a
/// value and the shift by a constant.
#[test]
#[ignore = "needs Z3: scripts/smt/setup.sh"]
fn every_shift_lemma_proves() {
    let certs = lemmas();
    assert_eq!(certs.len(), 13);
    let n = crate::proofs::prove_all("lift-shift", &certs, &|_, _| String::new());
    assert_eq!(n, certs.len());
}

/// Instruction `name` of `shifts`, its template's steps changed by
/// `change`, its lemma: refuted by Z3.
fn refuted(name: &str, change: &dyn Fn(&mut Vec<Stmt>)) {
    let (f, _) = shifts();
    let i = f.blocks[0]
        .insts
        .iter()
        .find(|i| i.name.as_deref() == Some(name))
        .expect("the instruction");
    let mut m = lift_rules::matched(i).expect("matched");
    // the step form, as the structural check takes it outside loops
    let recant_lift::rules::Form::Shift(op) = m.rule.form else {
        panic!("{name}: not a shift");
    };
    let x = |k: usize| recant_lift::ops::Arg {
        e: recant_lift::ops::var(&lift_rules::operand(k)),
        k: None,
    };
    let steps = recant_smt::lift_shift::template(op, i.width, &x(0), &x(1));
    let mut bad = steps.clone();
    change(&mut bad);
    assert_ne!(bad, steps, "{name}: changed");
    m.template = Template::Shift(bad);
    let lemma = lift_rules::lemmas(i, &m).expect("built").remove(0);
    let v = cert::prove(&crate::support::z3(), &lemma).expect("ran");
    assert!(
        matches!(v.outcome, Outcome::Refuted(_)),
        "{name}: {:?}",
        v.outcome
    );
    println!(
        "lift-shift: `%{name}` changed: refuted (rlimit {})",
        v.rlimit
    );
}

/// With Z3: each op's lemma refutes a template changed where only it
/// would see it (the steps are the template's own, so the structural
/// check passes them): the shl's 2^n turned right; the 8-bit shl's mask
/// left out (its word passes 2^8); the lshr's low mask for the high one;
/// the ashr's sign word left out; the 16-bit ashr's turn the wrong way.
#[test]
#[ignore = "needs Z3: scripts/smt/setup.sh"]
fn a_changed_shift_template_is_refuted_by_its_lemma() {
    refuted("s0", &|s| *op_of(&mut s[1]) = UpdateOp::Rotr);
    refuted("u0", &|s| {
        let e = expr_of(&mut s[2]);
        if let ExprKind::Bin(BinOp::And, word, _) = &e.kind {
            *e = (**word).clone();
        }
    });
    refuted("s1", &|s| low_mask(expr_of(&mut s[2])));
    refuted("s2", &|s| {
        s.pop();
    });
    refuted("t2", &|s| *op_of(&mut s[3]) = UpdateOp::Rotl);
}
