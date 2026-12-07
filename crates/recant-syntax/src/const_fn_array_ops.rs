use crate::const_expr::{ConstExpr, ConstValue};
use crate::const_fn::{Access, invalid};
use crate::const_fn_eval::Evaluator;
use crate::engine::Cst;
use crate::grammar::Rule;
use crate::read::{Reader, kids};
use recant_ast::ast::Name;
use recant_ast::diag::Diagnostic;
use recant_ast::span::Span;

impl Reader<'_> {
    pub(crate) fn const_assignment_path(
        &self,
        node: &Cst,
    ) -> Result<(Name, Vec<Access>), Diagnostic> {
        let place = if node.rule == Rule::ArrayElement {
            kids(node, Rule::Place)[0]
        } else {
            node
        };
        let mut names = self.place(place)?.into_iter();
        let root = names.next().ok_or_else(|| self.odd(node))?;
        let mut path: Vec<_> = names.map(Access::Field).collect();
        if node.rule == Rule::ArrayElement {
            for child in &node.kids {
                match child.rule {
                    Rule::Expression => {
                        path.push(Access::Index(self.const_expr(child)?, self.span(child)))
                    }
                    Rule::Identifier => path.push(Access::Field(self.name(child)?)),
                    _ => {}
                }
            }
        }
        Ok((root, path))
    }
}

pub(crate) fn access_expr(name: &Name, path: &[Access]) -> ConstExpr {
    path.iter().fold(
        ConstExpr::Name(name.clone()),
        |value, access| match access {
            Access::Field(field) => ConstExpr::Field(Box::new(value), field.clone()),
            Access::Index(index, span) => {
                ConstExpr::ByteIndex(Box::new(value), Box::new(index.clone()), *span)
            }
        },
    )
}

pub(crate) fn leaves(value: &ConstValue) -> usize {
    match value {
        ConstValue::Record(_, fields) => fields.iter().map(|(_, v)| leaves(v)).sum(),
        ConstValue::RecordArray(values) => values.iter().map(leaves).sum(),
        ConstValue::Array(_, values, _) => values.len(),
        _ => 1,
    }
}

pub(crate) fn checked_array(values: Vec<ConstValue>, span: Span) -> Result<ConstValue, Diagnostic> {
    if values.is_empty() || values.iter().map(leaves).sum::<usize>() > 1024 {
        return Err(invalid(
            span,
            "constant array requires 1..=1024 scalar leaves",
        ));
    }
    let ty = crate::const_fn_check::value_type(&values[0]);
    for value in &values[1..] {
        crate::const_fn_records::expect(&ty, &crate::const_fn_check::value_type(value), span)?;
    }
    Ok(ConstValue::RecordArray(values.into()))
}

impl Evaluator<'_> {
    pub(crate) fn array_literal(
        &mut self,
        values: &[ConstExpr],
        repeat: Option<&ConstExpr>,
        span: Span,
    ) -> Result<ConstValue, Diagnostic> {
        let count = if let Some(repeat) = repeat {
            crate::const_fn_scalar::integer(&self.expr(repeat)?, span)?
        } else {
            values.len() as i128
        };
        if !(1..=1024).contains(&count) {
            return Err(invalid(span, "invalid constant array length"));
        }
        let mut out = Vec::new();
        if repeat.is_some() {
            let value = self.expr(&values[0])?;
            if leaves(&value).saturating_mul(count as usize) > 1024 {
                return Err(invalid(span, "constant array exceeds 1024 scalar leaves"));
            }
            out.resize(count as usize, value);
        } else {
            for value in values {
                self.step(span)?;
                out.push(self.expr(value)?);
            }
        }
        checked_array(out, span)
    }

    pub(crate) fn comprehension(&mut self, expr: &ConstExpr) -> Result<ConstValue, Diagnostic> {
        let ConstExpr::Comprehension(name, lo, hi, inclusive, mods, value, span) = expr else {
            unreachable!()
        };
        let (start, end, ty) = self.range(lo, hi, *inclusive, *span)?;
        let sequence = mods.sequence(start, end, self.stride(mods, *span)?);
        if !(1..=1024).contains(&sequence.count) {
            return Err(invalid(*span, "invalid constant comprehension length"));
        }
        let mut out = Vec::new();
        for i in 0..sequence.count {
            self.step(*span)?;
            self.bind(name, self.cursor(ty, sequence.at(i)), false)?;
            let item = self.expr(value)?;
            self.locals.remove(&name.text);
            if leaves(&item).saturating_mul(sequence.count as usize) > 1024 {
                return Err(invalid(*span, "constant array exceeds 1024 scalar leaves"));
            }
            out.push(item);
        }
        checked_array(out, *span)
    }

    pub(crate) fn assign(
        &mut self,
        name: &Name,
        path: &[Access],
        op: Rule,
        expr: &ConstExpr,
    ) -> Result<(), Diagnostic> {
        let (mut root, mutable) = self
            .locals
            .get(&name.text)
            .cloned()
            .ok_or_else(|| invalid(name.span, "assignment requires a local"))?;
        if !mutable {
            return Err(invalid(
                name.span,
                "cannot assign to an immutable local or parameter",
            ));
        }
        let mut resolved = Vec::new();
        let mut old = root.clone();
        for access in path {
            match access {
                Access::Field(field) => {
                    old = crate::const_records::field(&old, field)?;
                    resolved.push((Some(field.clone()), 0));
                }
                Access::Index(expr, span) => {
                    let index =
                        usize::try_from(crate::const_fn_scalar::integer(&self.expr(expr)?, *span)?)
                            .map_err(|_| invalid(*span, "constant index out of bounds"))?;
                    old = crate::const_record_reads::elements(&old, *span)?
                        .get(index)
                        .cloned()
                        .ok_or_else(|| invalid(*span, "constant index out of bounds"))?;
                    resolved.push((None, index));
                }
            }
        }
        let value = self.expr(expr)?;
        let value = match op {
            Rule::AddAssign => {
                crate::const_fn_scalar::binary(Rule::Plus, old.clone(), value, name.span)?
            }
            Rule::SubtractAssign => {
                crate::const_fn_scalar::binary(Rule::Minus, old.clone(), value, name.span)?
            }
            Rule::XorAssign => {
                crate::const_fn_scalar::binary(Rule::Xor, old.clone(), value, name.span)?
            }
            _ => value,
        };
        let value = crate::const_fn_records::assign_value(&old, value, name.span)?;
        replace(&mut root, &resolved, value, name.span)?;
        self.locals.insert(name.text.clone(), (root, true));
        Ok(())
    }
}

pub(crate) fn replace(
    root: &mut ConstValue,
    path: &[(Option<Name>, usize)],
    value: ConstValue,
    span: Span,
) -> Result<(), Diagnostic> {
    let Some(((field, index), rest)) = path.split_first() else {
        *root = value;
        return Ok(());
    };
    if let Some(field) = field {
        let ConstValue::Record(_, fields) = root else {
            return Err(invalid(span, "expected constant record"));
        };
        let (_, target) = std::sync::Arc::make_mut(fields)
            .iter_mut()
            .find(|(n, _)| *n == field.text)
            .ok_or_else(|| invalid(span, "unknown constant field"))?;
        replace(target, rest, value, span)
    } else if let ConstValue::SymbolicArray(element, _) = root {
        replace(std::sync::Arc::make_mut(element), rest, value, span)
    } else {
        let mut values = crate::const_record_reads::elements(root, span)?;
        let target = values
            .get_mut(*index)
            .ok_or_else(|| invalid(span, "constant index out of bounds"))?;
        replace(target, rest, value, span)?;
        *root = crate::const_fn_records::assign_value(
            root,
            ConstValue::RecordArray(values.into()),
            span,
        )?;
        Ok(())
    }
}
