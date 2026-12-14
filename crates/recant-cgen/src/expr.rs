use crate::vars::Vars;
use crate::wide_forms::SIGN;
use crate::wide_lift::{joined, unbiased};
use recant_mir::eval::eval;
use recant_mir::ir::{BinOp, Expr, ShiftOp, WideOp};

fn constant(e: &Expr) -> Option<u32> {
    eval(e, &|_| None)
}

fn bare(e: &Expr) -> bool {
    matches!(e, Expr::Val(_)) || constant(e).is_some_and(|w| w != 0)
}

fn signed(e: &Expr, vars: &Vars) -> Result<String, String> {
    match e {
        Expr::Lit(w) if *w >= SIGN => Ok(format!("(-{}-1)", !*w)),
        Expr::Lit(w) => Ok(format!("{w}")),
        e => Ok(format!("(int32_t){}", c(e, vars)?)),
    }
}

fn ordered(a: &Expr, b: &Expr, vars: &Vars) -> Result<Option<String>, String> {
    if let (Some(x), Some(y)) = (unbiased(a), unbiased(b))
        && !matches!((&x, &y), (Expr::Lit(_), Expr::Lit(_)))
    {
        let (x, y) = (signed(&x, vars)?, signed(&y, vars)?);
        return Ok(Some(format!("(uint32_t)({x} < {y})")));
    }
    Ok(None)
}

pub(crate) fn c(e: &Expr, vars: &Vars) -> Result<String, String> {
    Ok(match e {
        Expr::Lit(w) => format!("{w}u"),
        _ if let Some(w) = constant(e) => format!("{w}u"),
        Expr::Val(v) => format!("v[{}]", vars.get(*v)?),
        Expr::Not(a) => format!("(uint32_t)({} == 0u)", c(a, vars)?),
        Expr::Shift(op, a, k) => {
            let a = c(a, vars)?;
            match (op, *k) {
                (_, k) if k >= 32 => format!("({a} & 0u)"),
                (ShiftOp::Left, k) => format!("(uint32_t)({a} << {k})"),
                (ShiftOp::Right, k) => format!("({a} >> {k})"),
            }
        }
        Expr::Wide(lane, args) => {
            let [a0, a1, b0, b1] = &**args;
            let (a, b) = (joined(a0, a1, vars)?, joined(b0, b1, vars)?);
            let f = match lane.op {
                WideOp::Div => "rc_udiv64",
                WideOp::Rem => "rc_urem64",
                WideOp::SDiv => "rc_sdiv64",
                WideOp::SRem => "rc_srem64",
                WideOp::MulHi => "rc_umulhi64",
                WideOp::SMulHi => "rc_smulhi64",
            };
            let x = format!("{f}({a}, {b})");
            match lane.hi {
                true => format!("(uint32_t)({x} >> 32)"),
                false => format!("(uint32_t){x}"),
            }
        }
        Expr::Bin(..) if let Some(word) = crate::wide_lift::word(e, vars)? => word,
        Expr::Bin(BinOp::Lt, a, b) if let Some(lt) = ordered(a, b, vars)? => lt,
        Expr::Bin(BinOp::Lt, a, b) if !bare(b) => {
            format!("(uint32_t)({} < rc_opaque({}))", c(a, vars)?, c(b, vars)?)
        }
        Expr::Bin(op, a, b) => {
            let (a, b) = (c(a, vars)?, c(b, vars)?);
            match op {
                BinOp::Add => format!("(uint32_t)({a} + {b})"),
                BinOp::Sub => format!("(uint32_t)({a} - {b})"),
                BinOp::Mul => format!("(uint32_t)({a} * {b})"),
                BinOp::Xor => format!("({a} ^ {b})"),
                BinOp::And => format!("({a} & {b})"),
                BinOp::Or => format!("({a} | {b})"),
                BinOp::Eq => format!("(uint32_t)({a} == {b})"),
                BinOp::Lt => format!("(uint32_t)({a} < {b})"),
                BinOp::Shl => format!("rc_shl({a}, {b})"),
                BinOp::Shr => format!("rc_shr({a}, {b})"),
                BinOp::Sar => format!("rc_sar({a}, {b})"),
                BinOp::Div => format!("rc_div({a}, {b})"),
                BinOp::Rem => format!("rc_rem({a}, {b})"),
                BinOp::SDiv => format!("rc_sdiv({a}, {b})"),
                BinOp::SRem => format!("rc_srem({a}, {b})"),
            }
        }
    })
}
