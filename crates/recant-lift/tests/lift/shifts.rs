//! The shift forms of `recant_lift::rules::shift_steps` (#367) against
//! Rust's shifts at every width the lifter takes (`i1`, `i8`, `i16`,
//! `i32`), on edge and sampled operands and every amount: a shift by a
//! value, its steps run statement by statement on words that start 0 and
//! then undone (the uncompute half), so both words are 0 again; and a
//! shift by a constant (`ops::shifted`), one expression. An amount of `w`
//! or more is poison in LLVM: the word need only stay below `2^w`. A
//! shift by a value is also one expression, the sum over every amount,
//! the form a loop lifted in place takes (as before #367): it is checked
//! the same way, and [`shift_loop`]'s fixture lifts with it in place. The
//! lift certificates prove each real instance only; the widths and
//! amounts no real program has are checked here. Each expression is
//! evaluated by `recant_lift::ops::eval`, each update by R-MIR's own
//! (`recant_mir::eval::apply`).
//!
//! **Work.** The sweep of the one-expression forms runs under a budget
//! (`recant_meter_budgets`, as #377's division sweeps do): it counts each
//! expression it evaluates as it evaluates it and charges the count once,
//! at its end, as `Unit::Sweep`. The other tests here are light.

use recant_ast::ast::{BinOp, Expr, ExprKind, ShiftOp, Stmt, StmtKind, UpdateOp};
use recant_lift::embed::invert;
use recant_lift::llvm::{Bin, Inst, Intrinsic, Op, Operand};
use recant_lift::ops::{self, Arg};
use recant_lift::relation::Holds;
use recant_lift::rules::{Form, funnel_steps, rule, shift_steps};
use recant_lift::walk::Role;

use crate::shift_loop;

/// The widths of the lifter's subset.
const WIDTHS: [u32; 4] = [1, 8, 16, 32];

const SHIFTS: [Bin; 3] = [Bin::Shl, Bin::Lshr, Bin::Ashr];

fn mask(w: u32) -> u32 {
    if w >= 32 { u32::MAX } else { (1 << w) - 1 }
}

/// A fixed sequence of words (xorshift32).
struct Words(u32);

impl Words {
    fn next(&mut self) -> u32 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 17;
        self.0 ^= self.0 << 5;
        self.0
    }
}

/// Evaluate `e` directly against `env` without cloning the AST, matching
/// `recant_lift::ops::eval` semantics exactly (logical `!`, saturating-to-0
/// shifts for amounts >= 32, wrapping `+`/`-`/`*`).
fn eval(e: &Expr, env: &[(&str, u32)]) -> u32 {
    match &e.kind {
        ExprKind::Lit(k) => *k,
        ExprKind::Var(n) => env
            .iter()
            .find_map(|&(k, v)| (k == n.text).then_some(v))
            .expect("every variable has a word"),
        ExprKind::Not(a) => u32::from(eval(a, env) == 0),
        ExprKind::Wide(lane, _) => panic!("no word for {lane:?}"),
        ExprKind::Shift(op, a, k) => {
            let x = eval(a, env);
            match op {
                ShiftOp::Left => x.checked_shl(*k).unwrap_or(0),
                ShiftOp::Right => x.checked_shr(*k).unwrap_or(0),
            }
        }
        ExprKind::Bin(op, a, b) => {
            let (x, y) = (eval(a, env), eval(b, env));
            match op {
                BinOp::Add => x.wrapping_add(y),
                BinOp::Sub => x.wrapping_sub(y),
                BinOp::Xor => x ^ y,
                BinOp::And => x & y,
                BinOp::Or => x | y,
                BinOp::Mul => x.wrapping_mul(y),
                BinOp::Eq => u32::from(x == y),
                BinOp::Lt => u32::from(x < y),
                BinOp::Shl
                | BinOp::Shr
                | BinOp::Sar
                | BinOp::Div
                | BinOp::Rem
                | BinOp::SDiv
                | BinOp::SRem => op.word(x, y).expect("defined binop"),
            }
        }
    }
}

#[test]
fn fast_eval_matches_ops_eval_on_not_and_overshifts() {
    let span = ops::lit(0).span;
    let not = |a: Expr| Expr {
        kind: ExprKind::Not(Box::new(a)),
        span,
    };
    let shift = |op: ShiftOp, a: Expr, k: u32| Expr {
        kind: ExprKind::Shift(op, Box::new(a), k),
        span,
    };
    let cases = [
        not(ops::lit(0)),
        not(ops::lit(1)),
        not(ops::lit(7)),
        not(not(ops::lit(7))),
        shift(ShiftOp::Left, ops::lit(1), 31),
        shift(ShiftOp::Left, ops::lit(1), 32),
        shift(ShiftOp::Left, ops::lit(0xffff_ffff), 40),
        shift(ShiftOp::Right, ops::lit(0x8000_0000), 31),
        shift(ShiftOp::Right, ops::lit(0x8000_0000), 32),
        shift(ShiftOp::Right, ops::lit(0xffff_ffff), 64),
    ];
    for expr in &cases {
        assert_eq!(Some(eval(expr, &[])), ops::eval(expr), "{expr:?}");
    }
}

/// Run update `s` on `env` (R-MIR refuses an update that reads its own
/// variable; none does).
fn run(s: &Stmt, env: &mut [(&str, u32)]) {
    let StmtKind::Update { op, x, e } = &s.kind else {
        panic!("a shift step is an update");
    };
    assert!(!ops::reads(e, &x.text), "a step reads its own word");
    let k = eval(e, env);
    let slot = env
        .iter_mut()
        .find(|(name, _)| *name == x.text)
        .expect("variable exists");
    slot.1 = recant_mir::eval::apply(*op, slot.1, k);
}

/// The edges of width `w` (0, 1, the top bit, the top words) and `n`
/// sampled words, each below `2^w`.
fn operands(w: u32, n: usize, g: &mut Words) -> Vec<u32> {
    let m = mask(w);
    let mut xs = vec![0, 1, 2, m, m - 1, m >> 1, (m >> 1) + 1];
    xs.extend((0..n).map(|_| g.next() & m));
    xs.retain(|&x| x <= m);
    xs.sort_unstable();
    xs.dedup();
    xs
}

/// The amounts at width `w`: every one below `w`, and the poison ones
/// `w`, `w + 1`, 31, 32, 33 and the top word that fit in `w` bits.
fn amounts(w: u32) -> Vec<u32> {
    let mut ns: Vec<u32> = (0..w).collect();
    ns.extend([w, w + 1, 31, 32, 33, mask(w)]);
    ns.retain(|&n| n <= mask(w));
    ns.sort_unstable();
    ns.dedup();
    ns
}

/// LLVM's shift of the `w`-bit `a` by `n < w`, zero-extended.
fn reference(op: Bin, w: u32, a: u32, n: u32) -> u32 {
    let m = mask(w);
    match op {
        Bin::Shl => (a << n) & m,
        Bin::Lshr => a >> n,
        _ => {
            let signed = ((a << (32 - w)) as i32) >> (32 - w);
            (signed >> n) as u32 & m
        }
    }
}

fn var(name: &str) -> Arg {
    Arg {
        e: ops::var(name),
        k: None,
    }
}

/// Each shift by a value is its steps on `m` and `t` (0 before), `t` the
/// shift for every amount below `w` and below `2^w` for every amount;
/// the steps undone leave both words 0. Every rule of the three is the
/// shift form.
#[test]
fn every_shift_by_a_value_agrees_with_the_reference() {
    for op in SHIFTS {
        let name = format!("{op:?}").to_lowercase();
        let r = rule(&name).expect("a shift rule");
        assert!(matches!(r.form, Form::Shift(o) if o == op), "{name}");
    }
    let mut g = Words(0x9e37_79b9);
    let (mut n_runs, mut poison) = (0, 0);
    for w in WIDTHS {
        let xs = operands(w, 40, &mut g);
        for op in SHIFTS {
            let steps = shift_steps(op, w, &var("a"), &var("n"), "m", "t");
            let undo = invert(&steps).expect("the steps invert");
            assert_eq!(
                steps.len(),
                if op == Bin::Shl {
                    3
                } else {
                    4 + (op == Bin::Ashr) as usize
                }
            );
            for n in amounts(w) {
                for &a in &xs {
                    let mut env = [("a", a), ("n", n), ("m", 0), ("t", 0)];
                    steps.iter().for_each(|s| run(s, &mut env));
                    let got = env[3].1;
                    match n < w {
                        true => {
                            assert_eq!(got, reference(op, w, a, n), "{op:?} {a:#x} by {n} at {w}")
                        }
                        false => poison += 1,
                    }
                    assert!(got <= mask(w), "{op:?} {a:#x} by {n} at {w}: {got:#x}");
                    undo.iter().for_each(|s| run(s, &mut env));
                    assert_eq!((env[2].1, env[3].1, env[0].1, env[1].1), (0, 0, a, n));
                    n_runs += 1;
                }
            }
        }
    }
    println!("shifts: {n_runs} shifts by a value agree ({poison} of them poison, below 2^w)");
}

/// A shift as one expression (`ops::shifted`): by a constant, the shift
/// below `w` and 0 from `w` up; by a value, the sum over every amount,
/// the shift for every amount below `w` and below `2^w` past it.
#[test]
fn every_shift_as_one_expression_agrees_with_the_reference() {
    let _budget = recant_meter_budgets::budget!();
    let mut g = Words(0x2545_f491);
    let mut work = 0u64;
    for w in WIDTHS {
        let xs = operands(w, 40, &mut g);
        for op in SHIFTS {
            let by_value = ops::shifted(op, w, &var("a"), &var("n"));
            for k in amounts(w) {
                let amt = Arg {
                    e: ops::lit(k),
                    k: Some(k),
                };
                let e = ops::shifted(op, w, &var("a"), &amt);
                for &a in &xs {
                    let env = [("a", a), ("n", k)];
                    let (got, sum) = (eval(&e, &env), eval(&by_value, &env));
                    work += 2;
                    match k < w {
                        true => {
                            let want = reference(op, w, a, k);
                            assert_eq!((got, sum), (want, want), "{op:?} {a:#x} by {k} at {w}");
                        }
                        false => assert_eq!(got, 0, "{op:?} {a:#x} by {k} at {w}"),
                    }
                    assert!(sum <= mask(w), "{op:?} {a:#x} by {k} at {w}: {sum:#x}");
                }
            }
        }
    }
    recant_meter::charge(recant_meter::Unit::Sweep, work);
    println!("shifts: {work} expressions evaluated");
}

/// The fixture lifts with its loop in place: the shift before the loop is
/// stepped, the one inside is the sum (no turn in the loop), and the run
/// is the function's. At the loop's top the relation states the shift's
/// `2^n` word as no LLVM value, never 0 (`Walk::shift`'s `path.lost`).
#[test]
fn a_shift_by_a_value_in_a_loop_lifted_in_place_is_its_sum() {
    let l =
        recant_lift::lift(shift_loop::SHIFT_LOOP, "shift_loop").unwrap_or_else(|e| panic!("{e}"));
    assert!(l.unrolled.is_empty() && l.headers.len() == 1, "in place");
    let body = &l.program.procs[0].body;
    let turns = |ss: &[Stmt]| {
        ss.iter()
            .filter(|s| {
                matches!(
                    &s.kind,
                    StmtKind::Update {
                        op: UpdateOp::Rotl | UpdateOp::Rotr,
                        ..
                    }
                )
            })
            .count()
    };
    let in_loop: usize = body
        .iter()
        .map(|s| match &s.kind {
            StmtKind::Loop { b, r, .. } => turns(b) + turns(r),
            _ => 0,
        })
        .sum();
    assert_eq!(
        (turns(body), in_loop),
        (4, 0),
        "the steps before, the sum inside"
    );
    let power = l
        .roles
        .iter()
        .position(|r| *r == Role::Power)
        .expect("a 2^n word");
    let at = l.inputs.len() + 1 + power;
    assert_ne!(
        l.headers[0].holds[at],
        Holds::Zero,
        "2^n stated as 0 at the loop's top"
    );
    let c = l.checked().expect("checked");
    for (a, b, n) in [
        (0x1234_5678, 0x9abc_def0, 7),
        (1, 2, 1),
        (u32::MAX, 0, 31),
        (5, 0x8000_0000, 40),
    ] {
        let end = recant_mir::interp::run(
            &c,
            recant_mir::ir::Dir::Forward,
            recant_lift::FUEL,
            64,
            &l.store(&[a, b, n]),
        )
        .unwrap_or_else(|e| panic!("{a:#x} {b:#x} {n}: {e:?}"));
        assert_eq!(
            end[l.out()],
            shift_loop::native(a, b, n),
            "{a:#x} {b:#x} {n}"
        );
    }
}

const FUNNELS: [(Intrinsic, &str); 2] = [(Intrinsic::Fshl, "fshl"), (Intrinsic::Fshr, "fshr")];

/// LLVM's funnel shift `f` of `w`-bit `a` and `b` by `n` (`n % w`).
fn ref_funnel(f: Intrinsic, w: u32, a: u32, b: u32, n: u32) -> u32 {
    let k = n % w;
    let ab = (u64::from(a) << w) | u64::from(b);
    let out = match f {
        Intrinsic::Fshl => ab >> (w - k),
        _ => ab >> k,
    };
    (out as u32) & mask(w)
}

/// Each funnel shift by a value (`funnel_steps`) and as one expression
/// (`ops::funnel`, `ops::of`) agrees with LLVM's `a:b` shift modulo `w`
/// on every amount (including `n >= w`, never poison), and undoes to 0.
#[test]
fn every_funnel_shift_agrees_with_the_reference() {
    for (f, name) in FUNNELS {
        let r = rule(name).expect("a funnel rule");
        assert!(
            matches!(r.form, Form::Funnel(o) if o == f) && r.pre.is_empty(),
            "{name}"
        );
    }
    let mut g = Words(0x517c_c1b7);
    let mut n_runs = 0usize;
    for w in WIDTHS {
        let xs = operands(w, 10, &mut g);
        for (f, _) in FUNNELS {
            let steps = funnel_steps(f, w, &var("a"), &var("b"), &var("n"), "m", "t");
            let undo = invert(&steps).expect("funnel steps invert");
            let want_len = match (w == 32, f) {
                (true, Intrinsic::Fshl) => 5,
                (true, _) => 4,
                (false, Intrinsic::Fshl) => 3,
                (false, _) => 4,
            };
            assert_eq!(steps.len(), want_len, "{f:?} at i{w}");
            let sum_e = ops::funnel(f, w, &var("a"), &var("b"), &var("n"));
            assert_eq!(ops::intrinsic(f, w, &[var("a"), var("b"), var("n")]), sum_e);
            let inst = Inst {
                name: "r".into(),
                width: w,
                arg_width: w,
                op: Op::Intrinsic(
                    f,
                    vec![
                        Operand::Local("a".into()),
                        Operand::Local("b".into()),
                        Operand::Local("n".into()),
                    ],
                ),
                line: 1,
            };
            let of_e = ops::of(&inst, &[var("a"), var("b"), var("n")]).expect("ops::of funnel");
            assert_eq!(of_e, sum_e);
            for n in amounts(w) {
                let amt_k = Arg {
                    e: ops::lit(n),
                    k: Some(n),
                };
                let const_e = ops::funnel(f, w, &var("a"), &var("b"), &amt_k);
                for &a in &xs {
                    for &b in &xs {
                        let mut env = [("a", a), ("b", b), ("n", n), ("m", 0), ("t", 0)];
                        let want = ref_funnel(f, w, a, b, n);
                        assert_eq!(
                            eval(&const_e, &env),
                            want,
                            "const {f:?} ({a:#x},{b:#x}) by {n} at {w}"
                        );
                        assert_eq!(
                            eval(&sum_e, &env),
                            want,
                            "sum {f:?} ({a:#x},{b:#x}) by {n} at {w}"
                        );
                        steps.iter().for_each(|s| run(s, &mut env));
                        assert_eq!(env[4].1, want, "steps {f:?} ({a:#x},{b:#x}) by {n} at {w}");
                        undo.iter().for_each(|s| run(s, &mut env));
                        assert_eq!(
                            (env[3].1, env[4].1, env[0].1, env[1].1, env[2].1),
                            (0, 0, a, b, n)
                        );
                        n_runs += 1;
                    }
                }
            }
        }
    }
    assert!(n_runs > 10_000, "{n_runs}");
}

/// Stepped funnel before an in-place loop (`Role::Power` lost at loop top)
/// and pure sum funnel inside the loop lift and run on `recant_mir::interp`.
#[test]
fn a_funnel_shift_by_a_value_before_and_in_an_in_place_loop_runs() {
    let ir = r#"target datalayout = "e-m:e-p270:32:32-p271:32:32-p272:64:64-i64:64-i128:128-f80:128-n8:16:32:64-S128"
define noundef i32 @funnel_loop(i32 noundef %0, i32 noundef %1, i32 noundef %n) unnamed_addr {
start:
  %p = tail call i32 @llvm.fshr.i32(i32 %0, i32 %1, i32 %n)
  br label %bb1
bb1:
  %i = phi i32 [ 0, %start ], [ %i1, %bb1 ]
  %b = phi i32 [ %1, %start ], [ %b1, %bb1 ]
  %a = phi i32 [ %p, %start ], [ %a1, %bb1 ]
  %s = tail call i32 @llvm.fshl.i32(i32 %b, i32 %n, i32 %b)
  %a1 = add i32 %a, %s
  %b1 = xor i32 %b, -1640531527
  %i1 = add nuw i32 %i, 1
  %c1 = icmp ult i32 %a1, %b1
  %c2 = icmp ult i32 %i1, %n
  %c = and i1 %c2, %c1
  br i1 %c, label %bb1, label %bb9
bb9:
  %r = xor i32 %a1, %b1
  %r1 = xor i32 %r, %i1
  ret i32 %r1
}
"#;
    let l = recant_lift::lift(ir, "funnel_loop").expect("lifts");
    assert!(l.unrolled.is_empty() && l.headers.len() == 1);
    let power = l
        .roles
        .iter()
        .position(|r| *r == Role::Power)
        .expect("2^k word");
    assert_ne!(l.headers[0].holds[l.inputs.len() + 1 + power], Holds::Zero);
    let c = l.checked().expect("checked");
    for (a0, b0, n) in [(0x1234_5678, 0x9abc_def0, 5), (0, u32::MAX, 0), (9, 3, 37)] {
        let end = recant_mir::interp::run(
            &c,
            recant_mir::ir::Dir::Forward,
            recant_lift::FUEL,
            64,
            &l.store(&[a0, b0, n]),
        )
        .expect("runs");
        let (mut a, mut b, mut i) = (ref_funnel(Intrinsic::Fshr, 32, a0, b0, n), b0, 0u32);
        let want = loop {
            a = a.wrapping_add(ref_funnel(Intrinsic::Fshl, 32, b, n, b));
            b ^= 0x9e37_79b9;
            i = i.wrapping_add(1);
            if !(a < b && i < n) {
                break a ^ b ^ i;
            }
        };
        assert_eq!(end[l.out()], want);
    }
}

/// Regression for #616 (PR #615 review): an LLVM value named `%shift.r`
/// (or `%shift.s`) must not collide with the internal `Role::Power` ancilla
/// of `%r = fshl.i32(...)` or `%s = shl i32 ...`.
#[test]
fn funnel_and_shift_power_ancillas_do_not_collide_with_llvm_value_names() {
    let ir = r#"target datalayout = "e-m:e-p270:32:32-p271:32:32-p272:64:64-i64:64-i128:128-f80:128-n8:16:32:64-S128"
define noundef i32 @collide_funnel_shift(i32 noundef %n) unnamed_addr {
start:
  %shift.r = icmp eq i32 %n, 0
  %r = tail call i32 @llvm.fshl.i32(i32 1, i32 0, i32 %n)
  %shift.s = icmp eq i32 %n, 0
  %s = shl i32 1, %n
  %c = zext i1 %shift.r to i32
  %d = zext i1 %shift.s to i32
  %t1 = add i32 %r, %s
  %t2 = xor i32 %t1, %c
  %out = xor i32 %t2, %d
  ret i32 %out
}
"#;
    let l = recant_lift::lift(ir, "collide_funnel_shift").expect("lifts");
    let c = l.checked().expect("checked");
    assert_eq!(
        l.roles.iter().filter(|r| **r == Role::Power).count(),
        2,
        "two distinct Power ancillas"
    );
    for n in [0u32, 1, 5, 31] {
        let init = l.store(&[n]);
        let end = recant_mir::interp::run(
            &c,
            recant_mir::ir::Dir::Forward,
            recant_lift::FUEL,
            64,
            &init,
        )
        .expect("forward");
        let want = ref_funnel(Intrinsic::Fshl, 32, 1, 0, n).wrapping_add(1u32 << n);
        assert_eq!(end[l.out()], want, "n={n}");
        let back = recant_mir::interp::run(
            &c,
            recant_mir::ir::Dir::Backward,
            recant_lift::FUEL,
            64,
            &end,
        )
        .expect("backward");
        assert_eq!(back, init, "backward n={n}");
    }
}
