use crate::const_expr::ConstValue;
use crate::engine::Cst;
use crate::params::RawStmt;
use crate::read::Reader;
use crate::read_expr::Value;
use crate::scoped::desugar;
use crate::types::ScalarType;
use crate::wide64::lit;
use recant_ast::ast::{MemOp, UpdateOp};
use recant_ast::diag::{Code, Diagnostic};
use recant_ast::span::Span;

impl Reader<'_> {
    pub(crate) fn const_record_update(
        &self,
        target: &Cst,
        rhs: &Cst,
        op: UpdateOp,
        span: Span,
    ) -> Result<Option<Vec<RawStmt>>, Diagnostic> {
        let Some(selection) = self.const_record_selection(rhs)? else {
            return Ok(None);
        };
        if let ConstValue::Scalar(ty, _) = &selection.values[0] {
            let words = selection
                .values
                .iter()
                .map(|v| match v {
                    ConstValue::Scalar(_, b) => *b,
                    _ => unreachable!(),
                })
                .collect::<Vec<_>>();
            let value = self.const_lookup(*ty, &words, selection.index, span)?;
            let (target, target_ty) = self.write_place(target)?;
            let target_ty = target_ty.unwrap_or_default();
            crate::typecheck_stmt::check_update(
                op,
                target_ty,
                value.ty,
                span,
                &mut self.locals.borrow_mut().errors,
            );
            let words = self.locals.borrow().callable_words(&target, target_ty);
            return update(op, &words, value, span).map(Some);
        }
        let target = self
            .whole_composite(target)?
            .ok_or_else(|| mismatch(span))?;
        target.check_constant(&selection.values[0], span)?;
        if !matches!(op, UpdateOp::Add | UpdateOp::Sub | UpdateOp::Xor)
            || op != UpdateOp::Xor && target.leaves.iter().any(|l| l.ty == ScalarType::Bool)
        {
            return Err(mismatch(span));
        }
        let mut alternatives = Vec::new();
        for value in &selection.values {
            let mut leaves = Vec::new();
            flatten(value, &mut leaves);
            alternatives.push(leaves);
        }
        if alternatives
            .iter()
            .any(|leaves| leaves.len() != target.leaves.len())
        {
            return Err(mismatch(span));
        }
        let mut out = Vec::new();
        for (i, leaf) in target.leaves.iter().enumerate() {
            let len = leaf.len.unwrap_or(1) as usize;
            if alternatives
                .iter()
                .any(|a| a[i].0 != leaf.ty || a[i].1.len() != len)
            {
                return Err(mismatch(span));
            }
            for k in 0..len {
                let values = alternatives.iter().map(|a| a[i].1[k]).collect::<Vec<_>>();
                let value = self.const_lookup(leaf.ty, &values, selection.index.clone(), span)?;
                if leaf.len.is_some() {
                    let words = self.bulk_scratch(leaf, span);
                    let exchange = crate::bulk_ops::access(
                        MemOp::Exch,
                        &words,
                        leaf,
                        lit(k as u32, span),
                        span,
                    )?;
                    out.extend(words.iter().map(|w| desugar::zero(w, span)));
                    out.extend(exchange.clone());
                    out.extend(update(op, &words, value, span)?);
                    out.extend(exchange);
                    out.extend(words.iter().map(|w| desugar::zero(w, span)));
                } else {
                    out.extend(update(op, &leaf.words, value, span)?);
                }
            }
        }
        Ok(Some(out))
    }
}

fn flatten(value: &ConstValue, out: &mut Vec<(ScalarType, Vec<u64>)>) {
    match value {
        ConstValue::Scalar(ty, bits) => out.push((*ty, vec![*bits])),
        ConstValue::Array(ty, words, _) => out.push((*ty, words.to_vec())),
        ConstValue::Record(_, fields) => {
            for (_, value) in fields.iter() {
                flatten(value, out);
            }
        }
        ConstValue::RecordArray(values) => {
            let mut columns: Vec<(ScalarType, Vec<u64>)> = Vec::new();
            for value in values.iter() {
                let mut row = Vec::new();
                flatten(value, &mut row);
                if columns.is_empty() {
                    columns = row;
                } else {
                    for (column, (_, words)) in columns.iter_mut().zip(row) {
                        column.1.extend(words);
                    }
                }
            }
            out.extend(columns);
        }
        _ => {}
    }
}

fn update(
    op: UpdateOp,
    target: &[recant_ast::ast::Name],
    value: Value,
    span: Span,
) -> Result<Vec<RawStmt>, Diagnostic> {
    if let [lo, hi] = target {
        crate::wide_stmt::update_pair(op, [lo.clone(), hi.clone()], value.pair(), span)
    } else if value.hi.is_none() {
        Ok(vec![desugar::update(op, &target[0], value.lo, span)])
    } else {
        Err(mismatch(span))
    }
}

fn mismatch(span: Span) -> Diagnostic {
    Diagnostic::new(
        Code::TypeMismatch,
        span,
        "constant bulk update requires an exact matching composite type; bool leaves require XOR",
    )
}
