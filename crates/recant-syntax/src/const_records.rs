use crate::const_expr::{ConstExpr, ConstValue};
use crate::const_fn::invalid;
use crate::engine::Cst;
use crate::grammar::Rule;
use crate::read::{Reader, kids};
use crate::structs::StructLayout;
use crate::type_alias::{Alias, AliasKind};
use recant_ast::ast::Name;
use recant_ast::diag::Diagnostic;
use recant_ast::span::Span;

impl Reader<'_> {
    pub(crate) fn const_value_expr(&self, node: &Cst) -> Result<ConstExpr, Diagnostic> {
        match node.rule {
            Rule::ConstArrayValue => self.const_value_expr(&node.kids[0]),
            Rule::ConstArrayLiteral => self.const_array_literal(node),
            Rule::ConstRecordLiteral => {
                let name = self.name(kids(node, Rule::Identifier)[0])?;
                let fields = kids(node, Rule::ConstRecordField)
                    .into_iter()
                    .map(|field| {
                        let name = self.name(kids(field, Rule::Identifier)[0])?;
                        let value = self.const_value_expr(kids(field, Rule::ConstArrayValue)[0])?;
                        Ok((name, value))
                    })
                    .collect::<Result<Vec<_>, Diagnostic>>()?;
                let base = kids(node, Rule::ConstRecordUpdate)
                    .first()
                    .map(|base| {
                        self.const_expr(kids(base, Rule::Expression)[0])
                            .map(Box::new)
                    })
                    .transpose()?;
                Ok(ConstExpr::Record(Some(name), fields, base, self.span(node)))
            }
            Rule::ConstTupleLiteral => {
                let values = kids(node, Rule::ConstArrayValue)
                    .into_iter()
                    .enumerate()
                    .map(|(i, value)| {
                        Ok((
                            Name {
                                text: i.to_string(),
                                span: self.span(value),
                            },
                            self.const_value_expr(value)?,
                        ))
                    })
                    .collect::<Result<Vec<_>, Diagnostic>>()?;
                Ok(ConstExpr::Record(None, values, None, self.span(node)))
            }
            _ => self.const_expr(node),
        }
    }

    pub(crate) fn const_path(&self, node: &Cst) -> Result<ConstExpr, Diagnostic> {
        let path = self.place(node)?;
        if path.len() > 1 && !crate::edition::is_modern(self.toks) {
            let text = path
                .iter()
                .map(|n| n.text.as_str())
                .collect::<Vec<_>>()
                .join(".");
            return Ok(ConstExpr::NotConst(
                self.span(node),
                format!("`{text}` is a struct field"),
            ));
        }
        let mut path = path.into_iter();
        let mut value = self.const_name(path.next().ok_or_else(|| self.odd(node))?);
        for field in path {
            value = ConstExpr::Field(Box::new(value), field);
        }
        Ok(value)
    }

    pub(crate) fn const_index_expr(&self, node: &Cst) -> Result<ConstExpr, Diagnostic> {
        let place = kids(node, Rule::Place)[0];
        let mut value = self.const_path(place)?;
        for index in kids(node, Rule::Expression) {
            value = ConstExpr::ByteIndex(
                Box::new(value),
                Box::new(self.const_expr(index)?),
                self.span(node),
            );
        }
        for field in kids(node, Rule::Identifier) {
            value = ConstExpr::Field(Box::new(value), self.name(field)?);
        }
        Ok(value)
    }
}

pub(crate) fn field(value: &ConstValue, name: &Name) -> Result<ConstValue, Diagnostic> {
    if let ConstValue::Record(key, _) = value
        && crate::const_enum_types::is_enum(key)
    {
        return Err(invalid(
            name.span,
            "an enum value has no fields; match it to read its payload",
        ));
    }
    leaf(value, name)
}

pub(crate) fn leaf(value: &ConstValue, name: &Name) -> Result<ConstValue, Diagnostic> {
    if let ConstValue::Record(_, fields) = value {
        return fields
            .iter()
            .find(|(key, _)| key == &name.text)
            .map(|(_, v)| v.clone())
            .ok_or_else(|| invalid(name.span, format!("unknown constant field `{}`", name.text)));
    }
    Err(invalid(
        name.span,
        "field selection requires a constant record or tuple",
    ))
}

pub(crate) fn prepare(expr: &ConstExpr, layout: &mut StructLayout, errors: &mut Vec<Diagnostic>) {
    if let ConstExpr::Typed(alias, _, span) = expr {
        prepare_kind(&alias.kind, *span, layout, errors);
    }
}

fn prepare_kind(
    kind: &AliasKind,
    span: Span,
    layout: &mut StructLayout,
    errors: &mut Vec<Diagnostic>,
) {
    match kind {
        AliasKind::Array(element, _) => prepare_kind(element, span, layout, errors),
        AliasKind::Named(name, _) => {
            if let Some(alias) = layout.aliases.get(name).cloned() {
                prepare_kind(&alias.kind, span, layout, errors);
            }
            crate::tuples::ensure(
                layout,
                &Name {
                    text: name.clone(),
                    span,
                },
                errors,
            );
        }
        _ => {}
    }
}

pub(crate) fn contains_record(alias: &Alias, layout: &StructLayout) -> bool {
    let mut kind = &alias.kind;
    for _ in 0..128 {
        match kind {
            AliasKind::Array(element, _) => kind = element,
            AliasKind::Named(name, _) => {
                if let Some(alias) = layout.aliases.get(name) {
                    kind = &alias.kind;
                } else {
                    return true;
                }
            }
            AliasKind::Scalar(_) | AliasKind::Simd(..) => return false,
        }
    }
    true
}
