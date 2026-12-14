//! The meaning of each instruction of the subset as a read-only R-MIR
//! expression (core `Exp`: `+ - * ^ & | == <`, logical not, constant
//! shifts) on 32-bit words. A value of width `w` is held zero-extended, so
//! every expression here gives a word below `2^w`: the operators that can
//! carry past bit `w - 1` are masked.
//!
//! - `add`, `sub`, `mul`, `shl`: the word operator, masked to `w`.
//! - `ashr` by `k`: the logical shift, or the sign word `0 - (a >> (w-1))`
//!   shifted left by `w - k`, masked.
//! - a shift or funnel shift by a variable amount `n`: the sum (an `|` of
//!   disjoint words) over every amount `k < w` of `(n == k) * shift_k`
//!   (`n & (w - 1)` for a funnel shift). An amount of `w` or more is
//!   poison in LLVM; the sum gives 0. Outside loops lifted in place the
//!   walk steps a shift by a value instead (`crate::rules::shift_steps`,
//!   #367); in such a loop it is this expression, as before.
//! - `icmp`: `==`, `<` and `!`, with the operands swapped for `>` and `≤`;
//!   a signed `<` is the unsigned one xor both sign bits, and `≤`, `≥`
//!   are xored with 1.
//! - `select c, a, b`: `b ^ ((!!c) * (a ^ b))`, with `c` 0 or 1 (simplified
//!   when `a` and `b` are constants differing by 0, all bits, or one bit).
//! - `zext`, `freeze`: the operand. `trunc`: masked. `sext` from `v`:
//!   `((a ^ s) - s)` masked to `w`, `s = 2^(v-1)`.
//! - `llvm.fshl(a, b, k)`: `(a << k) | (b >> (w - k))`, masked; `fshr`
//!   the mirror; `umin`/`umax`/`smin`/`smax`: a select on a compare;
//!   `llvm.abs`: `(a - s) ^ m` with `s` the sign bit and `m` the sign
//!   word; `llvm.bitreverse`, `llvm.bswap.i32`: `crate::ops_bytes`; `llvm.scmp`:
//!   `(a >s b) ^ (0 - (a <s b))`, masked; `llvm.ctpop`: the top quarter
//!   by shifts, `t - (t >> 1) - …`, plus each lower bit by two shifts.
//! - `udiv`, `urem`: no single expression; `crate::divide` steps them.

use crate::llvm::{Bin, Inst, Intrinsic, Pred};
use recant_ast::ast::{BinOp, Expr, ExprKind, Name, ShiftOp};
use recant_ast::span::Span;

/// The mask of width `w`: `2^w - 1`.
pub fn mask(w: u32) -> u32 {
    if w >= 32 { u32::MAX } else { (1 << w) - 1 }
}

/// A literal.
pub fn lit(v: u32) -> Expr {
    mk(ExprKind::Lit(v))
}

/// A read of variable `name`.
pub fn var(name: &str) -> Expr {
    mk(ExprKind::Var(Name {
        text: name.to_string(),
        span: Span::default(),
    }))
}

/// `a op b`.
pub fn bin(op: BinOp, a: Expr, b: Expr) -> Expr {
    mk(ExprKind::Bin(op, Box::new(a), Box::new(b)))
}

/// `!a`.
pub fn not(a: Expr) -> Expr {
    mk(ExprKind::Not(Box::new(a)))
}

pub(crate) fn shift(op: ShiftOp, a: Expr, k: u32) -> Expr {
    mk(ExprKind::Shift(op, Box::new(a), k))
}

fn mk(kind: ExprKind) -> Expr {
    Expr {
        kind,
        span: Span::default(),
    }
}

/// `e` masked to width `w` (no mask at 32).
pub(crate) fn fit(e: Expr, w: u32) -> Expr {
    if w >= 32 {
        e
    } else {
        bin(BinOp::And, e, lit(mask(w)))
    }
}

/// An operand: its expression, and its value when it is a constant.
#[derive(Clone, Debug)]
pub struct Arg {
    /// The expression that reads it.
    pub e: Expr,
    /// Its value, for a constant.
    pub k: Option<u32>,
}

/// `f(k)` for the amount `amt`: at once for a constant, otherwise the sum
/// over every `k < w` of `(amt & (w - 1) == k) * f(k)` when `wrap`, or of
/// `(amt == k) * f(k)` when not.
fn by_amount(w: u32, amt: &Arg, wrap: bool, f: impl Fn(u32) -> Expr) -> Expr {
    if let Some(k) = amt.k {
        return f(if wrap { k % w } else { k });
    }
    let n = match wrap {
        true => bin(BinOp::And, amt.e.clone(), lit(w - 1)),
        false => amt.e.clone(),
    };
    (0..w)
        .map(|k| bin(BinOp::Mul, bin(BinOp::Eq, n.clone(), lit(k)), f(k)))
        .reduce(|x, y| bin(BinOp::Or, x, y))
        .unwrap_or_else(|| lit(0))
}

/// The sign word of `a` at width `w`: `0 - (a >> (w - 1))`, masked (0 or
/// `2^w - 1`).
pub(crate) fn sign_word(a: &Expr, w: u32) -> Expr {
    let s = match w {
        1 => a.clone(),
        w => shift(ShiftOp::Right, a.clone(), w - 1),
    };
    fit(bin(BinOp::Sub, lit(0), s), w)
}

fn ashr(a: &Expr, w: u32, k: u32) -> Expr {
    match k {
        0 => a.clone(),
        k if k >= w => lit(0),
        k => {
            let sign = bin(BinOp::Sub, lit(0), shift(ShiftOp::Right, a.clone(), w - 1));
            let fill = shift(ShiftOp::Left, sign, w - k);
            fit(bin(BinOp::Or, shift(ShiftOp::Right, a.clone(), k), fill), w)
        }
    }
}

/// `a op b` at width `w` for the word operators (`+ - * ^ & |`): `+ - *`
/// masked to `w`. Constant-constant pairs and zero/identity constants on
/// `Arg::k` simplify directly so `recant-lift` and `recant-smt::lift_rules`
/// build identical templates.
pub fn word(op: BinOp, w: u32, a: &Arg, b: &Arg) -> Expr {
    let m = mask(w);
    if let (Some(x), Some(y)) = (a.k, b.k) {
        let (x, y) = (x & m, y & m);
        let v = match op {
            BinOp::Add => x.wrapping_add(y) & m,
            BinOp::Sub => x.wrapping_sub(y) & m,
            BinOp::Mul => x.wrapping_mul(y) & m,
            BinOp::Xor => (x ^ y) & m,
            BinOp::And => (x & y) & m,
            BinOp::Or => (x | y) & m,
            BinOp::Eq => u32::from(x == y),
            BinOp::Lt => u32::from(x < y),
            _ => op.word(x, y).expect("lift word operators are total") & m,
        };
        return lit(v);
    }
    match (op, a.k.map(|k| k & m), b.k.map(|k| k & m)) {
        (BinOp::Mul | BinOp::And, Some(0), _) | (BinOp::Mul | BinOp::And, _, Some(0)) => {
            return lit(0);
        }
        (BinOp::Mul, Some(1), _) | (BinOp::Add | BinOp::Xor | BinOp::Or, Some(0), _) => {
            return b.e.clone();
        }
        (BinOp::Mul, _, Some(1))
        | (BinOp::Add | BinOp::Sub | BinOp::Xor | BinOp::Or, _, Some(0)) => return a.e.clone(),
        (BinOp::And, Some(k), _) if k == m => return b.e.clone(),
        (BinOp::And, _, Some(k)) if k == m => return a.e.clone(),
        (BinOp::Or, Some(k), _) | (BinOp::Or, _, Some(k)) if k == m => return lit(m),
        _ => {}
    }
    let e = bin(op, a.e.clone(), b.e.clone());
    match op {
        BinOp::Add | BinOp::Sub | BinOp::Mul => fit(e, w),
        _ => e,
    }
}

/// The shift `op` (`shl`, `lshr` or `ashr`) of `a` by `n` at width `w` as
/// one expression: by a constant, the shift (0 from `w` up); by a value,
/// the sum of [`by_amount`]. Outside loops lifted in place the walk steps a
/// shift by a value instead (`crate::rules::shift_steps`).
pub fn shifted(op: Bin, w: u32, a: &Arg, n: &Arg) -> Expr {
    if let (Some(x), Some(k)) = (a.k, n.k) {
        let m = mask(w);
        let x = x & m;
        if k >= w {
            return lit(0);
        }
        if k == 0 {
            return lit(x);
        }
        let v = match op {
            Bin::Shl => x.wrapping_shl(k) & m,
            Bin::Ashr => {
                let sign = 0u32.wrapping_sub(x >> (w - 1));
                ((x >> k) | sign.wrapping_shl(w - k)) & m
            }
            _ => x.wrapping_shr(k),
        };
        return lit(v);
    }
    by_amount(w, n, false, |k| match op {
        Bin::Ashr => ashr(&a.e, w, k),
        _ if k >= w => lit(0),
        _ if k == 0 => a.e.clone(),
        Bin::Shl => fit(shift(ShiftOp::Left, a.e.clone(), k), w),
        _ => shift(ShiftOp::Right, a.e.clone(), k),
    })
}

/// `icmp p a, b` on operands of width `w`: 1 or 0. `==`, `<` and `!`,
/// with the operands swapped for `>` and `≤`. A signed `<` is the
/// unsigned one xor both sign bits ([`less`]), and `≤`, `≥` are xored
/// with 1: the backend selects each part of an xor into its target at
/// once, where flipped operands and `!` take temporaries.
pub fn icmp(p: Pred, w: u32, a: &Arg, b: &Arg) -> Expr {
    let signed = matches!(p, Pred::Sgt | Pred::Sge | Pred::Slt | Pred::Sle);
    let lt = |x: &Arg, y: &Arg| less(signed, w, x, y);
    let eq = || bin(BinOp::Eq, a.e.clone(), b.e.clone());
    match p {
        Pred::Eq => eq(),
        Pred::Ne => not(eq()),
        Pred::Ult | Pred::Slt => lt(a, b),
        Pred::Ugt | Pred::Sgt => lt(b, a),
        Pred::Ule | Pred::Sle => xors(vec![lt(b, a), lit(1)]),
        Pred::Uge | Pred::Sge => xors(vec![lt(a, b), lit(1)]),
    }
}

/// `x < y` on operands of width `w`, unsigned or `signed`: the signed
/// order is the unsigned one where the sign bits agree and its opposite
/// where they differ, so `(x < y) ^ (x >> (w-1)) ^ (y >> (w-1))`. A
/// constant's sign bit is a literal, and the unsigned `<` of a constant
/// `y` of 0 or a constant `x` of `2^w - 1` (never less) is 0 ([`xors`]
/// folds the literals).
fn less(signed: bool, w: u32, x: &Arg, y: &Arg) -> Expr {
    let sign = |v: &Arg| match (v.k, w) {
        (Some(k), _) => lit(k >> (w - 1)),
        (None, 1) => v.e.clone(),
        (None, _) => shift(ShiftOp::Right, v.e.clone(), w - 1),
    };
    let lt = match (x.k, y.k) {
        (Some(a), Some(b)) => lit(u32::from(a < b)),
        (_, Some(0)) => lit(0),
        (Some(a), _) if a == mask(w) => lit(0),
        _ => bin(BinOp::Lt, x.e.clone(), y.e.clone()),
    };
    let terms = match signed {
        true => vec![lt, sign(x), sign(y)],
        false => vec![lt],
    };
    xors(terms)
}

/// The xor of `terms`, its literals folded into one, last, and left out
/// when 0.
fn xors(terms: Vec<Expr>) -> Expr {
    let (lits, rest): (Vec<Expr>, Vec<Expr>) = terms
        .into_iter()
        .partition(|t| matches!(t.kind, ExprKind::Lit(_)));
    let k = lits.iter().filter_map(eval).fold(0, |k, v| k ^ v);
    rest.into_iter()
        .chain((k != 0).then(|| lit(k)))
        .reduce(|x, y| bin(BinOp::Xor, x, y))
        .unwrap_or_else(|| lit(0))
}

/// `select c, a, b`: `b ^ ((!!c) * (a ^ b))`, with `c` 0 or 1. Wrapping `c`
/// in `!!` keeps `i1` variables and multi-use compares syntactically boolean
/// in R-MIR without inspecting folded `Expr`s, so `recant-backend` lowers
/// them via `CSWAP` while Z3 still decides the product of a 0-or-1 word at
/// once via `ite` (a mask `(0 - c) & d` Z3 does not take apart as fast, and
/// the 32-step CRC-32C lift goes undecided).
pub fn select(c: Expr, a: Expr, b: Expr) -> Expr {
    let diff = bin(BinOp::Xor, a, b.clone());
    bin(BinOp::Xor, b, bin(BinOp::Mul, not(not(c)), diff))
}

/// `select c, a, b` on [`Arg`]s, simplifying direct constant conditions,
/// constant-constant arm pairs (equal, bitwise-complement, or single-bit
/// difference), or a zero false arm without inspecting folded `Expr`s. Wraps
/// non-constant `c` in `!!` so `i1` variables and multi-use compares are
/// syntactically boolean in R-MIR; keeps `a == 0` with non-constant `b` in
/// `b ^ ((!!c) * (0 ^ b))` so `recant-backend`'s `match_select` lowers it
/// with a single `CSWAP` evaluation of `b`.
pub fn select_args(c: &Arg, a: &Arg, b: &Arg) -> Expr {
    let nn = || not(not(c.e.clone()));
    match (c.k, a.k, b.k) {
        (Some(1), _, _) => a.e.clone(),
        (Some(0), _, _) => b.e.clone(),
        (_, Some(ka), Some(kb)) if ka == kb => lit(ka),
        (_, Some(ka), Some(kb)) if ka ^ kb == u32::MAX => match kb {
            0 => bin(BinOp::Sub, lit(0), nn()),
            u32::MAX => bin(BinOp::Sub, lit(0), not(c.e.clone())),
            _ => bin(BinOp::Xor, lit(kb), bin(BinOp::Sub, lit(0), nn())),
        },
        (_, Some(ka), Some(kb)) if (ka ^ kb).is_power_of_two() => {
            let sh = (ka ^ kb).trailing_zeros();
            let bit = if sh == 0 {
                nn()
            } else {
                shift(ShiftOp::Left, nn(), sh)
            };
            if kb == 0 {
                bit
            } else {
                bin(BinOp::Xor, lit(kb), bit)
            }
        }
        (_, _, Some(0)) => bin(BinOp::Mul, nn(), a.e.clone()),
        _ => select(c.e.clone(), a.e.clone(), b.e.clone()),
    }
}

/// `sext` from width `from` to width `to`.
pub fn sext(a: Expr, from: u32, to: u32) -> Expr {
    if from >= to {
        return a;
    }
    let s = 1 << (from - 1);
    fit(bin(BinOp::Sub, bin(BinOp::Xor, a, lit(s)), lit(s)), to)
}

/// `sext` on an [`Arg`], folding direct constants.
pub fn sext_arg(a: &Arg, from: u32, to: u32) -> Expr {
    if let Some(k) = a.k {
        let k = k & mask(from);
        if from >= to {
            return lit(k);
        }
        let s = 1u32 << (from - 1);
        return lit((k ^ s).wrapping_sub(s) & mask(to));
    }
    sext(a.e.clone(), from, to)
}

/// `trunc` to width `to`.
pub fn trunc(a: Expr, to: u32) -> Expr {
    fit(a, to)
}

/// `trunc` on an [`Arg`], folding direct constants.
pub fn trunc_arg(a: &Arg, to: u32) -> Expr {
    if let Some(k) = a.k {
        return lit(k & mask(to));
    }
    trunc(a.e.clone(), to)
}

/// An intrinsic call at width `w`.
pub fn intrinsic(f: Intrinsic, w: u32, args: &[Arg]) -> Expr {
    match (f, args) {
        (Intrinsic::Abs, [a]) => abs(&a.e, w),
        (Intrinsic::Bitreverse, [a]) => crate::ops_bytes::bitreverse(&a.e, w),
        (Intrinsic::Bswap, [a]) => crate::ops_bytes::bswap(&a.e),
        (Intrinsic::Ctpop, [a]) => ctpop(&a.e, w),
        (Intrinsic::Ctlz, [a]) => ctlz(a),
        (Intrinsic::SaddOverflow, [a, b]) => crate::ops_bytes::sadd_overflow(&a.e, &b.e),
        (Intrinsic::SsubOverflow, [a, b]) => crate::ops_bytes::ssub_overflow(&a.e, &b.e),
        (_, [a, b, rest @ ..]) => binary_intrinsic(f, w, a, b, rest),
        _ => lit(0),
    }
}

/// `llvm.ctlz.i32(a, false)` as one expression: `a.leading_zeros()` for a
/// constant, or the 32-term threshold sum `Σ_{k=0}^{31} [a < 2^k]` for a
/// value (`0` satisfies all 32 terms, giving `32`). Outside loops lifted in
/// place the walk emits the 5-stage binary search (`crate::rules::ctlz_steps`).
pub fn ctlz(a: &Arg) -> Expr {
    if let Some(k) = a.k {
        return lit(k.leading_zeros());
    }
    (0..32u32)
        .map(|k| bin(BinOp::Lt, a.e.clone(), lit(1u32 << k)))
        .reduce(|x, y| bin(BinOp::Add, x, y))
        .unwrap_or_else(|| lit(0))
}

/// `llvm.abs` at width `w`: `(a - s) ^ m`, `s = a >> (w - 1)` the sign
/// bit and `m` the sign word `0 - s` masked (HD §2-4's `(a + m) ^ m`,
/// `a + m` being `a - s`, below `2^w`). Each part of the xor goes into its
/// target at once. At INT_MIN it gives INT_MIN, the wrapped negation,
/// which `is_int_min_poison` true also allows.
fn abs(a: &Expr, w: u32) -> Expr {
    let s = shift(ShiftOp::Right, a.clone(), w - 1);
    let m = fit(bin(BinOp::Sub, lit(0), s.clone()), w);
    bin(BinOp::Xor, bin(BinOp::Sub, a.clone(), s), m)
}

/// `llvm.ctpop` at width `w`: the count of the top `h = w / 4` bits by
/// HD §5-1's `pop(x) = x - Σ ⌊x / 2^i⌋` (each bit `i` adds `2^i` to `x`
/// and `2^i - 1` to the shifts), `t - (t >> 1) - … - (t >> (h - 1))` for
/// `t = a >> (w - h)`, each term the plain shift `a >> (w - h + i)`; plus
/// each lower bit `i` as `(a << (31 - i)) >> 31`. A shift costs the
/// backend less than a masked bit. Z3's work on the count by shifts grows
/// fast with `h`: the lemma does not decide at `h = w`, and the lift of
/// is_pow2 takes 13M rlimit at `h = 8`, 53M at 12 and 57M at 16 (#356).
/// The sum is at most `w`, below `2^w`, so it needs no mask.
fn ctpop(a: &Expr, w: u32) -> Expr {
    let low = w - w / 4;
    let top = (low..w)
        .map(|i| shift(ShiftOp::Right, a.clone(), i))
        .reduce(|x, y| bin(BinOp::Sub, x, y));
    let bits = (0..low).map(|i| shift(ShiftOp::Right, shift(ShiftOp::Left, a.clone(), 31 - i), 31));
    top.into_iter()
        .chain(bits)
        .reduce(|x, y| bin(BinOp::Add, x, y))
        .unwrap_or_else(|| lit(0))
}

/// The funnel shift `f` (`fshl` or `fshr`) of `a` and `b` by `n` at width
/// `w` as one expression: by a constant, the shift; by a value, the sum of
/// [`by_amount`]. Outside loops lifted in place the walk steps a funnel
/// shift by a value instead (`crate::rules::funnel_steps`, #608).
pub fn funnel(f: Intrinsic, w: u32, a: &Arg, b: &Arg, n: &Arg) -> Expr {
    by_amount(w, n, true, |k| match (f, k) {
        (Intrinsic::Fshl, 0) => a.e.clone(),
        (Intrinsic::Fshr, 0) => b.e.clone(),
        (Intrinsic::Fshl, k) => fit(
            bin(
                BinOp::Or,
                shift(ShiftOp::Left, a.e.clone(), k),
                shift(ShiftOp::Right, b.e.clone(), w - k),
            ),
            w,
        ),
        (_, k) => fit(
            bin(
                BinOp::Or,
                shift(ShiftOp::Left, a.e.clone(), w - k),
                shift(ShiftOp::Right, b.e.clone(), k),
            ),
            w,
        ),
    })
}

/// `ctpop(x) == 1` (`eq1` true: `(0 < x) & ((x & (x - 1)) == 0)`) or
/// `ctpop(x) <u 2` (`eq1` false: `(x & (x - 1)) == 0`) on a word `x` below
/// `2^w` (#608). At `x = 0`, `0 & (0 - 1)` is 0 in 32-bit arithmetic; for
/// `1 <= x < 2^w`, `x - 1` has no borrow and `x & (x - 1)` clears the
/// lowest set bit, so no width mask is needed.
pub fn ctpop_cmp(eq1: bool, x: &Arg) -> Expr {
    let low = bin(
        BinOp::And,
        x.e.clone(),
        bin(BinOp::Sub, x.e.clone(), lit(1)),
    );
    let le1 = bin(BinOp::Eq, low, lit(0));
    match eq1 {
        true => bin(BinOp::And, bin(BinOp::Lt, lit(0), x.e.clone()), le1),
        false => le1,
    }
}

/// The funnel shifts, the min/max intrinsics and `llvm.scmp`.
fn binary_intrinsic(f: Intrinsic, w: u32, a: &Arg, b: &Arg, rest: &[Arg]) -> Expr {
    let pick = |p: Pred| {
        let c = icmp(p, w, a, b);
        select_args(&Arg { e: c, k: None }, a, b)
    };
    match (f, rest) {
        (Intrinsic::Fshl | Intrinsic::Fshr, [n]) => funnel(f, w, a, b, n),
        (Intrinsic::Umin, _) => pick(Pred::Ult),
        (Intrinsic::Umax, _) => pick(Pred::Ugt),
        (Intrinsic::Smin, _) => pick(Pred::Slt),
        (Intrinsic::Smax, _) => pick(Pred::Sgt),
        (Intrinsic::UsubSat, _) => select_args(
            &Arg {
                e: icmp(Pred::Ult, w, a, b),
                k: None,
            },
            &Arg {
                e: lit(0),
                k: Some(0),
            },
            &Arg {
                e: word(BinOp::Sub, w, a, b),
                k: None,
            },
        ),
        // 1 ^ 0, 0 ^ 0 or 0 ^ all ones (the two are never both set)
        (Intrinsic::Scmp, _) => bin(
            BinOp::Xor,
            icmp(Pred::Sgt, w, a, b),
            fit(bin(BinOp::Sub, lit(0), icmp(Pred::Slt, w, a, b)), w),
        ),
        _ => lit(0),
    }
}

/// The expression of `inst` on its operands `args` (in order), by its rule
/// (`crate::rules`), or `None` for a division (`crate::divide`), a load,
/// a store or a call (`crate::scall`), which are no single expression.
pub fn of(inst: &Inst, args: &[Arg]) -> Option<Expr> {
    match crate::rules::of(inst)?.form {
        crate::rules::Form::Expr(f) => Some(f(inst.width, inst.arg_width, args)),
        crate::rules::Form::Shift(op) => Some(shifted(op, inst.width, args.first()?, args.get(1)?)),
        crate::rules::Form::Funnel(f) => Some(funnel(
            f,
            inst.width,
            args.first()?,
            args.get(1)?,
            args.get(2)?,
        )),
        crate::rules::Form::Ctlz => Some(ctlz(args.first()?)),
        crate::rules::Form::Divide(_)
        | crate::rules::Form::Load
        | crate::rules::Form::Store
        | crate::rules::Form::Call => None,
    }
}

/// The value of `e` with variables resolved by `var` (the R-MIR word operators:
/// wrapping `+ - *`, `==` and unsigned `<` as 0 or 1, logical `!`).
pub fn eval_with(e: &Expr, var: &impl Fn(&str) -> Option<u32>) -> Option<u32> {
    Some(match &e.kind {
        ExprKind::Lit(v) => *v,
        ExprKind::Var(n) => var(&n.text)?,
        ExprKind::Not(a) => u32::from(eval_with(a, var)? == 0),
        ExprKind::Shift(op, a, k) => {
            let a = eval_with(a, var)?;
            match op {
                ShiftOp::Left => a.checked_shl(*k).unwrap_or(0),
                ShiftOp::Right => a.checked_shr(*k).unwrap_or(0),
            }
        }
        ExprKind::Bin(op, a, b) => {
            let (a, b) = (eval_with(a, var)?, eval_with(b, var)?);
            match op {
                BinOp::Add => a.wrapping_add(b),
                BinOp::Sub => a.wrapping_sub(b),
                BinOp::Mul => a.wrapping_mul(b),
                BinOp::Xor => a ^ b,
                BinOp::And => a & b,
                BinOp::Or => a | b,
                BinOp::Eq => u32::from(a == b),
                BinOp::Lt => u32::from(a < b),
                _ => op.word(a, b)?,
            }
        }
        ExprKind::Wide(lane, args) => {
            let [a0, a1, b0, b1] = &**args;
            let w = [a0, a1, b0, b1].map(|a| eval_with(a, var));
            lane.word([w[0]?, w[1]?, w[2]?, w[3]?])?
        }
    })
}

/// The value of `e` when it reads no variable (the R-MIR word operators:
/// wrapping `+ - *`, `==` and unsigned `<` as 0 or 1, logical `!`).
pub fn eval(e: &Expr) -> Option<u32> {
    eval_with(e, &|_| None)
}

/// The number of nodes of `e`.
pub fn size(e: &Expr) -> usize {
    match &e.kind {
        ExprKind::Lit(_) | ExprKind::Var(_) => 1,
        ExprKind::Bin(_, a, b) => 1 + size(a) + size(b),
        ExprKind::Not(a) | ExprKind::Shift(_, a, _) => 1 + size(a),
        ExprKind::Wide(_, args) => 1 + args.iter().map(size).sum::<usize>(),
    }
}

/// Does `e` read variable `x`?
pub fn reads(e: &Expr, x: &str) -> bool {
    match &e.kind {
        ExprKind::Lit(_) => false,
        ExprKind::Var(n) => n.text == x,
        ExprKind::Bin(_, a, b) => reads(a, x) || reads(b, x),
        ExprKind::Not(a) | ExprKind::Shift(_, a, _) => reads(a, x),
        ExprKind::Wide(_, args) => args.iter().any(|a| reads(a, x)),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn karg(v: u32) -> Arg {
        Arg {
            e: lit(v),
            k: Some(v),
        }
    }

    fn varg(name: &str) -> Arg {
        Arg {
            e: var(name),
            k: None,
        }
    }

    #[test]
    fn word_and_shift_constant_and_identity_simplifications() {
        let x = varg("x");
        // Constant-constant folding respects width masking.
        assert_eq!(eval(&word(BinOp::Add, 8, &karg(200), &karg(100))), Some(44));
        assert_eq!(eval(&word(BinOp::Sub, 8, &karg(10), &karg(20))), Some(246));
        assert_eq!(eval(&word(BinOp::Mul, 8, &karg(20), &karg(20))), Some(144));
        assert_eq!(
            eval(&word(BinOp::Xor, 16, &karg(0x1234), &karg(0xffff))),
            Some(0xedcb)
        );
        // Zero and identity rules on Arg::k.
        assert_eq!(word(BinOp::Mul, 32, &x, &karg(0)), lit(0));
        assert_eq!(word(BinOp::Mul, 32, &karg(0), &x), lit(0));
        assert_eq!(word(BinOp::And, 32, &x, &karg(0)), lit(0));
        assert_eq!(word(BinOp::Mul, 32, &x, &karg(1)), var("x"));
        assert_eq!(word(BinOp::Mul, 32, &karg(1), &x), var("x"));
        assert_eq!(word(BinOp::Add, 32, &x, &karg(0)), var("x"));
        assert_eq!(word(BinOp::Sub, 32, &x, &karg(0)), var("x"));
        assert_eq!(word(BinOp::Xor, 32, &karg(0), &x), var("x"));
        assert_eq!(word(BinOp::Or, 32, &x, &karg(0)), var("x"));
        assert_eq!(word(BinOp::And, 8, &x, &karg(0xff)), var("x"));
        assert_eq!(word(BinOp::Or, 8, &x, &karg(0xff)), lit(0xff));
        // Folded ExprKind::Lit with k: None must NOT trigger k-based folding
        // (keeps lifter and recant-smt templates aligned).
        let folded_zero = Arg { e: lit(0), k: None };
        assert!(matches!(
            word(BinOp::And, 32, &x, &folded_zero).kind,
            ExprKind::Bin(BinOp::And, ..)
        ));
        // Shifts by constants.
        assert_eq!(
            eval(&shifted(Bin::Shl, 8, &karg(0x12), &karg(4))),
            Some(0x20)
        );
        assert_eq!(eval(&shifted(Bin::Lshr, 8, &karg(0x80), &karg(7))), Some(1));
        assert_eq!(
            eval(&shifted(Bin::Ashr, 8, &karg(0x80), &karg(4))),
            Some(0xf8)
        );
        assert_eq!(eval(&shifted(Bin::Shl, 8, &karg(0x12), &karg(8))), Some(0));
        assert_eq!(shifted(Bin::Shl, 32, &x, &karg(0)), var("x"));
        assert_eq!(shifted(Bin::Lshr, 32, &x, &karg(0)), var("x"));
        assert_eq!(shifted(Bin::Ashr, 32, &x, &karg(0)), var("x"));
    }

    #[test]
    fn select_sext_trunc_const_simplifications_preserve_cswap_shape() {
        let (c, a, b) = (varg("c"), varg("a"), varg("b"));
        assert_eq!(select_args(&karg(1), &a, &b), var("a"));
        assert_eq!(select_args(&karg(0), &a, &b), var("b"));
        assert_eq!(select_args(&c, &karg(0), &karg(0)), lit(0));
        assert_eq!(
            select_args(&c, &a, &karg(0)),
            bin(BinOp::Mul, not(not(var("c"))), var("a"))
        );
        // `select c, 0, b` keeps `b ^ ((!!c) * (0 ^ b))` for single-eval CSWAP.
        assert_eq!(
            select_args(&c, &karg(0), &b),
            select(var("c"), lit(0), var("b"))
        );
        assert_eq!(
            select(var("c"), var("a"), var("b")),
            bin(
                BinOp::Xor,
                var("b"),
                bin(
                    BinOp::Mul,
                    not(not(var("c"))),
                    bin(BinOp::Xor, var("a"), var("b"))
                )
            )
        );
        // Folded `c` with `k: None` must still emit `!!c` without inspecting `c.e`.
        let folded_one = Arg { e: lit(1), k: None };
        assert_eq!(
            select_args(&folded_one, &a, &karg(0)),
            bin(BinOp::Mul, not(not(lit(1))), var("a"))
        );
        assert_eq!(sext_arg(&karg(0x80), 8, 32), lit(0xffff_ff80));
        assert_eq!(sext_arg(&karg(0x7f), 8, 32), lit(0x7f));
        assert_eq!(trunc_arg(&karg(0x1234), 8), lit(0x34));
    }
}
