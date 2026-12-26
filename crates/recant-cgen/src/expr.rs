use crate::scratch::Locals;
use crate::vars::Vars;
use crate::wide_forms::SIGN;
use crate::wide_lift::{pair_with, unbiased, unbiased_sar, wide_fn, word_with};
use recant_mir::eval::eval;
use recant_mir::ir::{BinOp, Expr, ShiftOp};
use std::fmt::Write;

fn constant(e: &Expr) -> Option<u32> {
    eval(e, &|_| None)
}

fn bare(e: &Expr) -> bool {
    matches!(e, Expr::Val(_)) || constant(e).is_some_and(|w| w != 0)
}

fn const_zero(e: &Expr) -> bool {
    if e.can_assert() {
        return false;
    }
    if constant(e) == Some(0) {
        return true;
    }
    match e {
        Expr::Bin(BinOp::And, a, b) => const_zero(a) || const_zero(b),
        Expr::Bin(BinOp::Or | BinOp::Xor, a, b) => const_zero(a) && const_zero(b),
        Expr::Shift(_, a, k) => *k >= 32 || const_zero(a),
        _ => false,
    }
}

fn is_bool(e: &Expr) -> bool {
    match e {
        Expr::Lit(0 | 1) | Expr::Not(_) | Expr::Bin(BinOp::Eq | BinOp::Lt, _, _) => true,
        Expr::Bin(BinOp::And | BinOp::Or | BinOp::Xor, a, b) => is_bool(a) && is_bool(b),
        _ => false,
    }
}

fn as_not(e: &Expr) -> Option<&Expr> {
    match e {
        Expr::Not(x) => Some(x),
        Expr::Bin(BinOp::Eq, x, k) | Expr::Bin(BinOp::Eq, k, x) if **k == Expr::Lit(0) => Some(x),
        _ => None,
    }
}

fn write_signed(out: &mut String, e: &Expr, vars: &Vars, locals: &Locals) -> Result<(), String> {
    match e {
        Expr::Lit(w) if *w >= SIGN => {
            let _ = write!(out, "(-{}-1)", !*w);
        }
        Expr::Lit(w) => {
            let _ = write!(out, "{w}");
        }
        e => {
            out.push_str("(int32_t)");
            write_c_with(out, e, vars, locals)?;
        }
    }
    Ok(())
}

fn write_ordered(
    out: &mut String,
    a: &Expr,
    b: &Expr,
    vars: &Vars,
    locals: &Locals,
) -> Result<bool, String> {
    if let (Some(x), Some(y)) = (unbiased(a), unbiased(b))
        && !matches!((&x, &y), (Expr::Lit(_), Expr::Lit(_)))
    {
        out.push_str("(uint32_t)(");
        write_signed(out, &x, vars, locals)?;
        out.push_str(" < ");
        write_signed(out, &y, vars, locals)?;
        out.push(')');
        return Ok(true);
    }
    Ok(false)
}

fn write_bin(
    out: &mut String,
    op: BinOp,
    a: &Expr,
    b: &Expr,
    vars: &Vars,
    locals: &Locals,
) -> Result<(), String> {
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
    write_c_with(out, a, vars, locals)?;
    out.push_str(mid);
    write_c_with(out, b, vars, locals)?;
    out.push(')');
    Ok(())
}

fn write_simplified_bin(
    out: &mut String,
    op: BinOp,
    a: &Expr,
    b: &Expr,
    vars: &Vars,
    locals: &Locals,
) -> Result<bool, String> {
    match op {
        BinOp::And => {
            if (const_zero(b) && !a.can_assert()) || (const_zero(a) && !b.can_assert()) {
                out.push_str("0u");
                return Ok(true);
            }
            if constant(b) == Some(u32::MAX) {
                write_c_with(out, a, vars, locals)?;
                return Ok(true);
            }
            if constant(a) == Some(u32::MAX) {
                write_c_with(out, b, vars, locals)?;
                return Ok(true);
            }
        }
        BinOp::Or => {
            if const_zero(b) {
                write_c_with(out, a, vars, locals)?;
                return Ok(true);
            }
            if const_zero(a) {
                write_c_with(out, b, vars, locals)?;
                return Ok(true);
            }
            if (constant(b) == Some(u32::MAX) && !a.can_assert())
                || (constant(a) == Some(u32::MAX) && !b.can_assert())
            {
                out.push_str("4294967295u");
                return Ok(true);
            }
        }
        BinOp::Xor => {
            if const_zero(b) {
                write_c_with(out, a, vars, locals)?;
                return Ok(true);
            }
            if const_zero(a) {
                write_c_with(out, b, vars, locals)?;
                return Ok(true);
            }
        }
        _ => {}
    }
    Ok(false)
}

pub(crate) fn write_c_with(
    out: &mut String,
    e: &Expr,
    vars: &Vars,
    locals: &Locals,
) -> Result<(), String> {
    match e {
        Expr::Lit(w) => {
            let _ = write!(out, "{w}u");
        }
        Expr::Val(v) => {
            locals.write_var(out, vars.get(*v)?);
        }
        _ if let Some(w) = constant(e) => {
            let _ = write!(out, "{w}u");
        }
        Expr::Not(a) => {
            if let Some(inner) = as_not(a)
                && is_bool(inner)
            {
                return write_c_with(out, inner, vars, locals);
            }
            out.push_str("(uint32_t)(");
            write_c_with(out, a, vars, locals)?;
            out.push_str(" == 0u)");
        }
        Expr::Shift(op, a, k) => match (op, *k) {
            (_, 0) => write_c_with(out, a, vars, locals)?,
            (_, k) if k >= 32 => {
                if !a.can_assert() {
                    out.push_str("0u");
                } else {
                    out.push('(');
                    write_c_with(out, a, vars, locals)?;
                    out.push_str(" & 0u)");
                }
            }
            (ShiftOp::Left, k) => {
                out.push_str("(uint32_t)(");
                write_c_with(out, a, vars, locals)?;
                let _ = write!(out, " << {k})");
            }
            (ShiftOp::Right, k) => {
                out.push('(');
                write_c_with(out, a, vars, locals)?;
                let _ = write!(out, " >> {k})");
            }
        },
        Expr::Wide(lane, args) => {
            let [a0, a1, b0, b1] = &**args;
            let (a, b) = (
                pair_with(a0, a1, vars, locals)?.c,
                pair_with(b0, b1, vars, locals)?.c,
            );
            let f = wide_fn(lane.op);
            if lane.hi {
                let _ = write!(out, "(uint32_t)({f}({a}, {b}) >> 32)");
            } else {
                let _ = write!(out, "(uint32_t){f}({a}, {b})");
            }
        }
        Expr::Bin(op, a, b) => {
            if *op == BinOp::Eq
                && let Some(neg) = as_not(e)
                && let Some(inner) = as_not(neg)
                && is_bool(inner)
            {
                return write_c_with(out, inner, vars, locals);
            }
            if matches!(*op, BinOp::And | BinOp::Or | BinOp::Add | BinOp::Sub)
                && let Some(word) = word_with(e, vars, locals)?
            {
                out.push_str(&word);
                return Ok(());
            }
            if *op == BinOp::Sub
                && let Some((x, j)) = unbiased_sar(e)
            {
                out.push_str("rc_sar(");
                write_c_with(out, &x, vars, locals)?;
                let _ = write!(out, ", {j}u)");
                return Ok(());
            }
            if write_simplified_bin(out, *op, a, b, vars, locals)? {
                return Ok(());
            }
            if *op == BinOp::Lt {
                if write_ordered(out, a, b, vars, locals)? {
                    return Ok(());
                }
                if !bare(b) {
                    out.push_str("(uint32_t)(");
                    write_c_with(out, a, vars, locals)?;
                    out.push_str(" < rc_opaque(");
                    write_c_with(out, b, vars, locals)?;
                    out.push_str("))");
                    return Ok(());
                }
            }
            write_bin(out, *op, a, b, vars, locals)?;
        }
    }
    Ok(())
}

pub(crate) fn c_with(e: &Expr, vars: &Vars, locals: &Locals) -> Result<String, String> {
    let mut out = String::new();
    write_c_with(&mut out, e, vars, locals)?;
    Ok(out)
}

pub(crate) fn c(e: &Expr, vars: &Vars) -> Result<String, String> {
    c_with(e, vars, &Locals::none())
}
