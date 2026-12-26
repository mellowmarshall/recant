use crate::vars::Vars;
use crate::wide_forms::SIGN;
use crate::wide_lift::{joined, unbiased};
use recant_mir::eval::eval;
use recant_mir::ir::{BinOp, Expr, ShiftOp, WideOp};
use std::fmt::Write;

fn constant(e: &Expr) -> Option<u32> {
    eval(e, &|_| None)
}

fn bare(e: &Expr) -> bool {
    matches!(e, Expr::Val(_)) || constant(e).is_some_and(|w| w != 0)
}

fn write_signed(out: &mut String, e: &Expr, vars: &Vars) -> Result<(), String> {
    match e {
        Expr::Lit(w) if *w >= SIGN => {
            let _ = write!(out, "(-{}-1)", !*w);
        }
        Expr::Lit(w) => {
            let _ = write!(out, "{w}");
        }
        e => {
            out.push_str("(int32_t)");
            write_c(out, e, vars)?;
        }
    }
    Ok(())
}

fn write_ordered(out: &mut String, a: &Expr, b: &Expr, vars: &Vars) -> Result<bool, String> {
    if let (Some(x), Some(y)) = (unbiased(a), unbiased(b))
        && !matches!((&x, &y), (Expr::Lit(_), Expr::Lit(_)))
    {
        out.push_str("(uint32_t)(");
        write_signed(out, &x, vars)?;
        out.push_str(" < ");
        write_signed(out, &y, vars)?;
        out.push(')');
        return Ok(true);
    }
    Ok(false)
}

fn write_bin(out: &mut String, op: BinOp, a: &Expr, b: &Expr, vars: &Vars) -> Result<(), String> {
    let (pre, mid) = match op {
        BinOp::Add => ("(uint32_t)(", " + "),
        BinOp::Sub => ("(uint32_t)(", " - "),
        BinOp::Mul => ("(uint32_t)(", " * "),
        BinOp::Xor => ("(", " ^ "),
        BinOp::And => ("(", " & "),
        BinOp::Or => ("(", " | "),
        BinOp::Eq => ("(uint32_t)(", " == "),
        BinOp::Lt => ("(uint32_t)(", " < "),
        BinOp::Shl => ("rc_shl(", ", "),
        BinOp::Shr => ("rc_shr(", ", "),
        BinOp::Sar => ("rc_sar(", ", "),
        BinOp::Div => ("rc_div(", ", "),
        BinOp::Rem => ("rc_rem(", ", "),
        BinOp::SDiv => ("rc_sdiv(", ", "),
        BinOp::SRem => ("rc_srem(", ", "),
    };
    out.push_str(pre);
    write_c(out, a, vars)?;
    out.push_str(mid);
    write_c(out, b, vars)?;
    out.push(')');
    Ok(())
}

pub(crate) fn write_c(out: &mut String, e: &Expr, vars: &Vars) -> Result<(), String> {
    match e {
        Expr::Lit(w) => {
            let _ = write!(out, "{w}u");
        }
        Expr::Val(v) => {
            let _ = write!(out, "v[{}]", vars.get(*v)?);
        }
        _ if let Some(w) = constant(e) => {
            let _ = write!(out, "{w}u");
        }
        Expr::Not(a) => {
            out.push_str("(uint32_t)(");
            write_c(out, a, vars)?;
            out.push_str(" == 0u)");
        }
        Expr::Shift(op, a, k) => match (op, *k) {
            (_, k) if k >= 32 => {
                out.push('(');
                write_c(out, a, vars)?;
                out.push_str(" & 0u)");
            }
            (ShiftOp::Left, k) => {
                out.push_str("(uint32_t)(");
                write_c(out, a, vars)?;
                let _ = write!(out, " << {k})");
            }
            (ShiftOp::Right, k) => {
                out.push('(');
                write_c(out, a, vars)?;
                let _ = write!(out, " >> {k})");
            }
        },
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
            if lane.hi {
                let _ = write!(out, "(uint32_t)({f}({a}, {b}) >> 32)");
            } else {
                let _ = write!(out, "(uint32_t){f}({a}, {b})");
            }
        }
        Expr::Bin(op, a, b) => {
            if matches!(*op, BinOp::And | BinOp::Or | BinOp::Add | BinOp::Sub)
                && let Some(word) = crate::wide_lift::word(e, vars)?
            {
                out.push_str(&word);
                return Ok(());
            }
            if *op == BinOp::Lt {
                if write_ordered(out, a, b, vars)? {
                    return Ok(());
                }
                if !bare(b) {
                    out.push_str("(uint32_t)(");
                    write_c(out, a, vars)?;
                    out.push_str(" < rc_opaque(");
                    write_c(out, b, vars)?;
                    out.push_str("))");
                    return Ok(());
                }
            }
            write_bin(out, *op, a, b, vars)?;
        }
    }
    Ok(())
}

pub(crate) fn c(e: &Expr, vars: &Vars) -> Result<String, String> {
    let mut out = String::new();
    write_c(&mut out, e, vars)?;
    Ok(out)
}
