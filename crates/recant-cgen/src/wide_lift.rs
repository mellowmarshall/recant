#![doc = "64-bit C for the lane forms of `wide_forms`: a lane pair as one `uint64_t` expression, and the equality, ordered comparison, high product and high sum words as one 64-bit operation. Each rule is an identity on every word its operands can hold, so the C gives the bits the lanes give."]

use crate::expr::c_with;
use crate::fixed::{rounded_wide, rounded_word};
use crate::scratch::Locals;
use crate::vars::Vars;
use crate::wide_forms::{self as forms, Pair, SIGN, lit};
use crate::wide_shift::shifted;
use recant_mir::ir::{BinOp, Expr, ShiftOp, WideOp};

const ZERO_LIT: Expr = Expr::Lit(0);

pub(crate) struct Lifted {
    pub(crate) c: String,
    pub(crate) gain: bool,
}

pub(crate) fn wide_fn(op: WideOp) -> &'static str {
    match op {
        WideOp::Div => "rc_udiv64",
        WideOp::Rem => "rc_urem64",
        WideOp::SDiv => "rc_sdiv64",
        WideOp::SRem => "rc_srem64",
        WideOp::MulHi => "rc_umulhi64",
        WideOp::SMulHi => "rc_smulhi64",
    }
}

pub(crate) fn joined_with(
    lo: &Expr,
    hi: &Expr,
    vars: &Vars,
    locals: &Locals,
) -> Result<String, String> {
    if let (Expr::Val(lo), Expr::Val(hi)) = (lo, hi) {
        return Ok(locals.load64([vars.get(*lo)?, vars.get(*hi)?]));
    }
    Ok(format!(
        "rc_w64({}, {})",
        c_with(lo, vars, locals)?,
        c_with(hi, vars, locals)?
    ))
}

fn cheap64(lo: &Expr, hi: &Expr, vars: &Vars) -> Result<bool, String> {
    Ok(match (lo, hi) {
        (Expr::Lit(_), Expr::Lit(_)) => true,
        (Expr::Val(a), Expr::Val(b)) => vars.get(*a)? + 1 == vars.get(*b)?,
        _ => false,
    })
}

pub(crate) fn unbiased(e: &Expr) -> Option<Expr> {
    match e {
        Expr::Lit(w) => Some(lit(w ^ SIGN)),
        Expr::Bin(BinOp::Xor, a, k) if **k == lit(SIGN) => Some((**a).clone()),
        _ => None,
    }
}

pub(crate) fn unbiased_sar(e: &Expr) -> Option<(Expr, u32)> {
    let Expr::Bin(BinOp::Sub, shifted, bias) = e else {
        return None;
    };
    let Expr::Shift(ShiftOp::Right, inner, j) = &**shifted else {
        return None;
    };
    let Expr::Lit(k) = **bias else {
        return None;
    };
    if *j > 31 || k != (SIGN >> *j) {
        return None;
    }
    Some((unbiased(inner)?, *j))
}

pub(crate) fn wide_pair_expr(
    lo: &Expr,
    hi: &Expr,
    vars: &Vars,
    locals: &Locals,
) -> Result<Option<String>, String> {
    let (Expr::Wide(l, a), Expr::Wide(h, b)) = (lo, hi) else {
        return Ok(None);
    };
    if l.hi || !h.hi || l.op != h.op || a != b {
        return Ok(None);
    }
    if a.iter().any(Expr::can_assert) {
        return Ok(None);
    }
    let [a0, a1, b0, b1] = &**a;
    let (x, y) = (
        pair_with(a0, a1, vars, locals)?.c,
        pair_with(b0, b1, vars, locals)?.c,
    );
    Ok(Some(format!("{}({x}, {y})", wide_fn(l.op))))
}

fn sign_ext(lo: &Expr, hi: &Expr, vars: &Vars, locals: &Locals) -> Result<Option<String>, String> {
    let Some((x, 31)) = unbiased_sar(hi) else {
        return Ok(None);
    };
    if x != *lo {
        return Ok(None);
    }
    Ok(Some(format!(
        "(uint64_t)(int64_t)(int32_t){}",
        c_with(lo, vars, locals)?
    )))
}

pub(crate) fn pair_with(
    lo: &Expr,
    hi: &Expr,
    vars: &Vars,
    locals: &Locals,
) -> Result<Lifted, String> {
    if !lo.can_assert() && !hi.can_assert() {
        for rule in [
            rounded_wide,
            carried,
            product,
            shifted,
            wide_pair_expr,
            sign_ext,
            bitwise,
        ] {
            if let Some(c) = rule(lo, hi, vars, locals)? {
                return Ok(Lifted { c, gain: true });
            }
        }
    }
    Ok(Lifted {
        c: joined_with(lo, hi, vars, locals)?,
        gain: false,
    })
}

fn both(
    op: &str,
    a: [&Expr; 2],
    b: [&Expr; 2],
    vars: &Vars,
    locals: &Locals,
) -> Result<String, String> {
    let (a, b) = (
        pair_with(a[0], a[1], vars, locals)?,
        pair_with(b[0], b[1], vars, locals)?,
    );
    Ok(format!("({} {op} {})", a.c, b.c))
}

fn carried(lo: &Expr, hi: &Expr, vars: &Vars, locals: &Locals) -> Result<Option<String>, String> {
    let Expr::Bin(op @ (BinOp::Add | BinOp::Sub), a0, b0) = lo else {
        return Ok(None);
    };
    let Expr::Bin(op_hi, upper, carry) = hi else {
        return Ok(None);
    };
    let first = if *op == BinOp::Add { lo } else { a0 };
    if op_hi != op || **carry != forms::bin(BinOp::Lt, first.clone(), (**b0).clone()) {
        return Ok(None);
    }
    let sign = if *op == BinOp::Add { "+" } else { "-" };
    Ok(Some(match &**upper {
        Expr::Bin(o, a1, b1) if o == op => both(sign, [a0, a1], [b0, b1], vars, locals)?,
        _ => format!(
            "({} {sign} (uint64_t){})",
            pair_with(a0, upper, vars, locals)?.c,
            c_with(b0, vars, locals)?
        ),
    }))
}

pub(crate) fn product_factors(lo: &Expr, hi: &Expr) -> Option<(Pair, Pair)> {
    if lo.can_assert() || hi.can_assert() {
        return None;
    }
    let Expr::Bin(BinOp::Mul, a0, b0) = lo else {
        return None;
    };
    let Expr::Bin(BinOp::Add, _, cross) = hi else {
        return None;
    };
    let Expr::Bin(BinOp::Add, left, right) = &**cross else {
        return None;
    };
    let (Expr::Bin(BinOp::Mul, _, b1), Expr::Bin(BinOp::Mul, a1, _)) = (&**left, &**right) else {
        return None;
    };
    let a: Pair = [(**a0).clone(), (**a1).clone()];
    let b: Pair = [(**b0).clone(), (**b1).clone()];
    (forms::mul(a.clone(), b.clone()) == [lo.clone(), hi.clone()]).then_some((a, b))
}

fn product(lo: &Expr, hi: &Expr, vars: &Vars, locals: &Locals) -> Result<Option<String>, String> {
    let Some((a, b)) = product_factors(lo, hi) else {
        return Ok(None);
    };
    both("*", [&a[0], &a[1]], [&b[0], &b[1]], vars, locals).map(Some)
}

fn bitwise(lo: &Expr, hi: &Expr, vars: &Vars, locals: &Locals) -> Result<Option<String>, String> {
    match (lo, hi) {
        (Expr::Bin(op, a0, b0), Expr::Bin(op_hi, a1, b1))
            if op == op_hi && matches!(op, BinOp::And | BinOp::Or | BinOp::Xor) =>
        {
            let sign = match op {
                BinOp::And => "&",
                BinOp::Or => "|",
                _ => "^",
            };
            let (a, b) = (
                pair_with(a0, a1, vars, locals)?,
                pair_with(b0, b1, vars, locals)?,
            );
            let cheap = cheap64(a0, a1, vars)? && cheap64(b0, b1, vars)?;
            if !a.gain && !b.gain && !cheap {
                return Ok(None);
            }
            Ok(Some(format!("({} {sign} {})", a.c, b.c)))
        }
        _ => Ok(None),
    }
}

fn ordered(e: &Expr, vars: &Vars, locals: &Locals) -> Result<Option<String>, String> {
    let Expr::Bin(BinOp::Or, upper, rest) = e else {
        return Ok(None);
    };
    let (Expr::Bin(BinOp::Lt, x1, y1), Expr::Bin(BinOp::And, same, lower)) = (&**upper, &**rest)
    else {
        return Ok(None);
    };
    let (Expr::Bin(BinOp::Eq, p, q), Expr::Bin(BinOp::Lt, x0, y0)) = (&**same, &**lower) else {
        return Ok(None);
    };
    if e.can_assert() {
        return Ok(None);
    }
    let same_pair = |a: &Expr, b: &Expr| (**p == *a && **q == *b) || (**p == *b && **q == *a);
    let (hi_x, hi_y, cast) = if same_pair(x1, y1) {
        ((**x1).clone(), (**y1).clone(), "")
    } else if let (Some(a), Some(b)) = (unbiased(x1), unbiased(y1))
        && same_pair(&a, &b)
    {
        (a, b, "(int64_t)")
    } else {
        return Ok(None);
    };
    let (x, y) = (
        pair_with(x0, &hi_x, vars, locals)?,
        pair_with(y0, &hi_y, vars, locals)?,
    );
    Ok(Some(format!("(uint32_t)({cast}{} < {cast}{})", x.c, y.c)))
}

fn split(e: &Expr) -> Option<Expr> {
    match e {
        Expr::Shift(ShiftOp::Right, a, 16) => Some((**a).clone()),
        _ => None,
    }
}

fn low_half(e: &Expr) -> Option<Expr> {
    match e {
        Expr::Bin(BinOp::And, a, k) if **k == lit(0xffff) => Some((**a).clone()),
        _ => None,
    }
}

fn factor(top: &Expr, bottom: &Expr) -> Option<Expr> {
    match (top, bottom) {
        (Expr::Lit(t), Expr::Lit(b)) => Some(lit(t << 16 | b)),
        _ => split(top).or_else(|| low_half(bottom)),
    }
}

fn high_product(e: &Expr, vars: &Vars, locals: &Locals) -> Result<Option<String>, String> {
    let Expr::Bin(BinOp::Add, _, rest) = e else {
        return Ok(None);
    };
    let Expr::Bin(BinOp::Add, middle_hi, carry1) = &**rest else {
        return Ok(None);
    };
    let (Some(middle), Some(sum)) = (split(middle_hi), split(carry1)) else {
        return Ok(None);
    };
    let (Expr::Bin(BinOp::Add, cross, _), Expr::Bin(BinOp::Add, cross2, _)) = (&middle, &sum)
    else {
        return Ok(None);
    };
    let (Expr::Bin(BinOp::Mul, a_top, b_bottom), Expr::Bin(BinOp::Mul, a_bottom, b_top)) =
        (&**cross, &**cross2)
    else {
        return Ok(None);
    };
    let (Some(a0), Some(b0)) = (factor(a_top, a_bottom), factor(b_top, b_bottom)) else {
        return Ok(None);
    };
    if e.can_assert() || forms::mulhi(a0.clone(), b0.clone()) != *e {
        return Ok(None);
    }
    Ok(Some(format!(
        "(uint32_t)(((uint64_t){} * {}) >> 32)",
        c_with(&a0, vars, locals)?,
        c_with(&b0, vars, locals)?
    )))
}

fn high_sum(e: &Expr, vars: &Vars, locals: &Locals) -> Result<Option<String>, String> {
    let Expr::Bin(op @ (BinOp::Add | BinOp::Sub), _, carry) = e else {
        return Ok(None);
    };
    let Expr::Bin(BinOp::Lt, first, b0) = &**carry else {
        return Ok(None);
    };
    let lo = match (op, &**first) {
        (BinOp::Add, Expr::Bin(BinOp::Add, _, b)) if b == b0 => (**first).clone(),
        (BinOp::Sub, _) => forms::bin(BinOp::Sub, (**first).clone(), (**b0).clone()),
        _ => return Ok(None),
    };
    if e.can_assert() {
        return Ok(None);
    }
    Ok(carried(&lo, e, vars, locals)?.map(|sum| format!("(uint32_t)({sum} >> 32)")))
}

fn eq_parts(e: &Expr) -> Option<(&Expr, &Expr)> {
    match e {
        Expr::Bin(BinOp::Eq, a, b) => Some((a, b)),
        Expr::Not(a) => Some((a, &ZERO_LIT)),
        _ => None,
    }
}

fn equal(e: &Expr, vars: &Vars, locals: &Locals) -> Result<Option<String>, String> {
    let Expr::Bin(BinOp::And, same_hi, same_lo) = e else {
        return Ok(None);
    };
    let (Some((a1, b1)), Some((a0, b0))) = (eq_parts(same_hi), eq_parts(same_lo)) else {
        return Ok(None);
    };
    if e.can_assert() {
        return Ok(None);
    }
    let (a, b) = (
        pair_with(a0, a1, vars, locals)?,
        pair_with(b0, b1, vars, locals)?,
    );
    let cheap = cheap64(a0, a1, vars)? && cheap64(b0, b1, vars)?;
    if !a.gain && !b.gain && !cheap {
        return Ok(None);
    }
    Ok(Some(format!("(uint32_t)({} == {})", a.c, b.c)))
}

pub(crate) fn word_with(e: &Expr, vars: &Vars, locals: &Locals) -> Result<Option<String>, String> {
    if let Some(s) = equal(e, vars, locals)? {
        return Ok(Some(s));
    }
    if let Some(s) = ordered(e, vars, locals)? {
        return Ok(Some(s));
    }
    if let Some(s) = high_product(e, vars, locals)? {
        return Ok(Some(s));
    }
    if let Some(s) = rounded_word(e, vars, locals)? {
        return Ok(Some(s));
    }
    high_sum(e, vars, locals)
}
