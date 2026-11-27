//! The division forms of `recant_lift::divide` (#366) against `/` and `%`
//! on edge and sampled operands, the divisor never 0 (LLVM's
//! precondition): each division by a constant (one expression: a shift,
//! a mask, or a multiply by the reciprocal when its product fits in the
//! word; else the steps), and the in-place restoring steps of a run-time
//! divisor, run statement by statement and then undone, so both
//! scratch words are 0 again. The lift certificates prove each real
//! instance only; widths and constants no real program has are checked
//! here. Each expression is evaluated by `recant_lift::ops::eval`, on
//! operands zero-extended below `2^w`.
//!
//! **Work.** Both sweeps run under a budget (`recant_meter_budgets`,
//! #377). The steps here are run by this file's own runner, not by
//! `recant_mir::interp`, so each sweep counts them as they run and charges
//! them once, at its end, as `Unit::Sweep`: one per statement run (forward
//! and, for a run-time divisor, undone) and one per result expression
//! evaluated.

use recant_lift::divide::divide;
use recant_lift::embed::invert;
use recant_lift::llvm::Div;
use recant_lift::ops::{self, Arg};
use recant_syntax::ast::{Expr, ExprKind, StmtKind, UpdateOp};
use std::collections::HashMap;

/// Every width checked.
const WIDTHS: [u32; 14] = [1, 2, 3, 5, 7, 8, 9, 12, 15, 16, 17, 24, 31, 32];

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

/// `e` with each variable replaced by its word in `env`, evaluated.
fn eval(e: &Expr, env: &HashMap<String, u32>) -> u32 {
    fn subst(e: &Expr, env: &HashMap<String, u32>) -> Expr {
        let mut out = e.clone();
        match &mut out.kind {
            ExprKind::Var(n) => return ops::lit(env[&n.text]),
            ExprKind::Not(a) | ExprKind::Shift(_, a, _) => **a = subst(a, env),
            ExprKind::Bin(_, a, b) => {
                **a = subst(a, env);
                **b = subst(b, env);
            }
            ExprKind::Lit(_) => {}
        }
        out
    }
    ops::eval(&subst(e, env)).expect("every variable has a word")
}

/// The edges of width `w` around `c` (0, 1, the multiples of `c` and their
/// neighbours, the top words) and `n` sampled words, each below `2^w`.
fn dividends(w: u32, c: u32, n: usize, g: &mut Words) -> Vec<u32> {
    let m = u64::from(mask(w));
    let mut xs: Vec<u64> = vec![0, 1, 2, m, m - 1, m >> 1, (m >> 1) + 1];
    let c = u64::from(c);
    for k in [1, 2, 3, m / c.max(1), m / c.max(1) - 1] {
        let x = k * c;
        xs.extend([x.wrapping_sub(1), x, x + 1]);
    }
    xs.extend((0..n).map(|_| u64::from(g.next())));
    xs.into_iter()
        .filter(|&x| x <= m)
        .map(|x| x as u32)
        .collect()
}

/// The divisors checked at width `w`: every one up to 300, every `2^k`
/// and `2^k +- 1`, the largest primes below 2^16 and 2^32 that fit, and
/// `n` sampled words.
fn divisors(w: u32, n: usize, g: &mut Words) -> Vec<u32> {
    let m = mask(w);
    let mut cs: Vec<u32> = (1..=300).collect();
    for k in 1..=w {
        let p = mask(k).wrapping_add(1);
        cs.extend([p.wrapping_sub(1), p, p.wrapping_add(1)]);
    }
    cs.extend([641, 65521, 6_700_417, 4_294_967_291]);
    cs.extend((0..n).map(|_| g.next()));
    cs.retain(|&c| c != 0 && c <= m);
    cs.sort_unstable();
    cs.dedup();
    cs
}

fn reference(d: Div, a: u32, b: u32) -> u32 {
    match d {
        Div::Udiv => a / b,
        Div::Urem => a % b,
    }
}

const DIVS: [Div; 2] = [Div::Udiv, Div::Urem];

/// A division by a power of two, or by a constant whose reciprocal's
/// product fits in the word, is one expression with no step; any other
/// constant takes the steps.
/// Either is `/` or `%` on every dividend checked.
fn check_constant_divisions(widths: &[u32], rand_c: usize, rand_a: usize, c_step: usize) {
    let mut g = Words(0x9e37_79b9);
    let x = Arg {
        e: ops::var("a"),
        k: None,
    };
    let (mut n, mut work) = (0, 0u64);
    for &w in widths {
        let cs = divisors(w, rand_c, &mut g);
        for c in cs
            .iter()
            .enumerate()
            .filter(|(i, _)| *i == 0 || *i + 1 == cs.len() || i % c_step == 0)
            .map(|(_, c)| *c)
        {
            let b = Arg {
                e: ops::lit(c),
                k: Some(c),
            };
            let xs = dividends(w, c, rand_a, &mut g);
            for d in DIVS {
                let names = ["r", "q"];
                let (steps, e) = divide(d, w, &x, &b, |i| names[i].to_string());
                let one = c.is_power_of_two() || recant_lift::rules::reciprocal(w, c).is_some();
                assert_eq!(steps.is_empty(), one, "{d:?} by {c} at {w}: steps");
                for &a in &xs {
                    let mut env = HashMap::from([
                        ("a".to_string(), a),
                        ("r".to_string(), 0),
                        ("q".to_string(), 0),
                    ]);
                    for s in &steps {
                        run(s, &mut env, &mut work);
                    }
                    let got = eval(&e, &env);
                    work += 1;
                    assert_eq!(got, reference(d, a, c), "{d:?} {a} by {c} at {w} bits");
                    n += 1;
                }
            }
        }
    }
    recant_meter::charge(recant_meter::Unit::Sweep, work);
    println!("divisions: {n} divisions by a constant agree ({work} steps)");
}

#[test]
fn constant_divisions_sample_agree_with_the_reference() {
    check_constant_divisions(&[1, 8, 16, 32], 4, 4, 20);
}

#[test]
#[ignore = "tier2"]
fn tier2_every_division_by_a_constant_agrees_with_the_reference() {
    let _budget = recant_meter_budgets::budget!();
    check_constant_divisions(&WIDTHS, 40, 24, 1);
}

/// A division by a run-time divisor is the in-place steps on two scratch
/// words: run forward they give `/` or `%`, and run undone after it they
/// leave both scratch words 0 again.
fn check_restoring_divisions(widths: &[u32], rand_c: usize, rand_a: usize, c_step: usize) {
    let mut g = Words(0x2545_f491);
    let (x, b) = (
        Arg {
            e: ops::var("a"),
            k: None,
        },
        Arg {
            e: ops::var("b"),
            k: None,
        },
    );
    let (mut n, mut work) = (0, 0u64);
    for &w in widths {
        for d in DIVS {
            let names = ["r", "q"];
            let (steps, e) = divide(d, w, &x, &b, |i| names[i].to_string());
            assert_eq!(steps.len(), 1 + 2 * w as usize, "{d:?} at {w}: steps");
            let undo = invert(&steps).expect("no burn");
            let cs = divisors(w, rand_c, &mut g);
            for c in cs
                .iter()
                .enumerate()
                .filter(|(i, _)| *i == 0 || *i + 1 == cs.len() || i % c_step == 0)
                .map(|(_, c)| *c)
            {
                for a in dividends(w, c, rand_a, &mut g) {
                    let mut env = HashMap::from([
                        ("a".to_string(), a),
                        ("b".to_string(), c),
                        ("r".to_string(), 0),
                        ("q".to_string(), 0),
                    ]);
                    for s in &steps {
                        run(s, &mut env, &mut work);
                    }
                    let got = eval(&e, &env);
                    work += 1;
                    assert_eq!(got, reference(d, a, c), "{d:?} {a} by {c} at {w} bits");
                    for s in &undo {
                        run(s, &mut env, &mut work);
                    }
                    assert_eq!((env["r"], env["q"]), (0, 0), "{a} by {c} at {w}: undone");
                    n += 1;
                }
            }
        }
    }
    recant_meter::charge(recant_meter::Unit::Sweep, work);
    println!("divisions: {n} restoring divisions agree and undo ({work} steps)");
}

#[test]
fn restoring_divisions_sample_agrees_with_the_reference_and_undoes() {
    check_restoring_divisions(&[1, 8, 16, 32], 2, 2, 20);
}

#[test]
#[ignore = "tier2"]
fn tier2_every_restoring_division_agrees_with_the_reference_and_undoes() {
    let _budget = recant_meter_budgets::budget!();
    check_restoring_divisions(&WIDTHS, 12, 6, 1);
}

/// `x op= e` on the words in `env` (R-MIR's wrapping `+=`, `-=`, `^=`),
/// counted in `work` (one step per statement run).
fn run(s: &recant_syntax::ast::Stmt, env: &mut HashMap<String, u32>, work: &mut u64) {
    *work += 1;
    let StmtKind::Update { op, x, e } = &s.kind else {
        panic!("a division step is not an update");
    };
    let v = eval(e, env);
    let old = env[&x.text];
    let new = match op {
        UpdateOp::Xor => old ^ v,
        UpdateOp::Add => old.wrapping_add(v),
        UpdateOp::Sub => old.wrapping_sub(v),
        UpdateOp::Rotl | UpdateOp::Rotr => panic!("a division step turns"),
    };
    env.insert(x.text.clone(), new);
}
