#![doc = "Zero-burn core lowering for Edition 2027 fixed-point `qmul` and `q16`/`q32` conversions."]

use crate::casts::normalized;
use crate::const_expr::ConstExpr;
use crate::ed2027_fixed::{
    fixed_mismatch, is_fixed_assoc, qmul_q16_bits, qmul_q32_bits, shift_const,
};
use crate::engine::{Cst, MAX_DEPTH};
use crate::grammar::Rule;
use crate::read::{Reader, kids, too_deep};
use crate::read_expr::Value;
use crate::signed::{self, At};
use crate::types::{ExprType, ScalarType};
use crate::wide64::{self, Pair, bin, lit};
use recant_ast::ast::{BinOp, Expr, ExprKind, Lane, Name, ShiftOp, WideOp};
use recant_ast::diag::{Code, Diagnostic};
use recant_ast::span::Span;

fn qmul_q16_expr(a: Expr, b: Expr, span: Span) -> Expr {
    if let (ExprKind::Lit(av), ExprKind::Lit(bv)) = (&a.kind, &b.kind) {
        return lit(qmul_q16_bits(*av, *bv), span);
    }
    let at = At {
        op: span,
        whole: span,
    };
    let a_hi = signed::shift_right(a.clone(), 31, at);
    let b_hi = signed::shift_right(b.clone(), 31, at);
    let [p_lo, p_hi] = wide64::mul([a, a_hi], [b, b_hi], span);
    let shifted = bin(
        BinOp::Or,
        shift_const(p_lo.clone(), ShiftOp::Right, 16, span),
        shift_const(p_hi, ShiftOp::Left, 16, span),
        span,
    );
    let round = bin(
        BinOp::And,
        shift_const(p_lo, ShiftOp::Right, 15, span),
        lit(1, span),
        span,
    );
    bin(BinOp::Add, shifted, round, span)
}

fn qmul_q32_pair(a: Pair, b: Pair, span: Span) -> Pair {
    if let ([ExprKind::Lit(a0), ExprKind::Lit(a1)], [ExprKind::Lit(b0), ExprKind::Lit(b1)]) =
        ([&a[0].kind, &a[1].kind], [&b[0].kind, &b[1].kind])
    {
        let av = u64::from(*a0) | (u64::from(*a1) << 32);
        let bv = u64::from(*b0) | (u64::from(*b1) << 32);
        return wide64::literal(qmul_q32_bits(av, bv), span);
    }
    let [w0, w1] = wide64::mul(a.clone(), b.clone(), span);
    let w2 = Expr {
        kind: ExprKind::Wide(
            Lane {
                op: WideOp::SMulHi,
                hi: false,
            },
            Box::new([a[0].clone(), a[1].clone(), b[0].clone(), b[1].clone()]),
        ),
        span,
    };
    let round = shift_const(w0, ShiftOp::Right, 31, span);
    wide64::add([w1, w2], [round, lit(0, span)], false, span)
}

fn is_zero_literal(v: &Value) -> bool {
    matches!(v.narrow_literal, Some(0)) || (v.adaptable && matches!(v.ty, ExprType::Literal(0)))
}

impl Reader<'_> {
    pub(crate) fn const_fixed_mul(&self, n: &Cst) -> Result<ConstExpr, Diagnostic> {
        let args = kids(n, Rule::Expression)
            .into_iter()
            .map(|e| self.const_expr(e))
            .collect::<Result<Vec<_>, _>>()?;
        Ok(ConstExpr::Call(
            Name {
                text: "qmul".into(),
                span: self.span(n),
            },
            None,
            args,
        ))
    }

    pub(crate) fn fixed_mul(
        &self,
        n: &Cst,
        wide: Option<ScalarType>,
        atoms: &impl Fn(&Cst) -> Option<Value>,
        span: Span,
    ) -> Result<Value, Diagnostic> {
        let exprs = kids(n, Rule::Expression);
        if exprs.len() != 2 {
            return Err(Diagnostic::new(
                Code::WrongArity,
                span,
                format!("`qmul` expects 2 arguments, found {}", exprs.len()),
            ));
        }
        let hint = wide.filter(|t| t.is_fixed());
        let a = crate::narrow_wrap::wrap(self.read_value_atoms(exprs[0], hint, atoms)?)?;
        let hint_b = match a.ty {
            ExprType::Known(ty) if ty.is_fixed() => Some(ty),
            _ => hint,
        };
        let b = crate::narrow_wrap::wrap(self.read_value_atoms(exprs[1], hint_b, atoms)?)?;
        let ty = match (a.ty, b.ty) {
            (ExprType::Known(ScalarType::Q16), ExprType::Known(ScalarType::Q16)) => ScalarType::Q16,
            (ExprType::Known(ScalarType::Q32), ExprType::Known(ScalarType::Q32)) => ScalarType::Q32,
            (ExprType::Known(t @ (ScalarType::Q16 | ScalarType::Q32)), _)
                if is_zero_literal(&b) =>
            {
                t
            }
            (_, ExprType::Known(t @ (ScalarType::Q16 | ScalarType::Q32)))
                if is_zero_literal(&a) =>
            {
                t
            }
            _ => {
                return Err(fixed_mismatch(
                    span,
                    "`qmul` requires two matching `q16` or two matching `q32` operands",
                ));
            }
        };
        crate::wide_expr::ensure_budget(&a, Some(&b), span)?;
        let depth = a.depth.max(b.depth) + 1;
        if depth > MAX_DEPTH {
            return Err(too_deep(span, false));
        }
        let taint = a.taint.clone().or(b.taint.clone());
        let mut out = if ty == ScalarType::Q16 {
            let a_lo = if is_zero_literal(&a) {
                lit(0, span)
            } else {
                a.lo
            };
            let b_lo = if is_zero_literal(&b) {
                lit(0, span)
            } else {
                b.lo
            };
            Value::word(
                qmul_q16_expr(a_lo, b_lo, span),
                ExprType::Known(ScalarType::Q16),
                taint,
            )
        } else {
            let ap = if is_zero_literal(&a) {
                wide64::literal(0, span)
            } else {
                a.pair()
            };
            let bp = if is_zero_literal(&b) {
                wide64::literal(0, span)
            } else {
                b.pair()
            };
            Value::wide(qmul_q32_pair(ap, bp, span), ScalarType::Q32, taint, false)
        };
        out.depth = depth;
        Ok(out)
    }

    pub(crate) fn fixed_call(
        &self,
        n: &Cst,
        atoms: &impl Fn(&Cst) -> Option<Value>,
        span: Span,
    ) -> Result<Option<Value>, Diagnostic> {
        let Some(limit) = kids(n, Rule::ScalarLimit).first().copied() else {
            return Ok(None);
        };
        let Some(ty) = self.scalar_type(limit)? else {
            return Ok(None);
        };
        let method = self.name(kids(limit, Rule::Identifier)[0])?;
        if !is_fixed_assoc(ty, &method.text) {
            return Ok(None);
        }
        if !kids(n, Rule::ConstArguments).is_empty() {
            return Err(Diagnostic::new(
                Code::InvalidConst,
                span,
                format!("`{}::{}` takes no const arguments", ty.name(), method.text),
            ));
        }
        let args = kids(n, Rule::Expression);
        if args.len() != 1 {
            return Err(Diagnostic::new(
                Code::WrongArity,
                span,
                format!(
                    "`{}::{}` expects 1 argument, found {}",
                    ty.name(),
                    method.text,
                    args.len()
                ),
            ));
        }
        let arg = args[0];
        let arg_span = self.span(arg);
        match (ty, method.text.as_str()) {
            (ScalarType::Q16, "from_raw") => self.fixed_q16_from_raw(arg, arg_span, atoms),
            (ScalarType::Q16, "to_raw") => self.fixed_q16_to_raw(arg, arg_span, atoms),
            (ScalarType::Q16, "from_int") => self.fixed_q16_from_int(arg, arg_span, span, atoms),
            (ScalarType::Q32, "from_raw") => self.fixed_q32_from_raw(arg, arg_span, span, atoms),
            (ScalarType::Q32, "to_raw") => self.fixed_q32_to_raw(arg, arg_span, atoms),
            (ScalarType::Q32, "from_int") => self.fixed_q32_from_int(arg, arg_span, span, atoms),
            _ => Ok(None),
        }
    }

    fn fixed_q16_from_raw(
        &self,
        arg: &Cst,
        arg_span: Span,
        atoms: &impl Fn(&Cst) -> Option<Value>,
    ) -> Result<Option<Value>, Diagnostic> {
        let v = crate::narrow_wrap::wrap(self.read_value_atoms(arg, None, atoms)?)?;
        if v.hi.is_some() {
            return Err(fixed_mismatch(
                arg_span,
                "`q16::from_raw` requires a 32-bit `i32` operand",
            ));
        }
        if let Some(bits) = v.narrow_literal {
            let s = bits as i64;
            if s < i64::from(i32::MIN) || s > i64::from(i32::MAX) {
                return Err(fixed_mismatch(
                    arg_span,
                    format!("`q16::from_raw` literal {s} out of i32 range"),
                ));
            }
            return Ok(Some(Value::word(
                lit(s as i32 as u32, arg_span),
                ExprType::Known(ScalarType::Q16),
                v.taint,
            )));
        }
        match v.ty {
            ExprType::Known(ScalarType::I32)
            | ExprType::UntypedInt(None | Some(true))
            | ExprType::Error => Ok(Some(Value::word(
                v.lo,
                ExprType::Known(ScalarType::Q16),
                v.taint,
            ))),
            _ => Err(fixed_mismatch(
                arg_span,
                "`q16::from_raw` requires an `i32` operand",
            )),
        }
    }

    fn fixed_q16_to_raw(
        &self,
        arg: &Cst,
        arg_span: Span,
        atoms: &impl Fn(&Cst) -> Option<Value>,
    ) -> Result<Option<Value>, Diagnostic> {
        let v = crate::narrow_wrap::wrap(self.read_value_atoms(arg, None, atoms)?)?;
        match v.ty {
            ExprType::Known(ScalarType::Q16) | ExprType::Error if v.hi.is_none() => Ok(Some(
                Value::word(v.lo, ExprType::Known(ScalarType::I32), v.taint),
            )),
            _ => Err(fixed_mismatch(
                arg_span,
                "`q16::to_raw` requires a `q16` operand",
            )),
        }
    }

    fn fixed_q16_from_int(
        &self,
        arg: &Cst,
        arg_span: Span,
        span: Span,
        atoms: &impl Fn(&Cst) -> Option<Value>,
    ) -> Result<Option<Value>, Diagnostic> {
        let v = crate::narrow_wrap::wrap(self.read_value_atoms(arg, None, atoms)?)?;
        if v.hi.is_some() {
            return Err(fixed_mismatch(
                arg_span,
                "`q16::from_int` requires a signed 32-bit integer operand",
            ));
        }
        if let Some(bits) = v.narrow_literal {
            let s = bits as i64;
            if s < i64::from(i16::MIN) || s > i64::from(i16::MAX) {
                return Err(fixed_mismatch(
                    arg_span,
                    format!("`q16::from_int` literal {s} out of range (-32768..=32767)"),
                ));
            }
            return Ok(Some(Value::word(
                lit(((s as i32) << 16) as u32, span),
                ExprType::Known(ScalarType::Q16),
                v.taint,
            )));
        }
        match v.ty {
            ExprType::Known(ty @ (ScalarType::I8 | ScalarType::I16)) => Ok(Some(Value::word(
                shift_const(normalized(v.lo, ty, span), ShiftOp::Left, 16, span),
                ExprType::Known(ScalarType::Q16),
                v.taint,
            ))),
            ExprType::Known(ScalarType::I32)
            | ExprType::UntypedInt(None | Some(true))
            | ExprType::Error => Ok(Some(Value::word(
                shift_const(v.lo, ShiftOp::Left, 16, span),
                ExprType::Known(ScalarType::Q16),
                v.taint,
            ))),
            _ => Err(fixed_mismatch(
                arg_span,
                "`q16::from_int` requires a signed integer operand (`i8`, `i16`, or `i32`)",
            )),
        }
    }

    fn fixed_q32_from_raw(
        &self,
        arg: &Cst,
        arg_span: Span,
        span: Span,
        atoms: &impl Fn(&Cst) -> Option<Value>,
    ) -> Result<Option<Value>, Diagnostic> {
        let v =
            crate::narrow_wrap::wrap(self.read_value_atoms(arg, Some(ScalarType::I64), atoms)?)?;
        let taint = v.taint.clone();
        let pair = match (v.hi.is_some(), v.ty, v.narrow_literal) {
            (true, ExprType::Known(ScalarType::I64), _) => v.pair(),
            (true, ExprType::Known(_), _) if v.adaptable => {
                let pair = v.pair();
                if matches!(pair[1].kind, ExprKind::Lit(hi) if hi >= 0x8000_0000) {
                    return Err(fixed_mismatch(
                        arg_span,
                        "`q32::from_raw` literal out of i64 range",
                    ));
                }
                pair
            }
            (false, _, Some(bits)) => wide64::literal(bits, span),
            (false, ExprType::Error, _) => v.pair(),
            _ => {
                return Err(fixed_mismatch(
                    arg_span,
                    "`q32::from_raw` requires an `i64` operand",
                ));
            }
        };
        Ok(Some(Value::wide(pair, ScalarType::Q32, taint, false)))
    }

    fn fixed_q32_to_raw(
        &self,
        arg: &Cst,
        arg_span: Span,
        atoms: &impl Fn(&Cst) -> Option<Value>,
    ) -> Result<Option<Value>, Diagnostic> {
        let v =
            crate::narrow_wrap::wrap(self.read_value_atoms(arg, Some(ScalarType::Q32), atoms)?)?;
        match v.ty {
            ExprType::Known(ScalarType::Q32) if v.hi.is_some() => {
                let taint = v.taint.clone();
                Ok(Some(Value::wide(v.pair(), ScalarType::I64, taint, false)))
            }
            _ => Err(fixed_mismatch(
                arg_span,
                "`q32::to_raw` requires a `q32` operand",
            )),
        }
    }

    fn fixed_q32_from_int(
        &self,
        arg: &Cst,
        arg_span: Span,
        span: Span,
        atoms: &impl Fn(&Cst) -> Option<Value>,
    ) -> Result<Option<Value>, Diagnostic> {
        let v = crate::narrow_wrap::wrap(self.read_value_atoms(arg, None, atoms)?)?;
        let taint = v.taint.clone();
        if let Some(bits) = v.narrow_literal {
            let s = bits as i64;
            if s < i64::from(i32::MIN) || s > i64::from(i32::MAX) {
                return Err(fixed_mismatch(
                    arg_span,
                    format!("`q32::from_int` literal {s} out of i32 range"),
                ));
            }
            return Ok(Some(Value::wide(
                [lit(0, span), lit(s as i32 as u32, span)],
                ScalarType::Q32,
                taint,
                false,
            )));
        }
        if v.hi.is_some() && v.adaptable {
            return Err(fixed_mismatch(
                arg_span,
                "`q32::from_int` literal out of i32 range",
            ));
        }
        let hi = match v.ty {
            ExprType::Known(ty @ (ScalarType::I8 | ScalarType::I16)) => normalized(v.lo, ty, span),
            ExprType::Known(ScalarType::I32)
            | ExprType::UntypedInt(None | Some(true))
            | ExprType::Error
                if v.hi.is_none() =>
            {
                v.lo
            }
            ExprType::Known(ScalarType::I64) if v.hi.is_some() => v.lo,
            _ => {
                return Err(fixed_mismatch(
                    arg_span,
                    "`q32::from_int` requires a signed integer operand",
                ));
            }
        };
        Ok(Some(Value::wide(
            [lit(0, span), hi],
            ScalarType::Q32,
            taint,
            false,
        )))
    }
}
