use crate::engine::{Cst, MAX_DEPTH};
use crate::grammar::Rule;
use crate::read::{Reader, kids, too_deep};
use crate::read_expr::Value;
use crate::signed::{self, At};
use crate::types::{ExprType, ScalarType};
use crate::wide64::{bin, lit};
use recant_ast::ast::{BinOp, Expr, ExprKind, ShiftOp};
use recant_ast::diag::{Code, Diagnostic};
use recant_ast::span::Span;

impl Reader<'_> {
    pub(crate) fn check_unsigned_literal(
        &self,
        node: &Cst,
        target: Option<ScalarType>,
    ) -> Result<(), Diagnostic> {
        if crate::edition::is_modern(self.toks) && target.is_some_and(ScalarType::is_unsigned) {
            let mut root = node;
            while !(root.rule == Rule::Unary
                && root
                    .kids
                    .first()
                    .is_some_and(|n| n.rule == Rule::PrefixOperator))
            {
                let mut children = root.kids.iter().filter(|n| n.rule.terminal().is_none());
                let Some(child) = children.next() else {
                    return Ok(());
                };
                if children.next().is_some() {
                    return Ok(());
                }
                root = child;
            }
            if root
                .kids
                .first()
                .is_none_or(|n| crate::read::leaf(n).rule != Rule::Minus)
            {
                return Ok(());
            }
            let mut errors = Vec::new();
            if let Ok(expr) = self.const_expr(node)
                && crate::const_casts::negative(&expr, &self.locals.borrow().structs, &mut errors)
            {
                return Err(Diagnostic::new(
                    Code::TypeMismatch,
                    self.span(node),
                    "negative literal requires an explicit cast to an unsigned type",
                ));
            }
        }
        Ok(())
    }

    pub(crate) fn cast_type(&self, node: &Cst) -> Result<ScalarType, Diagnostic> {
        let span = self.span(node);
        if !crate::edition::is_modern(self.toks) {
            return Err(Diagnostic::new(
                Code::Syntax,
                span,
                "`as` casts require edition \"2027\"",
            ));
        }
        let scalar = node.kids.iter().find(|n| n.rule == Rule::ScalarType);
        if scalar.is_none()
            && let Some(raw) = node.kids.iter().find(|n| n.rule == Rule::ModernScalarType)
        {
            let alias = crate::type_alias::read_type(raw, self, &mut |name, at| {
                if name == "word" {
                    return Ok(crate::type_alias::Alias {
                        kind: crate::type_alias::AliasKind::Scalar(Rule::Identifier),
                        secret: false,
                    });
                }
                self.locals
                    .borrow()
                    .structs
                    .aliases
                    .get(name)
                    .cloned()
                    .ok_or_else(|| {
                        Diagnostic::new(
                            Code::TypeMismatch,
                            at,
                            format!("unknown scalar type alias `{name}`"),
                        )
                    })
            })?;
            if let crate::type_alias::AliasKind::Scalar(rule) = alias.kind
                && let Some(ty) = ScalarType::from_rule(rule)
            {
                return Ok(ty);
            }
        }
        scalar
            .and_then(|n| n.kids.first())
            .and_then(|n| ScalarType::from_rule(n.rule))
            .ok_or_else(|| {
                Diagnostic::new(
                    Code::TypeMismatch,
                    span,
                    "cast target must be a scalar type or scalar type alias",
                )
            })
    }

    pub(crate) fn read_cast(
        &self,
        node: &Cst,
        atoms: &impl Fn(&Cst) -> Option<Value>,
    ) -> Result<Value, Diagnostic> {
        let first = node.kids.first().ok_or_else(|| self.odd(node))?;
        let mut value = self.read_value_atoms(first, None, atoms)?;
        for target in kids(node, Rule::CastType) {
            let ty = self.cast_type(target)?;
            let span = value.lo.span.to(self.span(target));
            value = convert(value, ty, span)?;
        }
        Ok(value)
    }
}

pub(crate) fn normalized(lo: Expr, ty: ScalarType, span: Span) -> Expr {
    match ty {
        ScalarType::Bool => nonzero(lo, span),
        ScalarType::U8 | ScalarType::U16 => {
            let mask = if ty == ScalarType::U8 { 255 } else { 65535 };
            bin(BinOp::And, lo, lit(mask, span), span)
        }
        ScalarType::I8 | ScalarType::I16 => {
            let amount = if ty == ScalarType::I8 { 24 } else { 16 };
            let shifted = Expr {
                kind: ExprKind::Shift(ShiftOp::Left, Box::new(lo), amount),
                span,
            };
            signed::shift_right(
                shifted,
                amount,
                At {
                    op: span,
                    whole: span,
                },
            )
        }
        _ => lo,
    }
}

fn nonzero(lo: Expr, span: Span) -> Expr {
    Expr {
        kind: ExprKind::Not(Box::new(bin(BinOp::Eq, lo, lit(0, span), span))),
        span,
    }
}

fn depth(expr: &Expr) -> usize {
    match &expr.kind {
        ExprKind::Bin(_, a, b) => 1 + depth(a).max(depth(b)),
        ExprKind::Not(a) | ExprKind::Shift(_, a, _) => 1 + depth(a),
        _ => 1,
    }
}

pub(crate) fn convert(value: Value, target: ScalarType, span: Span) -> Result<Value, Diagnostic> {
    let wrapped = value.unwrapped;
    let mut value = crate::narrow_wrap::wrap(value)?;
    let previous = value.depth;
    let source = match value.ty {
        ExprType::Known(ty) => ty,
        ExprType::Predicate => ScalarType::Bool,
        _ => ScalarType::Word,
    };
    if source.is_fixed() || target.is_fixed() {
        return crate::ed2027_fixed::convert_fixed(value, source, target, span);
    }
    if target.is_wide() && source.is_signed() && value.hi.is_none() {
        crate::wide_expr::ensure_budget(&value, None, span)?;
    }
    if let Some(bits) = value.narrow_literal {
        let bits = convert_bits(bits, ScalarType::U64, target);
        value.lo = lit(bits as u32, span);
        value.hi = target.is_wide().then(|| lit((bits >> 32) as u32, span));
    } else {
        let lo = value.lo;
        let hi = value.hi;
        let (lo, hi) = if target == ScalarType::Bool {
            let word = match hi {
                Some(hi) => bin(BinOp::Or, lo, hi, span),
                None => lo,
            };
            (nonzero(word, span), None)
        } else {
            let narrow = matches!(
                target,
                ScalarType::I8 | ScalarType::U8 | ScalarType::I16 | ScalarType::U16
            );
            let widens = wrapped && source.width() < target.width();
            let lo = if narrow && source != ScalarType::Bool || wrapped {
                lo
            } else {
                normalized(lo, source, span)
            };
            if target.is_wide() {
                let hi = hi.unwrap_or_else(|| {
                    if source.is_signed() {
                        signed::shift_right(
                            lo.clone(),
                            31,
                            At {
                                op: span,
                                whole: span,
                            },
                        )
                    } else {
                        lit(0, span)
                    }
                });
                (lo, Some(hi))
            } else if widens && !(source.is_signed() && target.is_unsigned()) {
                (lo, None)
            } else {
                (normalized(lo, target, span), None)
            }
        };
        value.lo = lo;
        value.hi = hi;
    }
    value.lo.span = span;
    if let Some(hi) = &mut value.hi {
        hi.span = span;
    }
    value.depth = (previous + 1).max(depth(&value.lo).max(value.hi.as_ref().map_or(0, depth)));
    if value.depth > MAX_DEPTH {
        return Err(too_deep(span, false));
    }
    value.ty = ExprType::Known(target);
    value.adaptable = false;
    value.narrow_literal = None;
    Ok(value)
}

pub(crate) fn convert_bits(bits: u64, source: ScalarType, target: ScalarType) -> u64 {
    if source.is_fixed() || target.is_fixed() {
        return crate::ed2027_fixed::convert_fixed_bits(bits, source, target).unwrap_or(0);
    }
    if target == ScalarType::Bool {
        return u64::from(if source.is_wide() {
            bits != 0
        } else {
            bits as u32 != 0
        });
    }
    let bits = if source == ScalarType::Bool {
        u64::from(bits as u32 != 0)
    } else {
        bits
    };
    match target {
        ScalarType::U8 => return bits & 255,
        ScalarType::U16 => return bits & 65535,
        ScalarType::I8 => return bits as i8 as i32 as u32 as u64,
        ScalarType::I16 => return bits as i16 as i32 as u32 as u64,
        _ => {}
    }
    let bits = match source {
        ScalarType::Bool => u64::from(bits as u32 != 0),
        ScalarType::U8 => bits & 255,
        ScalarType::U16 => bits & 65535,
        ScalarType::I8 => bits as i8 as i64 as u64,
        ScalarType::I16 => bits as i16 as i64 as u64,
        ScalarType::I32 => bits as i32 as i64 as u64,
        ScalarType::U32 | ScalarType::Word => bits as u32 as u64,
        _ => bits,
    };
    match target {
        ScalarType::Word | ScalarType::U32 | ScalarType::I32 => bits as u32 as u64,
        _ => bits,
    }
}

pub(crate) fn reject_contract_casts(node: &Cst, reader: &Reader<'_>) -> Result<(), Diagnostic> {
    if node.rule == Rule::CastType {
        return Err(Diagnostic::new(
            Code::TypeMismatch,
            reader.span(node),
            "`as` casts are not supported in contracts",
        ));
    }
    for child in &node.kids {
        reject_contract_casts(child, reader)?;
    }
    Ok(())
}
