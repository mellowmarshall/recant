use crate::const_expr::{ConstExpr, ConstValue};
use crate::const_fn::invalid;
use crate::const_fn_check::{ExprType, Locals, expr};
use crate::const_fn_generic_types::Length;
use crate::strided_range::reads_local;
use crate::structs::StructLayout;
use crate::types::ScalarType;
use recant_ast::diag::Diagnostic;
use recant_ast::span::Span;
use std::collections::HashSet;

const NON_CONST_BOUND: &str = "comprehension bound must have a constant value";

pub(crate) enum RangeBound {
    Value(ConstValue),
    Deferred(Option<String>),
}

pub(crate) enum Resolved {
    Concrete(ConstExpr),
    Open(Option<String>),
}

pub(crate) struct Context<'a> {
    pub(crate) layout: &'a StructLayout,
    pub(crate) locals: &'a Locals,
    pub(crate) span: Span,
}

pub(crate) fn open_generic(layout: &StructLayout, name: &str) -> bool {
    matches!(
        layout.generic_consts.get(name),
        Some(Length::Symbolic(_) | Length::Deferred)
    )
}

pub(crate) fn coerce_bound(
    value: ConstValue,
    ty: &ExprType,
    span: Span,
) -> Result<ConstValue, Diagnostic> {
    if let ExprType::Scalar(scalar) = ty {
        crate::const_fn_scalar::coerce_range_bound(*scalar, value, span)
    } else {
        Ok(value)
    }
}

pub(crate) fn range_bound(
    value: &ConstExpr,
    ty: &ExprType,
    layout: &StructLayout,
    locals: &Locals,
    span: Span,
) -> Result<RangeBound, Diagnostic> {
    let ctx = Context {
        layout,
        locals,
        span,
    };
    match ctx.resolve(value, &HashSet::new(), 0)? {
        Resolved::Open(symbolic) => Ok(RangeBound::Deferred(symbolic)),
        Resolved::Concrete(rewritten) => {
            let Some(found) = locals.eval_constant(&rewritten, layout)? else {
                return Err(invalid(span, NON_CONST_BOUND));
            };
            coerce_bound(found, ty, span).map(RangeBound::Value)
        }
    }
}

fn array_shape(ty: &ExprType) -> Option<Length> {
    match ty {
        ExprType::Aggregate(ConstValue::Array(_, _, dims)) => {
            dims.first().copied().map(Length::Known)
        }
        ExprType::Aggregate(ConstValue::RecordArray(items)) => {
            Some(Length::Known(items.len() as u32))
        }
        ExprType::Aggregate(ConstValue::SymbolicArray(_, Some(sym))) => {
            Some(Length::Symbolic(sym.clone()))
        }
        ExprType::Aggregate(ConstValue::SymbolicArray(_, None)) => Some(Length::Deferred),
        _ => None,
    }
}

fn length_resolved(length: Length, open: bool, method: bool) -> Resolved {
    match length {
        Length::Known(n) if !open => Resolved::Concrete(ConstExpr::Lit(if method {
            ConstValue::Scalar(ScalarType::U32, u64::from(n))
        } else {
            ConstValue::Word(n)
        })),
        Length::Known(_) | Length::Deferred => Resolved::Open(None),
        Length::Symbolic(sym) => Resolved::Open(Some(sym)),
    }
}

fn is_shape_method(method: &str) -> bool {
    crate::const_fn_array_combinators::is_combinator(method)
        || matches!(method, "reverse" | "sort" | "first" | "last")
}

pub(crate) fn finish(open: bool, value: ConstExpr) -> Resolved {
    if open {
        Resolved::Open(None)
    } else {
        Resolved::Concrete(value)
    }
}

impl Context<'_> {
    pub(crate) fn non_const(&self) -> Diagnostic {
        invalid(self.span, NON_CONST_BOUND)
    }

    pub(crate) fn unknown_name(&self, name: &str, bound: &HashSet<String>) -> bool {
        !bound.contains(name) && self.locals.is_unknown_local(name, self.layout)
    }

    fn open_name(&self, name: &str, bound: &HashSet<String>) -> bool {
        !bound.contains(name) && open_generic(self.layout, name)
    }

    fn depth_check(&self, depth: usize) -> Result<usize, Diagnostic> {
        if depth >= crate::engine::MAX_DEPTH {
            Err(invalid(
                self.span,
                "MAX_DEPTH exceeded in constant expression",
            ))
        } else {
            Ok(depth + 1)
        }
    }

    pub(crate) fn resolve_item(
        &self,
        value: &ConstExpr,
        bound: &HashSet<String>,
        depth: usize,
        open: &mut bool,
    ) -> Result<ConstExpr, Diagnostic> {
        match self.resolve(value, bound, depth)? {
            Resolved::Concrete(e) => Ok(e),
            Resolved::Open(_) => {
                *open = true;
                Ok(value.clone())
            }
        }
    }

    fn check_shape_target(
        &self,
        target: &ConstExpr,
        bound: &HashSet<String>,
        depth: usize,
    ) -> Result<bool, Diagnostic> {
        let next = self.depth_check(depth)?;
        if !reads_local(target, &|n| self.unknown_name(n, bound)) {
            return Ok(reads_local(target, &|n| self.open_name(n, bound)));
        }
        match target {
            ConstExpr::Name(name) => match self.locals.get(&name.text) {
                Some((ExprType::Aggregate(_), _)) => Ok(false),
                _ => Err(self.non_const()),
            },
            ConstExpr::Field(base, _) | ConstExpr::Typed(_, base, _) => {
                self.check_shape_target(base, bound, next)
            }
            ConstExpr::ByteIndex(array, index, idx_span) => {
                let mut open = self.check_shape_target(array, bound, next)?;
                match self.resolve(index, bound, next)? {
                    Resolved::Concrete(rewritten) => {
                        let arr_ty = expr(array, self.layout, self.locals, next)?;
                        let len = match array_shape(&arr_ty) {
                            Some(Length::Known(n)) => Some(n as usize),
                            _ => None,
                        };
                        crate::const_fn_array_check::index(
                            &rewritten,
                            len,
                            self.layout,
                            self.locals,
                            *idx_span,
                        )?;
                    }
                    Resolved::Open(_) => open = true,
                }
                Ok(open)
            }
            ConstExpr::Call(name, const_args, args)
                if name.text.starts_with('.')
                    && !args.is_empty()
                    && is_shape_method(name.text.trim_start_matches('.')) =>
            {
                let mut open = false;
                for arg in args {
                    if array_shape(&expr(arg, self.layout, self.locals, next)?).is_none() {
                        return Err(self.non_const());
                    }
                    open |= self.check_shape_target(arg, bound, next)?;
                }
                for carg in const_args.iter().flatten() {
                    if !carg.is_hole(self.layout, |n| self.locals.contains_key(n))
                        && matches!(self.resolve(&carg.expr, bound, next)?, Resolved::Open(_))
                    {
                        open = true;
                    }
                }
                Ok(open)
            }
            _ => Err(self.non_const()),
        }
    }

    fn resolve_target_length(
        &self,
        original: &ConstExpr,
        target: &ConstExpr,
        method: bool,
        bound: &HashSet<String>,
        depth: usize,
    ) -> Result<Resolved, Diagnostic> {
        let next = self.depth_check(depth)?;
        if !reads_local(target, &|n| self.unknown_name(n, bound)) {
            if !reads_local(target, &|n| self.open_name(n, bound)) {
                return Ok(Resolved::Concrete(original.clone()));
            }
            let target_ty = expr(target, self.layout, self.locals, next)?;
            return Ok(match array_shape(&target_ty) {
                Some(Length::Symbolic(sym)) => Resolved::Open(Some(sym)),
                _ => Resolved::Open(None),
            });
        }
        let open = self.check_shape_target(target, bound, next)?;
        let target_ty = expr(target, self.layout, self.locals, next)?;
        let Some(length) = array_shape(&target_ty) else {
            return Err(self.non_const());
        };
        Ok(length_resolved(length, open, method))
    }

    fn resolve_array_length(
        &self,
        path: &[recant_ast::ast::Name],
        indices: &[ConstExpr],
        expr_span: Span,
        bound: &HashSet<String>,
        depth: usize,
    ) -> Result<Resolved, Diagnostic> {
        let next = self.depth_check(depth)?;
        let mut open_index = false;
        let rewritten_indices = indices
            .iter()
            .map(|i| self.resolve_item(i, bound, next, &mut open_index))
            .collect::<Result<Vec<_>, _>>()?;
        if !bound.contains(&path[0].text) && self.locals.contains_key(&path[0].text) {
            if !bound.is_empty()
                && rewritten_indices
                    .iter()
                    .any(|e| reads_local(e, &|n| bound.contains(n)))
            {
                if self.locals.is_unknown_local(&path[0].text, self.layout) {
                    return Err(self.non_const());
                }
            } else {
                let mut target = ConstExpr::Name(path[0].clone());
                for field in &path[1..] {
                    target = ConstExpr::Field(Box::new(target), field.clone());
                }
                for index in &rewritten_indices {
                    target =
                        ConstExpr::ByteIndex(Box::new(target), Box::new(index.clone()), expr_span);
                }
                let target_ty = expr(&target, self.layout, self.locals, next)?;
                if let Some(length) = array_shape(&target_ty) {
                    return Ok(length_resolved(length, open_index, false));
                }
                if self.locals.is_unknown_local(&path[0].text, self.layout) {
                    return Err(self.non_const());
                }
            }
        }
        Ok(finish(
            open_index,
            ConstExpr::ArrayLength(path.to_vec(), rewritten_indices, expr_span),
        ))
    }

    pub(crate) fn resolve(
        &self,
        value: &ConstExpr,
        bound: &HashSet<String>,
        depth: usize,
    ) -> Result<Resolved, Diagnostic> {
        let next = self.depth_check(depth)?;
        let mut open = false;
        match value {
            ConstExpr::Lit(_) | ConstExpr::Variant(..) => Ok(Resolved::Concrete(value.clone())),
            ConstExpr::NotConst(span, what) => {
                Err(invalid(*span, format!("{what} is not constant")))
            }
            ConstExpr::Name(name) | ConstExpr::Boolean(name, _) => {
                if self.unknown_name(&name.text, bound) {
                    Err(self.non_const())
                } else if self.open_name(&name.text, bound) {
                    Ok(Resolved::Open(None))
                } else {
                    Ok(Resolved::Concrete(value.clone()))
                }
            }
            ConstExpr::ArrayLength(path, indices, expr_span) => {
                self.resolve_array_length(path, indices, *expr_span, bound, next)
            }
            ConstExpr::ByteLength(inner, _)
                if bound.is_empty() || !reads_local(inner, &|n| bound.contains(n)) =>
            {
                self.resolve_target_length(value, inner, false, bound, next)
            }
            ConstExpr::ByteLength(inner, expr_span) => {
                let e = self.resolve_item(inner, bound, next, &mut open)?;
                Ok(finish(open, ConstExpr::ByteLength(Box::new(e), *expr_span)))
            }
            ConstExpr::Call(name, None, args)
                if name.text == ".len"
                    && args.len() == 1
                    && (bound.is_empty() || !reads_local(&args[0], &|n| bound.contains(n))) =>
            {
                let recv_ty = expr(&args[0], self.layout, self.locals, next)?;
                if array_shape(&recv_ty).is_some() {
                    self.resolve_target_length(value, &args[0], true, bound, next)
                } else {
                    self.resolve_call(name, None, args, bound, next)
                }
            }
            ConstExpr::Call(name, const_args, args) => {
                self.resolve_call(name, const_args.as_deref(), args, bound, next)
            }
            ConstExpr::Unary(op, op_span, inner) => {
                let e = self.resolve_item(inner, bound, next, &mut open)?;
                Ok(finish(open, ConstExpr::Unary(*op, *op_span, Box::new(e))))
            }
            ConstExpr::Bin(op, op_span, a, b) => {
                let a = self.resolve_item(a, bound, next, &mut open)?;
                let b = self.resolve_item(b, bound, next, &mut open)?;
                Ok(finish(
                    open,
                    ConstExpr::Bin(*op, *op_span, Box::new(a), Box::new(b)),
                ))
            }
            ConstExpr::Cast(ty, inner, cast_span) => {
                let e = self.resolve_item(inner, bound, next, &mut open)?;
                Ok(finish(open, ConstExpr::Cast(*ty, Box::new(e), *cast_span)))
            }
            ConstExpr::Typed(alias, inner, typed_span) => {
                let e = self.resolve_item(inner, bound, next, &mut open)?;
                Ok(finish(
                    open,
                    ConstExpr::Typed(alias.clone(), Box::new(e), *typed_span),
                ))
            }
            ConstExpr::Field(base, field) => {
                let e = self.resolve_item(base, bound, next, &mut open)?;
                Ok(finish(open, ConstExpr::Field(Box::new(e), field.clone())))
            }
            ConstExpr::ByteIndex(array, index, idx_span) => {
                let a = self.resolve_item(array, bound, next, &mut open)?;
                let b = self.resolve_item(index, bound, next, &mut open)?;
                Ok(finish(
                    open,
                    ConstExpr::ByteIndex(Box::new(a), Box::new(b), *idx_span),
                ))
            }
            ConstExpr::Array(values, repeat, arr_span) => {
                let out = values
                    .iter()
                    .map(|v| self.resolve_item(v, bound, next, &mut open))
                    .collect::<Result<Vec<_>, _>>()?;
                let repeat = repeat
                    .as_deref()
                    .map(|r| self.resolve_item(r, bound, next, &mut open).map(Box::new))
                    .transpose()?;
                Ok(finish(open, ConstExpr::Array(out, repeat, *arr_span)))
            }
            ConstExpr::Record(owner, fields, base, rec_span) => {
                let out = fields
                    .iter()
                    .map(|(n, f)| {
                        self.resolve_item(f, bound, next, &mut open)
                            .map(|e| (n.clone(), e))
                    })
                    .collect::<Result<Vec<_>, _>>()?;
                let base = base
                    .as_deref()
                    .map(|b| self.resolve_item(b, bound, next, &mut open).map(Box::new))
                    .transpose()?;
                Ok(finish(
                    open,
                    ConstExpr::Record(owner.clone(), out, base, *rec_span),
                ))
            }
            ConstExpr::Branch(branch) => self.resolve_branch(branch, bound, next),
            ConstExpr::Comprehension(iteration, body) => {
                let it = self.resolve_iteration(iteration, bound, next, &mut open)?;
                let mut inner = bound.clone();
                let _ = iteration.pattern.names(&mut |name| {
                    inner.insert(name.text.clone());
                    Ok(())
                });
                let body = self.resolve_item(body, &inner, next, &mut open)?;
                Ok(finish(
                    open,
                    ConstExpr::Comprehension(Box::new(it), Box::new(body)),
                ))
            }
        }
    }
}
