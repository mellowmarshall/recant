use crate::const_expr::ConstValue;
use crate::engine::Cst;
use crate::grammar::Rule;
use crate::read::{Reader, kids};
use crate::read_expr::Value;
use crate::types::{ExprType, ScalarType};
use crate::wide64;
use recant_ast::ast::ExprKind;
use recant_ast::contracts::Term;
use recant_ast::diag::Diagnostic;
use recant_ast::span::Span;

fn invalid(span: Span, message: impl Into<String>) -> Diagnostic {
    crate::const_fn::invalid(span, message)
}

fn shape(value: &ConstValue) -> &'static str {
    match value {
        ConstValue::Record(..) => "a constant record or tuple",
        ConstValue::Bytes(_) => "a constant byte string",
        ConstValue::Array(..) | ConstValue::RecordArray(_) | ConstValue::SymbolicArray(..) => {
            "a constant array"
        }
        _ => "a constant out of the 64-bit range",
    }
}

impl Reader<'_> {
    fn contract_const_base(&self, place: &Cst) -> Option<(usize, ConstValue)> {
        let path = self.place(place).ok()?;
        let locals = self.locals.borrow();
        let name = path.first()?.text.as_str();
        let shadowed = locals.is_param(name)
            || locals.open.iter().any(|scope| scope.source == name)
            || locals
                .arm_bindings
                .iter()
                .any(|(bound, _, _)| bound == name);
        let value = locals.structs.consts.get(name).filter(|_| !shadowed)?;
        Some((path.len(), value.clone()))
    }

    pub(crate) fn is_contract_const(&self, n: &Cst) -> bool {
        match n.rule {
            Rule::ScalarLimit | Rule::ConstCall => true,
            Rule::Primary => crate::const_postfix::is_postfix(n),
            Rule::Place => self.contract_const_base(n).is_some_and(|(len, value)| {
                len > 1
                    || !matches!(
                        value,
                        ConstValue::Word(_)
                            | ConstValue::Wide(_)
                            | ConstValue::Tag(..)
                            | ConstValue::Scalar(ScalarType::Word, _)
                    )
            }),
            Rule::VariantTag => self.variant_tag(n).ok().is_some_and(|(owner, member)| {
                let key = format!(
                    "{}::{}",
                    owner.text.trim_start_matches("enum "),
                    member.text
                );
                self.locals
                    .borrow()
                    .structs
                    .consts
                    .get(&key)
                    .is_some_and(|value| {
                        !matches!(
                            value,
                            ConstValue::Word(_)
                                | ConstValue::Wide(_)
                                | ConstValue::Tag(..)
                                | ConstValue::Scalar(ScalarType::Word, _)
                        )
                    })
            }),
            Rule::ArrayRead => kids(n, Rule::ArrayElement)
                .first()
                .and_then(|el| kids(el, Rule::Place).first().copied())
                .and_then(|place| self.contract_const_base(place))
                .is_some_and(|(len, value)| len > 1 || !matches!(value, ConstValue::Bytes(_))),
            _ => false,
        }
    }

    pub(crate) fn is_contract_const_place(&self, n: &Cst) -> bool {
        let place = match n.rule {
            Rule::Place => Some(n),
            _ => kids(n, Rule::Place).first().copied(),
        };
        place.is_some_and(|place| {
            (self.contract_const_base(place))
                .is_some_and(|(len, value)| len > 1 || value.word().is_none())
        })
    }

    pub(crate) fn contract_const(&self, n: &Cst) -> Result<Option<Value>, Diagnostic> {
        if !self.is_contract_const(n) {
            return Ok(None);
        }
        let span = self.span(n);
        let expr = self.const_expr(n)?;
        let locals = self.locals.borrow();
        let layout = &locals.structs;
        if expr.has_value_branch() || !expr.is_closed(layout) {
            return Err(invalid(
                span,
                "a contract reads a constant only through a closed constant expression: every index and argument must be a constant",
            ));
        }
        let mut errors = Vec::new();
        let Some(value) = expr.eval(layout, &mut errors) else {
            return Err(errors
                .into_iter()
                .next()
                .unwrap_or_else(|| invalid(span, "invalid constant expression in a contract")));
        };
        let word = |bits: u32| Value::word(wide64::lit(bits, span), ExprType::Literal(bits), None);
        let wide =
            |bits: u64| Value::wide(wide64::literal(bits, span), ScalarType::U64, None, true);
        Ok(Some(match value {
            ConstValue::Word(bits) => word(bits),
            ConstValue::Scalar(ScalarType::Word, bits) => word(bits as u32),
            ConstValue::Scalar(ty, bits) => crate::const_array_lut::scalar(ty, bits, span),
            ConstValue::Wide(bits) => wide(bits),
            ConstValue::Integer(bits) if u32::try_from(bits).is_ok() => word(bits as u32),
            ConstValue::Integer(bits) if u64::try_from(bits).is_ok() => wide(bits as u64),
            other => match crate::enum_operands::tags(layout, std::slice::from_ref(&other)) {
                Some((key, tags)) => {
                    let mut value = crate::const_array_lut::scalar(ScalarType::U32, tags[0], span);
                    value.enum_type = Some(crate::enum_operands::EnumType::strict(key));
                    value
                }
                None => {
                    return Err(invalid(
                        span,
                        format!(
                            "a contract reads a scalar constant, found {}: read one scalar field or element",
                            shape(&other)
                        ),
                    ));
                }
            },
        }))
    }

    pub(crate) fn contract_const_term(
        &self,
        n: &Cst,
    ) -> Result<Option<(Term, ExprType, Option<crate::enum_operands::EnumType>)>, Diagnostic> {
        let Some(value) = self.contract_const(n)? else {
            return Ok(None);
        };
        match (&value.lo.kind, &value.hi) {
            (ExprKind::Lit(bits), None) => Ok(Some((Term::Lit(*bits), value.ty, value.enum_type))),
            _ => Err(crate::wide_expr::mismatch(
                self.span(n),
                "a 64-bit constant requires a 64-bit contract comparison",
            )),
        }
    }

    pub(crate) fn has_wide_contract_consts(&self, n: &Cst) -> bool {
        if self.is_contract_const(n) {
            return matches!(self.contract_const(n), Ok(Some(value)) if value.hi.is_some());
        }
        n.kids.iter().any(|k| self.has_wide_contract_consts(k))
    }
}
