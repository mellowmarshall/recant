#![doc = "64-bit shift lifting for lane-pair expressions matching `wide_forms::shift_wide`."]

use crate::expr::c_with;
use crate::scratch::Locals;
use crate::vars::Vars;
use crate::wide_forms::{self as forms, Pair, lit};
use crate::wide_lift::pair_with;
use recant_mir::ir::{BinOp, Expr, ShiftOp};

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

pub(crate) fn shifted(
    lo: &Expr,
    hi: &Expr,
    vars: &Vars,
    locals: &Locals,
) -> Result<Option<String>, String> {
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
        pair_with(&x[0], &x[1], vars, locals)?.c,
        c_with(&amount[0], vars, locals)?,
        c_with(&amount[1], vars, locals)?
    )))
}
