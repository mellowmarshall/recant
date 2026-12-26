#![doc = "Rounded fixed-point lane forms from Edition 2027. All shifts and rounding additions operate on unsigned products, retaining the low result bits even for negative inputs and overflow."]

use crate::scratch::Locals;
use crate::vars::Vars;
use crate::wide_forms::{self as forms, lit};
use crate::wide_lift::pair_with;
use recant_mir::ir::{BinOp, Expr, Lane, ShiftOp, WideOp};

/// Bits 16..47 of a pair plus bit 15 equal the low word after adding
/// half a unit and shifting. Lift only when the pair is a single wide
/// expression, in particular the product of two sign-extended words.
pub(crate) fn rounded_word(
    e: &Expr,
    vars: &Vars,
    locals: &Locals,
) -> Result<Option<String>, String> {
    let Expr::Bin(BinOp::Add, middle, round) = e else {
        return Ok(None);
    };
    let (Expr::Bin(BinOp::Or, low, high), Expr::Bin(BinOp::And, bit, mask)) = (&**middle, &**round)
    else {
        return Ok(None);
    };
    let (
        Expr::Shift(ShiftOp::Right, lo, 16),
        Expr::Shift(ShiftOp::Left, hi, 16),
        Expr::Shift(ShiftOp::Right, source, 15),
    ) = (&**low, &**high, &**bit)
    else {
        return Ok(None);
    };
    if **mask != lit(1) || lo != source || e.can_assert() {
        return Ok(None);
    }
    let pair = pair_with(lo, hi, vars, locals)?;
    Ok(pair
        .gain
        .then(|| format!("(uint32_t)(({} + 32768u) >> 16)", pair.c)))
}

/// Recover bits 32..95 of the signed product, rounded by bit 31.
/// The low half shifted by 31 fits in 33 bits. Keep its carry into
/// bit 32 when adding the (shifted) high half.
pub(crate) fn rounded_wide(
    lo: &Expr,
    hi: &Expr,
    vars: &Vars,
    locals: &Locals,
) -> Result<Option<String>, String> {
    let (Expr::Bin(BinOp::Add, middle, round), Expr::Bin(BinOp::Add, top, carry)) = (lo, hi) else {
        return Ok(None);
    };
    let Expr::Bin(BinOp::Add, upper, zero) = &**top else {
        return Ok(None);
    };
    let Expr::Wide(
        Lane {
            op: WideOp::SMulHi,
            hi: false,
        },
        args,
    ) = &**upper
    else {
        return Ok(None);
    };
    if **zero != lit(0) || **carry != forms::bin(BinOp::Lt, lo.clone(), (**round).clone()) {
        return Ok(None);
    }
    let [a0, a1, b0, b1] = &**args;
    let [w0, w1] = forms::mul([a0.clone(), a1.clone()], [b0.clone(), b1.clone()]);
    if **middle != w1 || **round != forms::bin(BinOp::Shr, w0, lit(31)) {
        return Ok(None);
    }
    let a = pair_with(a0, a1, vars, locals)?.c;
    let b = pair_with(b0, b1, vars, locals)?.c;
    Ok(Some(format!(
        "(((({a} * {b} >> 31) + 1u) >> 1) + (rc_smulhi64({a}, {b}) << 32))"
    )))
}
