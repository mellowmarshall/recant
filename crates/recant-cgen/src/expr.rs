use crate::vars::Vars;
use recant_mir::ir::{BinOp, Expr, ShiftOp};

pub(crate) fn c(e: &Expr, vars: &Vars) -> Result<String, String> {
    Ok(match e {
        Expr::Lit(w) => format!("{w}u"),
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
        Expr::Bin(..) if let Some(word) = crate::wide_lift::word(e, vars)? => word,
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
