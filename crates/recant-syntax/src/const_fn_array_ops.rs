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
        if node.rule == Rule::ConstReceiver {
            let (head, steps) = node.kids.split_first().ok_or_else(|| self.odd(node))?;
            let mut path = Vec::new();
            for step in steps {
                self.const_assignment_step(step, &mut path)?;
            }
            return Ok((self.name(head)?, path));
        }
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
                self.const_assignment_step(child, &mut path)?;
            }
        }
        Ok((root, path))
    }

    fn const_assignment_step(&self, step: &Cst, path: &mut Vec<Access>) -> Result<(), Diagnostic> {
        match step.rule {
            Rule::Expression => path.push(Access::Index(self.const_expr(step)?, self.span(step))),
            Rule::Identifier => path.push(Access::Field(self.name(step)?)),
            Rule::TupleIndex => path.push(Access::Field(Name {
                text: self.toks[step.start].text.clone(),
                span: self.span(step),
            })),
            _ => {}
        }
        Ok(())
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
        ConstValue::SymbolicArray(element, _) => leaves(element),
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

fn byte_row(value: &ConstValue) -> Option<usize> {
    match value {
        ConstValue::Bytes(bytes) => Some(bytes.len()),
        other => crate::const_fn_records::byte_items(other).map(|items| items.len()),
    }
}

pub(crate) fn byte_rows(values: &[ConstValue], span: Span) -> Result<(), Diagnostic> {
    if !values.iter().any(|v| matches!(v, ConstValue::Bytes(_))) {
        return Ok(());
    }
    let mut lengths = values.iter().filter_map(byte_row);
    let first = lengths.next();
    if lengths.any(|length| Some(length) != first) {
        return Err(invalid(span, "constant array length mismatch"));
    }
    Ok(())
}

fn keeps_byte_rows(old: &ConstValue, new: &ConstValue, span: Span) -> Result<(), Diagnostic> {
    match (old, new) {
        (ConstValue::Record(_, fields), ConstValue::Record(_, values)) => {
            for (name, old) in fields.iter() {
                if let Some((_, new)) = values.iter().find(|(n, _)| n == name) {
                    keeps_byte_rows(old, new, span)?;
                }
            }
            Ok(())
        }
        (ConstValue::RecordArray(rows), ConstValue::RecordArray(_) | ConstValue::Array(..)) => {
            let values = crate::const_record_reads::elements(new, span)?;
            for (old, new) in rows.iter().zip(&values) {
                let ConstValue::Bytes(bytes) = old else {
                    keeps_byte_rows(old, new, span)?;
                    continue;
                };
                match byte_row(new) {
                    None => return Err(invalid(span, "constant structural type mismatch")),
                    Some(length) if length != bytes.len() => {
                        return Err(invalid(span, "constant array length mismatch"));
                    }
                    Some(_) => {}
                }
            }
            Ok(())
        }
        _ => Ok(()),
    }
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
        byte_rows(&out, span)?;
        checked_array(out, span)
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
        let before = root.clone();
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
        let value = match crate::const_assignment_ops::binary(op) {
            Some(op) => crate::const_fn_scalar::binary(op, old.clone(), value, name.span)?,
            None => value,
        };
        let value = crate::const_fn_records::assign_value(&old, value, name.span)?;
        replace(&mut root, &resolved, value, name.span)?;
        keeps_byte_rows(&before, &root, name.span)?;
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
