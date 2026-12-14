#![doc = "64-bit C for the lane forms of `wide_forms`: a lane pair as one `uint64_t` expression, and the equality, ordered comparison, high product and high sum words as one 64-bit operation. Each rule is an identity on every word its operands can hold, so the C gives the bits the lanes give."]

use crate::expr::c;
use crate::vars::Vars;
use crate::wide_forms::{self as forms, Pair, lit};
use recant_mir::ir::{BinOp, Expr, ShiftOp};

pub(crate) struct Lifted {
    pub(crate) c: String,
    pub(crate) gain: bool,
}

pub(crate) fn load([lo, hi]: [usize; 2]) -> String {
    if hi == lo + 1 {
        format!("rc_get64(v + {lo})")
    } else {
        format!("rc_w64(v[{lo}], v[{hi}])")
    }
}

pub(crate) fn joined(lo: &Expr, hi: &Expr, vars: &Vars) -> Result<String, String> {
    if let (Expr::Val(lo), Expr::Val(hi)) = (lo, hi) {
        return Ok(load([vars.get(*lo)?, vars.get(*hi)?]));
    }
    Ok(format!("rc_w64({}, {})", c(lo, vars)?, c(hi, vars)?))
}

pub(crate) fn pair(lo: &Expr, hi: &Expr, vars: &Vars) -> Result<Lifted, String> {
    if !lo.can_assert() && !hi.can_assert() {
        for rule in [carried, product, shifted, bitwise] {
            if let Some(c) = rule(lo, hi, vars)? {
                return Ok(Lifted { c, gain: true });
            }
        }
    }
    Ok(Lifted {
        c: joined(lo, hi, vars)?,
        gain: false,
    })
}

fn both(op: &str, a: [&Expr; 2], b: [&Expr; 2], vars: &Vars) -> Result<String, String> {
    let (a, b) = (pair(a[0], a[1], vars)?, pair(b[0], b[1], vars)?);
    Ok(format!("({} {op} {})", a.c, b.c))
}

fn carried(lo: &Expr, hi: &Expr, vars: &Vars) -> Result<Option<String>, String> {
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
        Expr::Bin(o, a1, b1) if o == op => both(sign, [a0, a1], [b0, b1], vars)?,
        _ => format!(
            "({} {sign} (uint64_t){})",
            pair(a0, upper, vars)?.c,
            c(b0, vars)?
        ),
    }))
}

fn product(lo: &Expr, hi: &Expr, vars: &Vars) -> Result<Option<String>, String> {
    let Expr::Bin(BinOp::Mul, a0, b0) = lo else {
        return Ok(None);
    };
    let Expr::Bin(BinOp::Add, _, cross) = hi else {
        return Ok(None);
    };
    let Expr::Bin(BinOp::Add, left, right) = &**cross else {
        return Ok(None);
    };
    let (Expr::Bin(BinOp::Mul, _, b1), Expr::Bin(BinOp::Mul, a1, _)) = (&**left, &**right) else {
        return Ok(None);
    };
    let a: Pair = [(**a0).clone(), (**a1).clone()];
    let b: Pair = [(**b0).clone(), (**b1).clone()];
    if forms::mul(a, b) != [lo.clone(), hi.clone()] {
        return Ok(None);
    }
    both("*", [a0, a1], [b0, b1], vars).map(Some)
}

fn amount_of(low_amount: &Expr) -> Option<&Expr> {
    match low_amount {
        Expr::Bin(BinOp::And, amount, k) if **k == lit(31) => Some(amount),
        _ => None,
    }
}

fn admissible_of(first_mask: &Expr) -> Option<Expr> {
    let Expr::Bin(BinOp::Sub, _, is_first) = first_mask else {
        return None;
    };
    let Expr::Bin(BinOp::And, _, admissible) = &**is_first else {
        return None;
    };
    match &**admissible {
        Expr::Bin(BinOp::Eq, amount_hi, _) => Some((**amount_hi).clone()),
        Expr::Lit(0) => Some(lit(1)),
        Expr::Lit(_) => Some(lit(0)),
        _ => None,
    }
}

fn and_parts(e: &Expr) -> Option<(&Expr, &Expr)> {
    match e {
        Expr::Bin(BinOp::And, x, m) => Some((x, m)),
        _ => None,
    }
}

fn or_parts(e: &Expr) -> Option<(&Expr, &Expr)> {
    match e {
        Expr::Bin(BinOp::Or, a, b) => Some((a, b)),
        _ => None,
    }
}

fn by(e: &Expr, op: BinOp) -> Option<(&Expr, Vec<Expr>)> {
    match (e, op) {
        (Expr::Bin(o, x, la), _) if *o == op => Some((x, vec![amount_of(la)?.clone()])),
        (Expr::Shift(ShiftOp::Left, x, s), BinOp::Shl)
        | (Expr::Shift(ShiftOp::Right, x, s), BinOp::Shr)
            if *s < 32 =>
        {
            Some((x, vec![lit(*s), lit(s + 32)]))
        }
        _ => None,
    }
}

fn operand(e: &Expr, op: BinOp) -> Option<&Expr> {
    match (e, op) {
        (Expr::Bin(o, x, _), _) if *o == op => Some(x),
        (Expr::Shift(ShiftOp::Left, x, _), BinOp::Shl)
        | (Expr::Shift(ShiftOp::Right, x, _), BinOp::Shr) => Some(x),
        _ => None,
    }
}

fn highs(first_mask: &Expr) -> Vec<Expr> {
    match (admissible_of(first_mask), first_mask) {
        (Some(high), _) => vec![high],
        (None, Expr::Lit(_)) => vec![lit(0), lit(1)],
        (None, _) => Vec::new(),
    }
}

fn left_operands<'a>(
    lo: &'a Expr,
    hi: &'a Expr,
) -> Option<(&'a Expr, &'a Expr, Vec<Expr>, &'a Expr)> {
    let (x, m) = and_parts(lo)?;
    let (x0, amounts) = by(x, BinOp::Shl)?;
    let (upper, _) = or_parts(hi)?;
    let (inner, _) = and_parts(upper)?;
    let (shifted_hi, _) = or_parts(inner)?;
    Some((x0, operand(shifted_hi, BinOp::Shl)?, amounts, m))
}

fn right_operands(lo: &Expr) -> Option<(&Expr, &Expr, Vec<Expr>, &Expr)> {
    let (lower, _) = or_parts(lo)?;
    let lower = or_parts(lower).map_or(lower, |(first, _)| first);
    let (inner, m) = and_parts(lower)?;
    let (shr_lo, carry) = or_parts(inner)?;
    let (x0, amounts) = by(shr_lo, BinOp::Shr)?;
    Some((x0, operand(carry, BinOp::Shl)?, amounts, m))
}

fn shift_candidates(lo: &Expr, hi: &Expr) -> Vec<(BinOp, Pair, Pair)> {
    let mut out = Vec::new();
    let found = [
        (&[BinOp::Shl][..], left_operands(lo, hi)),
        (&[BinOp::Shr, BinOp::Sar][..], right_operands(lo)),
    ];
    for (ops, operands) in found {
        let Some((x0, x1, amounts, m)) = operands else {
            continue;
        };
        for op in ops {
            for amount in &amounts {
                for high in highs(m) {
                    let x = [x0.clone(), x1.clone()];
                    out.push((*op, x, [amount.clone(), high]));
                }
            }
        }
    }
    out
}

fn shifted(lo: &Expr, hi: &Expr, vars: &Vars) -> Result<Option<String>, String> {
    let Some((op, x, amount)) = shift_candidates(lo, hi)
        .into_iter()
        .find(|(op, x, amount)| {
            forms::shift_wide(*op, x.clone(), amount.clone()) == [lo.clone(), hi.clone()]
        })
    else {
        return Ok(None);
    };
    let name = match op {
        BinOp::Shl => "rc_shl64",
        BinOp::Shr => "rc_shr64",
        _ => "rc_sar64",
    };
    Ok(Some(format!(
        "{name}({}, {}, {})",
        pair(&x[0], &x[1], vars)?.c,
        c(&amount[0], vars)?,
        c(&amount[1], vars)?
    )))
}

fn bitwise(lo: &Expr, hi: &Expr, vars: &Vars) -> Result<Option<String>, String> {
    match (lo, hi) {
        (Expr::Bin(op, a0, b0), Expr::Bin(op_hi, a1, b1))
            if op == op_hi && matches!(op, BinOp::And | BinOp::Or | BinOp::Xor) =>
        {
            let sign = match op {
                BinOp::And => "&",
                BinOp::Or => "|",
                _ => "^",
            };
            let (a, b) = (pair(a0, a1, vars)?, pair(b0, b1, vars)?);
            if !a.gain && !b.gain {
                return Ok(None);
            }
            Ok(Some(format!("({} {sign} {})", a.c, b.c)))
        }
        _ => Ok(None),
    }
}

pub(crate) fn unbiased(e: &Expr) -> Option<Expr> {
    match e {
        Expr::Lit(w) => Some(lit(w ^ forms::SIGN)),
        Expr::Bin(BinOp::Xor, a, k) if **k == lit(forms::SIGN) => Some((**a).clone()),
        _ => None,
    }
}

fn ordered(e: &Expr, vars: &Vars) -> Result<Option<String>, String> {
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
    let (x, y) = (pair(x0, &hi_x, vars)?, pair(y0, &hi_y, vars)?);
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

fn high_product(e: &Expr, vars: &Vars) -> Result<Option<String>, String> {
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
        c(&a0, vars)?,
        c(&b0, vars)?
    )))
}

fn high_sum(e: &Expr, vars: &Vars) -> Result<Option<String>, String> {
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
    Ok(carried(&lo, e, vars)?.map(|sum| format!("(uint32_t)({sum} >> 32)")))
}

fn equal(e: &Expr, vars: &Vars) -> Result<Option<String>, String> {
    let Expr::Bin(BinOp::And, same_hi, same_lo) = e else {
        return Ok(None);
    };
    let (Expr::Bin(BinOp::Eq, a1, b1), Expr::Bin(BinOp::Eq, a0, b0)) = (&**same_hi, &**same_lo)
    else {
        return Ok(None);
    };
    if e.can_assert() {
        return Ok(None);
    }
    let (a, b) = (pair(a0, a1, vars)?, pair(b0, b1, vars)?);
    if !a.gain && !b.gain {
        return Ok(None);
    }
    Ok(Some(format!("(uint32_t)({} == {})", a.c, b.c)))
}

pub(crate) fn word(e: &Expr, vars: &Vars) -> Result<Option<String>, String> {
    if let Some(s) = equal(e, vars)? {
        return Ok(Some(s));
    }
    if let Some(s) = ordered(e, vars)? {
        return Ok(Some(s));
    }
    if let Some(s) = high_product(e, vars)? {
        return Ok(Some(s));
    }
    high_sum(e, vars)
}
