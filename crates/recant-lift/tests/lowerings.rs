//! The compare and bit lowerings of `recant_lift::ops` (#356) against
//! reference semantics on every word of narrow widths: each `icmp`
//! predicate with each operand a variable or a constant, and `llvm.ctpop`,
//! `abs`, `scmp`, `smin`, `smax`, `umin`, `umax`. The lift certificates
//! prove each rule's real instances only, so a form no real program has
//! (an `i1` signed compare, an `i8` compare with a negative constant) is
//! checked here. Each expression is evaluated by R-MIR's own evaluator
//! (`recant_mir::eval`), on operands zero-extended below `2^w`.

use recant_lift::llvm::{Intrinsic, Pred};
use recant_lift::ops::{self, Arg};
use recant_mir::ir::{BinOp as MBin, Expr as MExpr, ShiftOp as MShift, Value};
use recant_syntax::ast::{BinOp, Expr, ExprKind, ShiftOp};

const PREDS: [Pred; 10] = [
    Pred::Eq,
    Pred::Ne,
    Pred::Ugt,
    Pred::Uge,
    Pred::Ult,
    Pred::Ule,
    Pred::Sgt,
    Pred::Sge,
    Pred::Slt,
    Pred::Sle,
];

/// Every width checked; the operands of those up to 8 are every word.
const WIDTHS: [u32; 12] = [1, 2, 3, 5, 7, 8, 9, 12, 16, 31, 32, 4];

/// `e` in R-MIR, `x0` and `x1` the values 0 and 1.
fn mir(e: &Expr) -> MExpr {
    let b = |e: &Expr| Box::new(mir(e));
    match &e.kind {
        ExprKind::Lit(v) => MExpr::Lit(*v),
        ExprKind::Var(n) => MExpr::Val(Value(if n.text == "x0" { 0 } else { 1 })),
        ExprKind::Not(a) => MExpr::Not(b(a)),
        ExprKind::Shift(op, a, k) => {
            let op = match op {
                ShiftOp::Left => MShift::Left,
                ShiftOp::Right => MShift::Right,
            };
            MExpr::Shift(op, b(a), *k)
        }
        ExprKind::Bin(op, x, y) => {
            let op = match op {
                BinOp::Add => MBin::Add,
                BinOp::Sub => MBin::Sub,
                BinOp::Mul => MBin::Mul,
                BinOp::Xor => MBin::Xor,
                BinOp::And => MBin::And,
                BinOp::Or => MBin::Or,
                BinOp::Eq => MBin::Eq,
                BinOp::Lt => MBin::Lt,
            };
            MExpr::Bin(op, b(x), b(y))
        }
    }
}

fn eval(e: &MExpr, x: u32, y: u32) -> u32 {
    recant_mir::eval::eval(e, &|v| Some(if v == Value(0) { x } else { y })).expect("reads x0, x1")
}

fn mask(w: u32) -> u32 {
    ops::mask(w)
}

/// The signed value of the `w`-bit word `v`.
fn signed(v: u32, w: u32) -> i64 {
    let v = i64::from(v);
    if v >> (w - 1) & 1 == 1 {
        v - (1 << w)
    } else {
        v
    }
}

/// The reference `icmp p a, b` at width `w`.
fn icmp(p: Pred, w: u32, a: u32, b: u32) -> u32 {
    let (sa, sb) = (signed(a, w), signed(b, w));
    u32::from(match p {
        Pred::Eq => a == b,
        Pred::Ne => a != b,
        Pred::Ugt => a > b,
        Pred::Uge => a >= b,
        Pred::Ult => a < b,
        Pred::Ule => a <= b,
        Pred::Sgt => sa > sb,
        Pred::Sge => sa >= sb,
        Pred::Slt => sa < sb,
        Pred::Sle => sa <= sb,
    })
}

/// The reference `llvm.<f>` at width `w`, as a `w`-bit word.
fn intrinsic(f: Intrinsic, w: u32, a: u32, b: u32) -> u32 {
    let (sa, sb) = (signed(a, w), signed(b, w));
    let word = |v: i64| (v as u32) & mask(w);
    match f {
        Intrinsic::Ctpop => a.count_ones(),
        Intrinsic::Abs => word(sa.abs()),
        Intrinsic::Scmp => word((sa > sb) as i64 - (sa < sb) as i64),
        Intrinsic::Smin => word(sa.min(sb)),
        Intrinsic::Smax => word(sa.max(sb)),
        Intrinsic::Umin => a.min(b),
        Intrinsic::Umax => a.max(b),
        _ => unreachable!("not checked here"),
    }
}

/// The operands of width `w`: every word up to 8 bits, else the edges
/// and a xorshift sample.
fn words(w: u32) -> Vec<u32> {
    if w <= 8 {
        return (0..=mask(w)).collect();
    }
    let h = 1u32 << (w - 1);
    let mut v = vec![0, 1, 2, h - 2, h - 1, h, h + 1, mask(w) - 1, mask(w)];
    let mut s = 0x9e37_79b9u32 ^ w;
    for _ in 0..48 {
        s ^= s << 13;
        s ^= s >> 17;
        s ^= s << 5;
        v.push(s & mask(w));
    }
    v
}

fn var(i: usize) -> Arg {
    Arg {
        e: ops::var(&format!("x{i}")),
        k: None,
    }
}

fn konst(v: u32) -> Arg {
    Arg {
        e: ops::lit(v),
        k: Some(v),
    }
}

/// `build(a, b)` against `want(x, y)` on every pair of `ws`, with each
/// operand a variable or a constant (both constants only on the first
/// `both` words), the result below `2^w`.
fn check(
    what: &str,
    w: u32,
    ws: &[u32],
    both: usize,
    build: &dyn Fn(&Arg, &Arg) -> Expr,
    want: &dyn Fn(u32, u32) -> u32,
) -> usize {
    let mut n = 0;
    let mut same = |e: &Expr, x: u32, y: u32| {
        let got = eval(&mir(e), x, y);
        assert_eq!(got, want(x, y), "{what} at i{w}: ({x:#x}, {y:#x}) as {e:?}");
        n += 1;
    };
    let vv = build(&var(0), &var(1));
    for &x in ws {
        for &y in ws {
            same(&vv, x, y);
        }
    }
    for &k in ws {
        let (kv, vk) = (build(&konst(k), &var(1)), build(&var(0), &konst(k)));
        for &v in ws {
            same(&kv, k, v);
            same(&vk, v, k);
        }
    }
    for &x in &ws[..both.min(ws.len())] {
        for &y in &ws[..both.min(ws.len())] {
            same(&build(&konst(x), &konst(y)), x, y);
        }
    }
    n
}

/// Every predicate at every width in [`WIDTHS`] gives LLVM's answer.
#[test]
fn every_icmp_lowering_agrees_with_the_reference_at_narrow_widths() {
    let mut n = 0;
    for w in WIDTHS {
        let ws = words(w);
        for p in PREDS {
            let build = |a: &Arg, b: &Arg| ops::icmp(p, w, a, b);
            let want = |x: u32, y: u32| icmp(p, w, x, y);
            n += check(&format!("icmp {p:?}"), w, &ws, 16, &build, &want);
        }
    }
    assert!(n > 2_000_000, "{n} cases");
}

/// `llvm.ctpop`, `abs`, `scmp` and the min/max intrinsics at every width
/// in [`WIDTHS`] give LLVM's word.
#[test]
fn bit_and_minmax_lowerings_agree_with_the_reference_at_narrow_widths() {
    let unary = [Intrinsic::Ctpop, Intrinsic::Abs];
    let binary = [
        Intrinsic::Scmp,
        Intrinsic::Smin,
        Intrinsic::Smax,
        Intrinsic::Umin,
        Intrinsic::Umax,
    ];
    for w in WIDTHS {
        let ws = words(w);
        for f in unary {
            for &x in &ws {
                for a in [var(0), konst(x)] {
                    let e = ops::intrinsic(f, w, &[a]);
                    let got = eval(&mir(&e), x, 0);
                    assert_eq!(got, intrinsic(f, w, x, 0), "{f:?} at i{w}: {x:#x}");
                }
            }
        }
        for f in binary {
            let build = |a: &Arg, b: &Arg| ops::intrinsic(f, w, &[a.clone(), b.clone()]);
            let want = |x: u32, y: u32| intrinsic(f, w, x, y);
            check(&format!("{f:?}"), w, &ws, 16, &build, &want);
        }
    }
}
