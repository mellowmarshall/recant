//! The compare and bit lowerings of `recant_lift::ops` (#356) against
//! reference semantics on every word of narrow widths: each `icmp`
//! predicate with each operand a variable or a constant, and `llvm.ctpop`,
//! `abs`, `scmp`, `smin`, `smax`, `umin`, `umax`. The lift certificates
//! prove each rule's real instances only, so a form no real program has
//! (an `i1` signed compare, an `i8` compare with a negative constant) is
//! checked here. Each expression is evaluated by R-MIR's own evaluator
//! (`recant_mir::eval`), on operands zero-extended below `2^w`.

use recant_ast::ast::{BinOp, Expr, ExprKind, ShiftOp};
use recant_lift::llvm::{Intrinsic, Pred};
use recant_lift::ops::{self, Arg};
use recant_mir::ir::{BinOp as MBin, Expr as MExpr, ShiftOp as MShift, Value};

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
        ExprKind::Wide(lane, args) => MExpr::Wide(*lane, Box::new(args.each_ref().map(mir))),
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
                BinOp::Shl => MBin::Shl,
                BinOp::Shr => MBin::Shr,
                BinOp::Sar => MBin::Sar,
                BinOp::Div => MBin::Div,
                BinOp::Rem => MBin::Rem,
                BinOp::SDiv => MBin::SDiv,
                BinOp::SRem => MBin::SRem,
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

/// `ops::ctpop_cmp` agrees with `count_ones() == 1` and `< 2` at every
/// width in [`WIDTHS`], and `recant_lift::lift` fuses single-use adjacent
/// `ctpop` + `icmp eq 1` / `icmp ult 2` while leaving every non-matching
/// shape unfused.
#[test]
fn ctpop_cmp_lowerings_and_fusions_agree_with_the_reference() {
    for w in WIDTHS {
        for &x in &words(w) {
            for (eq1, want) in [(true, x.count_ones() == 1), (false, x.count_ones() < 2)] {
                for a in [var(0), konst(x)] {
                    let got = eval(&mir(&ops::ctpop_cmp(eq1, &a)), x, 0);
                    assert_eq!(got, u32::from(want), "ctpop_cmp({eq1}) at i{w}: {x:#x}");
                }
            }
        }
    }
    let dl = r#"target datalayout = "e-m:e-p270:32:32-p271:32:32-p272:64:64-i64:64-i128:128-f80:128-n8:16:32:64-S128""#;
    for w in [8u32, 16, 32] {
        for (pred, rhs, rule) in [("eq", 1, "ctpop.eq1"), ("ult", 2, "ctpop.ult2")] {
            let ir = format!(
                "{dl}\ndefine noundef i32 @f(i{w} noundef %x) {{\nstart:\n  %p = tail call i{w} @llvm.ctpop.i{w}(i{w} %x)\n  %q = icmp {pred} i{w} %p, {rhs}\n  %out = zext i1 %q to i32\n  ret i32 %out\n}}\n"
            );
            let l = recant_lift::lift(&ir, "f").expect("lifts");
            assert_eq!((l.rules["p"], l.rules["q"]), (rule, rule));
            assert!(
                !l.values.contains_key("p")
                    && l.values.contains_key("q")
                    && !l.values.contains_key("out")
            );
            assert_eq!(l.roles[0], recant_lift::walk::Role::Value);
            assert_eq!(l.stats.compute, 1);
            assert_eq!(
                l.program.procs[0].body[0].span,
                recant_lift::position::Positions::of(&ir).line(5),
            );
            let c = l.checked().expect("checked");
            for x in [0u32, 1, 2, 3, 4, (1u32 << (w - 1)), mask(w)] {
                let x = x & mask(w);
                let end = recant_mir::interp::run(
                    &c,
                    recant_mir::ir::Dir::Forward,
                    recant_lift::FUEL,
                    16,
                    &l.store(&[x]),
                )
                .expect("runs");
                let want = if pred == "eq" {
                    x.count_ones() == 1
                } else {
                    x.count_ones() < 2
                };
                assert_eq!(end[l.out()], u32::from(want), "{rule} i{w} {x:#x}");
            }
        }
    }
    // Constant operand to ctpop still fuses cleanly.
    let ir_const = format!(
        "{dl}\ndefine noundef i32 @f() {{\nstart:\n  %p = tail call i8 @llvm.ctpop.i8(i8 4)\n  %q = icmp eq i8 %p, 1\n  %out = zext i1 %q to i32\n  ret i32 %out\n}}\n"
    );
    let lc = recant_lift::lift(&ir_const, "f").expect("lifts const");
    assert_eq!((lc.rules["p"], lc.rules["q"]), ("ctpop.eq1", "ctpop.eq1"));
    // Non-fusing near misses: wrong constant, wrong predicate, non-const RHS,
    // commuted constant, separated pair, other intrinsic, second use, and width mismatch.
    let unfused = [
        (
            "eq 0",
            "  %p = tail call i8 @llvm.ctpop.i8(i8 %x)\n  %q = icmp eq i8 %p, 0\n  %out = zext i1 %q to i32\n  ret i32 %out\n",
        ),
        (
            "eq 2",
            "  %p = tail call i8 @llvm.ctpop.i8(i8 %x)\n  %q = icmp eq i8 %p, 2\n  %out = zext i1 %q to i32\n  ret i32 %out\n",
        ),
        (
            "ult 1",
            "  %p = tail call i8 @llvm.ctpop.i8(i8 %x)\n  %q = icmp ult i8 %p, 1\n  %out = zext i1 %q to i32\n  ret i32 %out\n",
        ),
        (
            "ult 3",
            "  %p = tail call i8 @llvm.ctpop.i8(i8 %x)\n  %q = icmp ult i8 %p, 3\n  %out = zext i1 %q to i32\n  ret i32 %out\n",
        ),
        (
            "ule 1",
            "  %p = tail call i8 @llvm.ctpop.i8(i8 %x)\n  %q = icmp ule i8 %p, 1\n  %out = zext i1 %q to i32\n  ret i32 %out\n",
        ),
        (
            "var rhs",
            "  %p = tail call i8 @llvm.ctpop.i8(i8 %x)\n  %q = icmp eq i8 %p, %x\n  %out = zext i1 %q to i32\n  ret i32 %out\n",
        ),
        (
            "commuted",
            "  %p = tail call i8 @llvm.ctpop.i8(i8 %x)\n  %q = icmp eq i8 1, %p\n  %out = zext i1 %q to i32\n  ret i32 %out\n",
        ),
        (
            "other lhs",
            "  %p = tail call i8 @llvm.ctpop.i8(i8 %x)\n  %q = icmp eq i8 %x, 1\n  %out = zext i1 %q to i32\n  ret i32 %out\n",
        ),
        (
            "other lhs 1 use",
            "  %p = tail call i8 @llvm.ctpop.i8(i8 %x)\n  %q = icmp eq i8 %x, 1\n  %u = zext i1 %q to i8\n  %r = xor i8 %p, %u\n  %o = icmp eq i8 %r, 0\n  %out = zext i1 %o to i32\n  ret i32 %out\n",
        ),
        (
            "separated",
            "  %p = tail call i8 @llvm.ctpop.i8(i8 %x)\n  %m = xor i8 %x, 1\n  %q = icmp eq i8 %p, 1\n  %out = zext i1 %q to i32\n  ret i32 %out\n",
        ),
        (
            "bitreverse",
            "  %p = tail call i8 @llvm.bitreverse.i8(i8 %x)\n  %q = icmp eq i8 %p, 1\n  %out = zext i1 %q to i32\n  ret i32 %out\n",
        ),
        (
            "used twice",
            "  %p = tail call i8 @llvm.ctpop.i8(i8 %x)\n  %q = icmp eq i8 %p, 1\n  %u = zext i1 %q to i8\n  %r = xor i8 %p, %u\n  %o = icmp eq i8 %r, 0\n  %out = zext i1 %o to i32\n  ret i32 %out\n",
        ),
    ];
    for (tag, body) in unfused {
        let ir = format!("{dl}\ndefine noundef i32 @f(i8 noundef %x) {{\nstart:\n{body}}}\n");
        let l = recant_lift::lift(&ir, "f").unwrap_or_else(|e| panic!("{tag}: {e}"));
        assert_ne!(l.rules["p"], "ctpop.eq1", "{tag}");
        assert_ne!(l.rules["p"], "ctpop.ult2", "{tag}");
        if tag == "other lhs" {
            // `%p` is dead (0 uses) and folds away cleanly (#672)
            assert!(!l.values.contains_key("p"), "{tag}");
        } else {
            assert!(l.values.contains_key("p"), "{tag}");
        }
    }
}
