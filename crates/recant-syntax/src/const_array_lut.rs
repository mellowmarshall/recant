use crate::arrays::ArrayAccessKind;
use crate::const_expr::ConstValue;
use crate::engine::Cst;
use crate::grammar::Rule;
use crate::params::{RawStmt, VarKind};
use crate::read::{Reader, kids};
use crate::read_expr::Value;
use crate::scoped::desugar;
use crate::types::{ExprType, ScalarType};
use crate::wide64::{bin, lit, var};
use recant_ast::ast::{BinOp, Expr, MemOp, Name, UpdateOp};
use recant_ast::diag::{Code, Diagnostic};
use recant_ast::span::Span;
use std::sync::Arc;

pub(crate) fn scalar(ty: ScalarType, value: u64, span: Span) -> Value {
    if ty.is_wide() {
        Value::wide(crate::wide64::literal(value, span), ty, None, false)
    } else {
        Value::word(lit(value as u32, span), ExprType::Known(ty), None)
    }
}

impl Reader<'_> {
    fn const_array(&self, node: &Cst) -> Option<(ScalarType, Arc<[u64]>, Vec<u32>)> {
        if node.rule == Rule::VariantTag {
            let (owner, member) = self.variant_tag(node).ok()?;
            let key = format!(
                "{}::{}",
                owner.text.trim_start_matches("enum "),
                member.text
            );
            return match self.locals.borrow().structs.consts.get(&key)? {
                ConstValue::Array(ty, values, dims) => {
                    Some((*ty, Arc::clone(values), dims.clone()))
                }
                _ => None,
            };
        }
        if node.rule == Rule::Place {
            let path = self.place(node).ok()?;
            let [name] = path.as_slice() else {
                return None;
            };
            return match self.locals.borrow().structs.consts.get(&name.text)? {
                ConstValue::Array(ty, values, dims) => {
                    Some((*ty, Arc::clone(values), dims.clone()))
                }
                _ => None,
            };
        }
        match node.kids.as_slice() {
            [child] => self.const_array(child),
            _ => None,
        }
    }

    pub(crate) fn is_const_array_index(&self, el: &Cst) -> bool {
        kids(el, Rule::Place)
            .first()
            .is_some_and(|p| self.const_array(p).is_some())
    }

    pub(crate) fn const_array_value(&self, el: &Cst) -> Result<Option<Value>, Diagnostic> {
        let [place] = kids(el, Rule::Place)[..] else {
            return Ok(None);
        };
        let Some((ty, values, dims)) = self.const_array(place) else {
            return Ok(None);
        };
        let span = self.span(el);
        if !kids(el, Rule::Identifier).is_empty() {
            return Err(Diagnostic::new(
                Code::StructKind,
                span,
                format!(
                    "constant array elements have scalar type `{}` and have no fields",
                    ty.name()
                ),
            ));
        }
        let constant = self
            .named_byte_index(el, false)?
            .and_then(|e| e.eval(&self.locals.borrow().structs, &mut Vec::new()));
        let index = self.axis_index(el, &dims)?;
        if let Some(ConstValue::Scalar(_, value)) = constant {
            return Ok(Some(scalar(ty, value, span)));
        }
        if let Some(i) = crate::const_array_loops::constant(&index) {
            let Some(value) = values.get(i as usize) else {
                return Err(Diagnostic::new(
                    Code::ArraySize,
                    span,
                    "constant array index is out of bounds",
                ));
            };
            return Ok(Some(scalar(ty, *value, span)));
        }
        self.const_lookup(ty, &values, index, span).map(Some)
    }

    pub(crate) fn const_lookup(
        &self,
        ty: ScalarType,
        values: &[u64],
        index: Expr,
        span: Span,
    ) -> Result<Value, Diagnostic> {
        if let Some(i) = crate::const_array_loops::constant(&index) {
            return values
                .get(i as usize)
                .map(|v| scalar(ty, *v, span))
                .ok_or_else(|| crate::const_fn::invalid(span, "constant index out of bounds"));
        }
        let mut locals = self.locals.borrow_mut();
        let words: Vec<_> = (0..ty.words())
            .map(|_| locals.fresh_temp("$const_read", span))
            .collect();
        self.record_bounds_trap(span);
        let mut setup = vec![desugar::assert(
            bin(
                BinOp::Lt,
                index.clone(),
                lit(values.len() as u32, span),
                span,
            ),
            span,
        )];
        setup.extend(dispatch(values, 0, &index, &words, span));
        self.array_reads.borrow_mut().extend(setup);
        Ok(if ty.is_wide() {
            Value::wide([var(&words[0]), var(&words[1])], ty, None, false)
        } else {
            Value::word(var(&words[0]), ExprType::Known(ty), None)
        })
    }

    pub(crate) fn const_array_xor(
        &self,
        dest: &Cst,
        el: &Cst,
        span: Span,
    ) -> Result<Option<Vec<RawStmt>>, Diagnostic> {
        let Some(value) = self.const_array_value(el)? else {
            return Ok(None);
        };
        let (target, ty) = self.write_place(dest)?;
        let ty = ty.unwrap_or_default();
        if ty.is_wide() {
            let pair = self.locals.borrow().wide_words(&target);
            return crate::wide_stmt::update_pair(
                UpdateOp::Xor,
                pair,
                crate::wide_expr::assign(value, ty, span)?,
                span,
            )
            .map(Some);
        }
        if value.hi.is_some() {
            return Err(Diagnostic::new(
                Code::TypeMismatch,
                span,
                "expected a 32-bit table element",
            ));
        }
        crate::typecheck_stmt::check_update(
            UpdateOp::Xor,
            ty,
            value.ty,
            span,
            &mut self.locals.borrow_mut().errors,
        );
        Ok(Some(vec![desugar::update(
            UpdateOp::Xor,
            &target,
            value.lo,
            span,
        )]))
    }

    pub(crate) fn const_array_update(
        &self,
        place: &Cst,
        rhs: &Cst,
        op: UpdateOp,
        span: Span,
    ) -> Result<Option<Vec<RawStmt>>, Diagnostic> {
        let Some((ty, values, dims)) = self.const_array(rhs) else {
            return Ok(None);
        };
        if !matches!(op, UpdateOp::Add | UpdateOp::Sub | UpdateOp::Xor) {
            return Err(Diagnostic::new(
                Code::TypeMismatch,
                span,
                "const array updates support +=, -=, and ^=",
            ));
        }
        let mut locals = self.locals.borrow_mut();
        let array = locals.arg_place(self.place(place)?);
        let (len, elem_ty) = match array.kind {
            VarKind::GlobalArray(len, ty) | VarKind::ArrayParam(len, ty) => (len, ty),
            _ => {
                return Err(Diagnostic::new(
                    Code::TypeMismatch,
                    span,
                    "const array requires an array destination",
                ));
            }
        };
        if len as usize != values.len() || dims != array.dims {
            return Err(Diagnostic::new(
                Code::ArraySize,
                span,
                "const array length differs from destination",
            ));
        }
        if ty != elem_ty {
            return Err(Diagnostic::new(
                Code::TypeMismatch,
                span,
                "const array element type differs from destination",
            ));
        }
        crate::typecheck_stmt::check_update(op, ty, ExprType::Known(ty), span, &mut locals.errors);
        let mut out = Vec::new();
        for (i, value) in values.iter().enumerate() {
            let index = lit(i as u32, span);
            if ty.is_wide() {
                let pair = [
                    locals.fresh_temp("$arr_lo", span),
                    locals.fresh_temp("$arr_hi", span),
                ];
                let exchange = crate::wide_stmt::mem_pair(
                    MemOp::Exch,
                    pair.clone(),
                    array.name.clone(),
                    index,
                    span,
                )?;
                out.extend(pair.iter().map(|n| desugar::zero(n, span)));
                out.extend(exchange.clone());
                out.extend(crate::wide_stmt::update_pair(
                    op,
                    pair.clone(),
                    crate::wide64::literal(*value, span),
                    span,
                )?);
                out.extend(exchange);
                out.extend(pair.iter().map(|n| desugar::zero(n, span)));
            } else {
                out.push(RawStmt::ArrayAccess {
                    kind: ArrayAccessKind::Update {
                        op,
                        slot: locals.fresh_temp("$arr", span),
                        rhs: lit(*value as u32, span),
                    },
                    array: array.name.clone(),
                    index,
                    inverted: false,
                    span,
                });
            }
        }
        Ok(Some(out))
    }
}

fn dispatch(values: &[u64], offset: u32, index: &Expr, words: &[Name], span: Span) -> Vec<RawStmt> {
    if let [value] = values {
        return words
            .iter()
            .enumerate()
            .map(|(lane, word)| {
                desugar::update(
                    UpdateOp::Xor,
                    word,
                    lit((value >> (lane * 32)) as u32, span),
                    span,
                )
            })
            .collect();
    }
    let mid = values.len() / 2;
    let condition = bin(
        BinOp::Lt,
        index.clone(),
        lit(offset + mid as u32, span),
        span,
    );
    vec![RawStmt::If {
        for_bounds: false,
        c: condition.clone(),
        t: dispatch(&values[..mid], offset, index, words, span),
        f: dispatch(&values[mid..], offset + mid as u32, index, words, span),
        d: Some(condition),
        fi_span: span,
        span,
    }]
}

pub(crate) fn dependencies(setup: &[RawStmt], reads: &mut std::collections::HashSet<String>) {
    for stmt in setup {
        match stmt {
            RawStmt::If { c, t, f, d, .. } => {
                crate::for_loops::expr_reads(c, reads);
                if let Some(d) = d {
                    crate::for_loops::expr_reads(d, reads);
                }
                dependencies(t, reads);
                dependencies(f, reads);
            }
            RawStmt::ArrayAccess { array, index, .. } => {
                reads.insert(array.text.clone());
                crate::for_loops::expr_reads(index, reads);
            }
            _ => {}
        }
    }
}
