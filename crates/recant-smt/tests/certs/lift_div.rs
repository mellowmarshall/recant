//! The division chain (#158, `lift_div`): the structural check refuses a
//! lifted division whose steps do not chain (a step missing, a step at
//! the wrong bit, a step on the wrong scratch, the wrong end, a wrong
//! comparison), and, with Z3, every chain lemma of a 32-bit run-time
//! `udiv` and `urem` proves, and the Euclid reading is SMT-LIB's at 8
//! bits.

use crate::lift_checker::{loop_free, phis};
use crate::proofs::prove_all;
use recant_lift::Lifted;
use recant_smt::cert::{self, Outcome};
use recant_smt::lift_cfg::inv;
use recant_smt::lift_struct::check;
use recant_smt::llvm_ir::{self, Func};
use recant_syntax::ast::{BinOp, Expr, ExprKind, Stmt, StmtKind};

/// A loop-free function with a 32-bit run-time `udiv` and `urem`.
const DIV32: &str = r#"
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
fn each_expr(e: &mut Expr, f: &mut dyn FnMut(&mut Expr)) {
    f(e);
    match &mut e.kind {
        ExprKind::Not(a) | ExprKind::Shift(_, a, _) => each_expr(a, f),
        ExprKind::Bin(_, a, b) => {
            each_expr(a, f);
            each_expr(b, f);
        }
        ExprKind::Lit(_) | ExprKind::Var(_) => {}
    }
}

fn target(s: &Stmt) -> String {
    match &s.kind {
        StmtKind::Update { x, .. } => x.text.clone(),
        _ => panic!("not an update"),
    }
}

/// `div32` with its compute half changed by `change` (the `udiv`'s 32
/// steps first, its copy at 32, its uncompute at 33..65), the body
/// rebuilt `C; out ^= r; inv(C)` and the module lowered again: refused.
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

/// Step `k` of the `udiv` and its twin in the uncompute (`x ^= e` is its
/// own inverse), changed alike.
fn both(c: &mut [Stmt], k: usize, f: &mut dyn FnMut(&mut Expr)) {
    for j in [k, 33 + (31 - k)] {
        if let StmtKind::Update { e, .. } = &mut c[j].kind {
            each_expr(e, f);
        }
    }
}

#[test]
fn near_misses_of_the_division_chain_are_refused() {
    refuse("a step missing", &|c| {
        c.remove(33 + (31 - 5));
        c.remove(5);
    });
    refuse("a step at the bit above its own", &|c| {
        both(c, 5, &mut |e| {
            if let ExprKind::Shift(recant_syntax::ast::ShiftOp::Right, _, k) = &mut e.kind {
                *k += 1;
            }
        });
    });
    refuse("a step on the scratch two above", &|c| {
        let (near, far) = (target(&c[4]), target(&c[3]));
        both(c, 5, &mut |e| {
            if let ExprKind::Var(v) = &mut e.kind
                && v.text == near
            {
                v.text.clone_from(&far);
            }
        });
    });
    refuse("S > b for S >= b", &|c| {
        both(c, 5, &mut |e| {
            if let ExprKind::Bin(BinOp::Lt, a, b) = &mut e.kind {
                std::mem::swap(a, b);
            }
        });
    });
    refuse("the udiv's end as urem's", &|c| {
        let last = target(&c[31]);
        if let StmtKind::Update { e, .. } = &mut c[32].kind {
            *e = recant_lift::ops::var(&last);
        }
    });
    refuse("two steps swapped", &|c| {
        c.swap(5, 6);
        c.swap(33 + (31 - 5), 33 + (31 - 6));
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

/// With Z3: the end lemma reads the chain's own result. A result with
/// its carries in the reverse order (the steps unchanged, so the
/// structural check alone would not see it if the lifter did the same)
/// is refuted by the end lemma (review of #158).
#[test]
#[ignore = "needs Z3: scripts/smt/setup.sh"]
fn an_end_with_the_carries_reversed_is_refuted() {
    use recant_smt::lift_rules::{self, Template};
    let (f, _) = div32();
    let i = f.blocks[0].insts.first().expect("the udiv");
    let mut m = lift_rules::matched(i).expect("matched");
    let Template::Divide(steps, result) = &m.template else {
        panic!("not a division");
    };
    // `c_0 | c_1 << 1 | ...`: on the or's left spine, each `c_k << k`
    // becomes `c_k << (31 - k)` (the carries themselves unchanged)
    fn reversed(e: &Expr, w: u32) -> Expr {
        let mut e = e.clone();
        if let ExprKind::Bin(BinOp::Or, a, b) = &mut e.kind {
            **a = reversed(a, w);
            if let ExprKind::Shift(recant_syntax::ast::ShiftOp::Left, _, k) = &mut b.kind {
                *k = w - 1 - *k;
            }
        }
        e
    }
    let bad = reversed(result, 32);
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
