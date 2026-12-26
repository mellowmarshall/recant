use crate::const_expr::{ConstExpr, ConstValue};
use crate::engine::Cst;
use crate::grammar::Rule;
use crate::read::{Reader, kids};
use crate::structs::StructLayout;
use crate::type_alias::{Alias, AliasKind};
use crate::types::ScalarType;
use recant_ast::ast::Name;
use recant_ast::diag::{Code, Diagnostic};
use recant_ast::span::Span;

impl Reader<'_> {
    pub(crate) fn const_initializer(&self, n: &Cst) -> Result<ConstExpr, Diagnostic> {
        let value = if let Some(value) = kids(n, Rule::ConstArrayValue).first() {
            self.const_value_expr(value)?
        } else {
            self.const_expr(kids(n, Rule::Expression)[0])?
        };
        if let [ty] = kids(n, Rule::ModernType)[..] {
            let ty = crate::type_alias::read_type(ty, self, &mut |name, _| {
                Ok(Alias {
                    kind: if name == "word" {
                        AliasKind::Scalar(Rule::Identifier)
                    } else {
                        AliasKind::Named(name.into(), false)
                    },
                    secret: false,
                })
            })?;
            Ok(ConstExpr::Typed(ty, Box::new(value), self.span(n)))
        } else {
            Ok(value)
        }
    }

    pub(crate) fn const_name(&self, name: Name) -> ConstExpr {
        if crate::edition::is_modern(self.toks) && matches!(name.text.as_str(), "true" | "false") {
            let value = name.text == "true";
            ConstExpr::Boolean(name, value)
        } else {
            ConstExpr::Name(name)
        }
    }

    pub(crate) fn scalar_limit(&self, n: &Cst) -> Result<ConstExpr, Diagnostic> {
        let ty = self.scalar_type(n)?.ok_or_else(|| self.odd(n))?;
        let name = self.name(kids(n, Rule::Identifier)[0])?;
        if ty.is_fixed() {
            match name.text.as_str() {
                "ONE" => {
                    let one = if ty == ScalarType::Q16 {
                        1u64 << 16
                    } else {
                        1u64 << 32
                    };
                    return Ok(ConstExpr::Lit(ConstValue::Scalar(ty, one)));
                }
                "FRAC_BITS" => {
                    let frac = if ty == ScalarType::Q16 { 16u64 } else { 32u64 };
                    return Ok(ConstExpr::Lit(ConstValue::Scalar(ScalarType::U32, frac)));
                }
                _ => {}
            }
        }
        let unknown = || {
            Diagnostic::new(
                Code::InvalidConst,
                name.span,
                if ty.is_fixed() {
                    "expected MIN, MAX, BITS, BYTES, ONE, or FRAC_BITS"
                } else {
                    "expected MIN, MAX, BITS, or BYTES"
                },
            )
        };
        let width = ty.width().ok_or_else(unknown)?;
        let value = match (name.text.as_str(), ty.is_signed()) {
            ("BITS" | "BYTES", _) => {
                let count = if name.text == "BITS" {
                    width
                } else {
                    width / 8
                };
                return Ok(ConstExpr::Lit(ConstValue::Scalar(
                    ScalarType::U32,
                    u64::from(count),
                )));
            }
            ("MIN", true) => -(1i128 << (width - 1)),
            ("MIN", false) => 0,
            ("MAX", true) => (1i128 << (width - 1)) - 1,
            ("MAX", false) => (1i128 << width) - 1,
            _ => {
                if ty.is_fixed() {
                    let full = format!("{}::{}", ty.name(), name.text);
                    if self.locals.borrow().structs.consts.contains_key(&full) {
                        return Ok(ConstExpr::Name(recant_ast::ast::Name {
                            text: full,
                            span: self.span(n),
                        }));
                    }
                }
                return Err(unknown());
            }
        };
        Ok(ConstExpr::Lit(ConstValue::Scalar(ty, value as u64)))
    }
}

pub(crate) fn numeric(value: ConstValue) -> ConstValue {
    match value {
        ConstValue::Scalar(ty, v) if ty.is_wide() => ConstValue::Wide(v),
        ConstValue::Scalar(_, v) => ConstValue::Word(v as u32),
        value => value,
    }
}

fn resolve(kind: &AliasKind, layout: &StructLayout) -> Option<AliasKind> {
    match kind {
        AliasKind::Named(name, _) => layout.aliases.get(name).map(|a| a.kind.clone()),
        _ => Some(kind.clone()),
    }
}

fn holds_bytes(expr: &ConstExpr) -> bool {
    match expr {
        ConstExpr::Lit(ConstValue::Bytes(_)) => true,
        ConstExpr::Array(values, _, _) => values.iter().any(holds_bytes),
        _ => false,
    }
}

fn depth(kind: &AliasKind, layout: &StructLayout) -> usize {
    let mut current = resolve(kind, layout);
    let mut depth = 0;
    while let Some(AliasKind::Array(element, _)) = current {
        depth += 1;
        current = if depth < 128 {
            resolve(&element, layout)
        } else {
            None
        };
    }
    depth
}

fn holds_array_value(expr: &ConstExpr, depth: usize) -> bool {
    match expr {
        ConstExpr::Array(values, _, _) => {
            depth > 1 && values.iter().any(|v| holds_array_value(v, depth - 1))
        }
        ConstExpr::Name(_) | ConstExpr::Variant(..) | ConstExpr::ByteIndex(..) => depth > 0,
        _ => false,
    }
}

pub(crate) fn structural_array(ty: &Alias, expr: &ConstExpr, layout: &StructLayout) -> bool {
    let depth = depth(&ty.kind, layout);
    depth > 0 && (holds_bytes(expr) || holds_array_value(expr, depth))
}

pub(crate) fn evaluate(
    ty: &Alias,
    expr: &ConstExpr,
    span: Span,
    layout: &StructLayout,
    errors: &mut Vec<Diagnostic>,
) -> Option<ConstValue> {
    let kind = resolve(&ty.kind, layout);
    match (kind, expr) {
        (Some(AliasKind::Array(element, length)), ConstExpr::Array(..)) => {
            let mut dims = Vec::new();
            let mut current = AliasKind::Array(element, length);
            loop {
                match current {
                    AliasKind::Array(element, length) => {
                        let mut tokens = Vec::new();
                        let node = length.insert(&mut tokens, span);
                        let size = Reader::new(&tokens).const_word(&node).ok()?;
                        dims.push(crate::structs::resolve_const(&size, layout, errors)?);
                        current = resolve(&element, layout)?;
                    }
                    AliasKind::Scalar(rule) => {
                        let elem = ScalarType::from_rule(rule)?;
                        let total = dims.iter().try_fold(1u32, |p, d| p.checked_mul(*d));
                        if dims.contains(&0) || total.is_none_or(|n| n > 1024) {
                            errors.push(Diagnostic::new(Code::ArraySize, span,
                                "const arrays require positive axes and at most 1024 scalar elements"));
                            return None;
                        }
                        let mut words = Vec::new();
                        flatten(elem, expr, &dims, layout, errors, &mut words)?;
                        return Some(ConstValue::Array(elem, words.into(), dims));
                    }
                    _ => return mismatch(span, errors),
                }
            }
        }
        (Some(AliasKind::Scalar(rule)), value) if !matches!(value, ConstExpr::Array(..)) => {
            let ty = ScalarType::from_rule(rule)?;
            element_value(ty, value, span, layout, errors).map(|v| ConstValue::Scalar(ty, v))
        }
        _ => mismatch(span, errors),
    }
}

fn mismatch(span: Span, errors: &mut Vec<Diagnostic>) -> Option<ConstValue> {
    errors.push(Diagnostic::new(
        Code::TypeMismatch,
        span,
        "const initializer does not match its declared type",
    ));
    None
}

fn element_value(
    ty: ScalarType,
    value: &ConstExpr,
    span: Span,
    layout: &StructLayout,
    errors: &mut Vec<Diagnostic>,
) -> Option<u64> {
    if ty.is_fixed() {
        let val = crate::const_operators::operand(value, layout, errors)?;
        return match val {
            ConstValue::Scalar(src, bits) if src == ty => Some(bits),
            ConstValue::Word(0) | ConstValue::Wide(0) | ConstValue::Integer(0) => Some(0),
            ConstValue::Word(v) => {
                if let Err(d) = crate::ed2027_fixed::check_fixed_literal(ty, u64::from(v), span) {
                    errors.push(d);
                }
                None
            }
            ConstValue::Wide(v) => {
                if let Err(d) = crate::ed2027_fixed::check_fixed_literal(ty, v, span) {
                    errors.push(d);
                }
                None
            }
            ConstValue::Integer(n) => {
                if let Err(d) = crate::ed2027_fixed::check_fixed_literal(ty, n as u64, span) {
                    errors.push(d);
                }
                None
            }
            _ => {
                mismatch(span, errors);
                None
            }
        };
    }
    let before = errors.len();
    let Some(integer) = integer(value, layout, errors) else {
        if errors.len() == before {
            mismatch(span, errors);
        }
        return None;
    };
    let width = ty.width().unwrap_or(1);
    let (min, max) = if ty.is_signed() {
        (-(1i128 << (width - 1)), (1i128 << (width - 1)) - 1)
    } else {
        (0, (1i128 << width) - 1)
    };
    if integer < min || integer > max {
        errors.push(Diagnostic::new(
            Code::TypeMismatch,
            span,
            format!(
                "const element {integer} is outside {} ({})",
                ty.name(),
                ty.range_desc()
            ),
        ));
        None
    } else {
        Some(integer as u64)
    }
}

fn integer(expr: &ConstExpr, layout: &StructLayout, errors: &mut Vec<Diagnostic>) -> Option<i128> {
    match expr {
        ConstExpr::Unary(Rule::Minus, _, value) => integer(value, layout, errors)?.checked_neg(),
        ConstExpr::Bin(op, _, a, b) if matches!(op, Rule::Plus | Rule::Minus | Rule::Times) => {
            let (a, b) = (integer(a, layout, errors)?, integer(b, layout, errors)?);
            match op {
                Rule::Plus => a.checked_add(b),
                Rule::Minus => a.checked_sub(b),
                _ => a.checked_mul(b),
            }
        }
        _ => match crate::const_operators::operand(expr, layout, errors)? {
            ConstValue::Word(v) => Some(i128::from(v)),
            ConstValue::Wide(v) => Some(i128::from(v)),
            ConstValue::Scalar(ty, _) if ty.is_fixed() => {
                mismatch(Span::default(), errors);
                None
            }
            ConstValue::Scalar(ty, v) => Some(if ty.is_signed() {
                if ty.is_wide() {
                    i128::from(v as i64)
                } else {
                    i128::from(v as i32)
                }
            } else {
                i128::from(v)
            }),
            _ => {
                mismatch(Span::default(), errors);
                None
            }
        },
    }
}

impl Reader<'_> {
    pub(crate) fn const_array_literal(&self, node: &Cst) -> Result<ConstExpr, Diagnostic> {
        if let Some(comp) = kids(node, Rule::ConstComprehension).first() {
            let child = &kids(comp, Rule::ConstArrayValue)[0].kids[0];
            let value = self.const_value_expr(child)?;
            return Ok(ConstExpr::Comprehension(
                Box::new(self.const_iteration(comp, Some(self.span(node)))?),
                Box::new(value),
            ));
        }
        let values = kids(node, Rule::ConstArrayValue)
            .into_iter()
            .map(|value| self.const_value_expr(value))
            .collect::<Result<Vec<_>, _>>()?;
        let repeat = kids(node, Rule::Expression)
            .first()
            .map(|e| self.const_expr(e).map(Box::new))
            .transpose()?;
        Ok(ConstExpr::Array(values, repeat, self.span(node)))
    }
}

fn flatten(
    ty: ScalarType,
    expr: &ConstExpr,
    dims: &[u32],
    layout: &StructLayout,
    errors: &mut Vec<Diagnostic>,
    out: &mut Vec<u64>,
) -> Option<()> {
    if dims.is_empty() {
        out.push(element_value(
            ty,
            expr,
            recant_ast::span::Span::default(),
            layout,
            errors,
        )?);
        return Some(());
    }
    let ConstExpr::Array(values, repeat, span) = expr else {
        mismatch(recant_ast::span::Span::default(), errors);
        return None;
    };
    let count = if let Some(repeat) = repeat {
        repeat.eval(layout, errors)?.word()?
    } else {
        values.len() as u32
    };
    if count != dims[0] {
        errors.push(Diagnostic::new(
            Code::ArraySize,
            *span,
            "const array axis length differs from its declared shape",
        ));
        return None;
    }
    if repeat.is_some() {
        for _ in 0..count {
            flatten(ty, &values[0], &dims[1..], layout, errors, out)?;
        }
    } else {
        for value in values {
            flatten(ty, value, &dims[1..], layout, errors, out)?;
        }
    }
    Some(())
}
