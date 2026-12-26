use crate::engine::Cst;
use crate::grammar::Rule;
use crate::read::{Reader, kids};
use crate::scoped::desugar;
use crate::structs::{ConstWord, FieldKind, StructLayout};
use crate::types::ScalarType;
use recant_ast::ast::{BinOp, Expr};
use recant_ast::diag::{Code, Diagnostic};

pub(crate) fn dimensions(
    size: &ConstWord,
    layout: &StructLayout,
    errors: &mut Vec<Diagnostic>,
) -> Option<Vec<u32>> {
    let axes = match size {
        ConstWord::Axes(axes, _) => axes.as_slice(),
        _ => std::slice::from_ref(size),
    };
    let mut product = 1u32;
    let mut dims = Vec::new();
    for axis in axes {
        let len = crate::structs::resolve_const(axis, layout, errors)?;
        let Some(next) = product.checked_mul(len).filter(|_| len > 0) else {
            errors.push(Diagnostic::new(
                Code::ArraySize,
                axis.span(),
                "array axes must be positive and their product must fit in 32 bits",
            ));
            return None;
        };
        product = next;
        dims.push(len);
    }
    Some(dims)
}

impl Reader<'_> {
    pub(crate) fn array_type(&self, node: &Cst) -> Result<(ScalarType, ConstWord), Diagnostic> {
        let mut node = node;
        let span = self.span(node);
        let mut axes = Vec::new();
        loop {
            let Some(size) = kids(node, Rule::ConstWord).first().copied() else {
                return Err(self.odd(node));
            };
            axes.push(self.const_word(size)?);
            if let Some(inner) = kids(node, Rule::ModernArrayType).first().copied() {
                node = inner;
            } else {
                break;
            }
        }
        let Some(ty) = self.scalar_type(node)?.or_else(|| {
            (axes.len() == 1 && kids(node, Rule::ModernNamedType).is_empty())
                .then_some(ScalarType::Word)
        }) else {
            return Err(Diagnostic::new(
                Code::TypeMismatch,
                span,
                "multi-dimensional arrays require scalar elements",
            ));
        };
        let size = if axes.len() == 1 {
            axes.remove(0)
        } else {
            ConstWord::Axes(axes, span)
        };
        Ok((ty, size))
    }

    pub(crate) fn indexed_length(
        &self,
        node: &Cst,
        dims: &[u32],
        depth: usize,
    ) -> Result<crate::const_expr::ConstExpr, Diagnostic> {
        let span = self.span(node);
        let Some(len) = dims.get(depth) else {
            return Err(Diagnostic::new(
                Code::ArrayKind,
                span,
                "len requires an array, not a scalar",
            ));
        };
        for (index, bound) in kids(node, Rule::Expression).into_iter().zip(dims) {
            let (expr, ty, taint) = self.expr_typed(index)?;
            let mut locals = self.locals.borrow_mut();
            crate::typecheck_stmt::check_array_index(ty, expr.span, &mut locals.errors);
            locals.secret_address(&taint, "an indexed array length");
            if crate::const_array_loops::constant(&expr).is_none_or(|i| i >= *bound) {
                self.record_bounds_trap(span);
                self.array_reads.borrow_mut().push(desugar::assert(
                    crate::wide64::bin(BinOp::Lt, expr, crate::wide64::lit(*bound, span), span),
                    span,
                ));
            }
        }
        Ok(crate::const_expr::ConstExpr::Lit(
            crate::const_expr::ConstValue::Word(*len),
        ))
    }

    pub(crate) fn axis_index(&self, node: &Cst, dims: &[u32]) -> Result<Expr, Diagnostic> {
        let indices = kids(node, Rule::Expression);
        let span = self.span(node);
        if indices.len() != dims.len() {
            return Err(Diagnostic::new(
                Code::ArrayKind,
                span,
                format!(
                    "array requires {} indices, found {}",
                    dims.len(),
                    indices.len()
                ),
            ));
        }
        let mut flat = crate::wide64::lit(0, span);
        for (axis, (index, len)) in indices.iter().zip(dims).enumerate() {
            let (expr, ty, taint) = self.expr_typed(index)?;
            let constant_table = self.is_const_array_index(node);
            {
                let mut locals = self.locals.borrow_mut();
                crate::typecheck_stmt::check_array_index(ty, expr.span, &mut locals.errors);
                if constant_table || dims.len() > 1 {
                    locals.secret_control(&taint, "a constant table lookup");
                } else {
                    locals.secret_address(&taint, "an array element");
                }
            }
            if constant_table
                && crate::const_array_loops::constant(&expr).is_some_and(|i| i >= *len)
            {
                return Err(Diagnostic::new(
                    Code::ArraySize,
                    expr.span,
                    "constant array index is out of bounds",
                ));
            }
            if dims.len() > 1 {
                if crate::const_array_loops::constant(&expr).is_none_or(|i| i >= *len) {
                    self.record_bounds_trap(span);
                }
                self.array_reads.borrow_mut().push(desugar::assert(
                    crate::wide64::bin(
                        BinOp::Lt,
                        expr.clone(),
                        crate::wide64::lit(*len, span),
                        span,
                    ),
                    span,
                ));
            }
            flat = if axis == 0 {
                expr
            } else {
                crate::wide64::bin(
                    BinOp::Add,
                    crate::wide64::bin(BinOp::Mul, flat, crate::wide64::lit(*len, span), span),
                    expr,
                    span,
                )
            };
        }
        Ok(flat)
    }
}

impl crate::scoped::Locals {
    pub(crate) fn shape(&self, name: &str, len: u32) -> Vec<u32> {
        if let Some(dims) = self
            .param_dims
            .get(name)
            .or_else(|| self.structs.array_dims.get(name))
        {
            return if dims.is_empty() {
                vec![len]
            } else {
                dims.clone()
            };
        }
        if let Some((root, path)) = name.split_once('.')
            && let Some(ty) = self.struct_params.get(root)
        {
            let mut ty = ty.as_str();
            for part in path.split('.') {
                let Some(field) = self
                    .structs
                    .types
                    .get(ty)
                    .and_then(|d| d.fields.iter().find(|f| f.name == part))
                else {
                    break;
                };
                match &field.kind {
                    FieldKind::Array { dims, .. } => return dims.clone(),
                    FieldKind::Struct { type_name } => ty = type_name,
                    _ => break,
                }
            }
        }
        vec![len]
    }
}
