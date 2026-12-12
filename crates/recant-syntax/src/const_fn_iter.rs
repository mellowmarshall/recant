use crate::const_expr::{ConstExpr, ConstValue};
use crate::const_fn::{Statement, invalid};
use crate::const_fn_array_ops::{checked_array, leaves};
use crate::const_fn_bindings::merge_locals;
use crate::const_fn_check::{ExprType, Locals, block, expr, value_type};
use crate::const_fn_eval::{Control, Evaluator};
use crate::const_fn_generic_types::Length;
use crate::const_fn_pattern::Pattern;
use crate::const_fn_records::placeholder;
use crate::const_fn_types::{range_type, require_scalar};
use crate::const_record_reads::elements;
use crate::engine::Cst;
use crate::grammar::Rule;
use crate::read::{Reader, kids};
use crate::strided_range::{Modifiers, Sequence, reads_local};
use crate::structs::StructLayout;
use crate::types::ScalarType;
use recant_ast::diag::Diagnostic;
use recant_ast::span::Span;
use std::collections::HashSet;

const NOT_ITERABLE: &str = "iteration requires a constant array or byte string";
const ELEMENT_COUNT: &str = "constant comprehension requires 1..=1024 elements";

#[derive(Clone, Debug)]
pub(crate) enum Source {
    Range(ConstExpr, ConstExpr, bool),
    Values(ConstExpr),
}

#[derive(Clone, Debug)]
pub(crate) struct Iteration {
    pub(crate) pattern: Pattern,
    pub(crate) source: Source,
    pub(crate) mods: Modifiers,
    pub(crate) span: Span,
}

enum Extent {
    Count(i128),
    Symbolic(Option<String>),
    Unknown,
}

impl Iteration {
    pub(crate) fn any(&self, test: &impl Fn(&ConstExpr) -> bool) -> bool {
        self.mods.stride.as_deref().is_some_and(test)
            || match &self.source {
                Source::Range(lo, hi, _) => test(lo) || test(hi),
                Source::Values(values) => test(values),
            }
    }
}

impl Reader<'_> {
    pub(crate) fn const_iteration(
        &self,
        node: &Cst,
        comprehension: Option<Span>,
    ) -> Result<Iteration, Diagnostic> {
        let pattern = self.const_pattern(kids(node, Rule::ConstBindingPattern)[0])?;
        if comprehension.is_some()
            && let Some(span) = pattern.mutable()
        {
            return Err(invalid(span, "comprehension binding cannot be mut"));
        }
        let exprs = kids(node, Rule::Expression);
        let inclusive = !kids(node, Rule::InclusiveRange).is_empty();
        let source = if inclusive || !kids(node, Rule::ExclusiveRange).is_empty() {
            Source::Range(
                self.const_expr(exprs[0])?,
                self.const_expr(exprs[1])?,
                inclusive,
            )
        } else {
            Source::Values(self.const_expr(exprs[0])?)
        };
        Ok(Iteration {
            span: comprehension.unwrap_or_else(|| pattern.span()),
            pattern,
            source,
            mods: self.range_modifiers(node)?,
        })
    }
}

fn fresh(pattern: &Pattern, locals: &Locals, message: &str) -> Result<(), Diagnostic> {
    let mut seen = HashSet::new();
    pattern.names(&mut |name| {
        if name.text == "m" || locals.contains_key(&name.text) || !seen.insert(name.text.clone()) {
            Err(invalid(name.span, message))
        } else {
            Ok(())
        }
    })
}

fn stride(
    iteration: &Iteration,
    layout: &StructLayout,
    locals: &Locals,
    depth: usize,
    message: &str,
) -> Result<Option<i128>, Diagnostic> {
    let Some(stride) = &iteration.mods.stride else {
        return Ok(Some(1));
    };
    if reads_local(stride, &|name| {
        locals.contains_key(name) && !layout.generic_consts.contains_key(name)
    }) {
        return Err(invalid(iteration.span, message));
    }
    let ty = expr(stride, layout, locals, depth)?;
    require_scalar(&ty, iteration.span)?;
    if ty == ExprType::Scalar(ScalarType::Bool) {
        return Err(invalid(
            iteration.span,
            "step_by requires a positive constant integer",
        ));
    }
    if reads_local(stride, &|name| {
        matches!(
            layout.generic_consts.get(name),
            Some(Length::Symbolic(_) | Length::Deferred)
        )
    }) {
        return Ok(None);
    }
    iteration.mods.stride(layout, iteration.span).map(Some)
}

fn element(
    iteration: &Iteration,
    layout: &StructLayout,
    locals: &Locals,
    depth: usize,
) -> Result<(ExprType, Extent), Diagnostic> {
    let span = iteration.span;
    let values = match &iteration.source {
        Source::Range(lo, hi, _) => {
            let lo = expr(lo, layout, locals, depth)?;
            let hi = expr(hi, layout, locals, depth)?;
            return Ok((range_type(&lo, &hi, span)?, Extent::Unknown));
        }
        Source::Values(values) => values,
    };
    match expr(values, layout, locals, depth)? {
        ExprType::Aggregate(ConstValue::SymbolicArray(element, length)) => {
            Ok((value_type(&element), Extent::Symbolic(length)))
        }
        ExprType::Aggregate(value @ (ConstValue::RecordArray(_) | ConstValue::Array(..))) => {
            let values = elements(&value, span)?;
            let first = values
                .first()
                .map(value_type)
                .ok_or_else(|| invalid(span, "empty constant array"))?;
            Ok((first, Extent::Count(values.len() as i128)))
        }
        ExprType::Bytes => Ok((
            ExprType::UntypedInt,
            match locals.constant(values, layout) {
                Some(ConstValue::Bytes(bytes)) => Extent::Count(bytes.len() as i128),
                _ => Extent::Unknown,
            },
        )),
        ExprType::Unknown => Ok((ExprType::Unknown, Extent::Unknown)),
        _ => Err(invalid(span, NOT_ITERABLE)),
    }
}

pub(crate) fn check_for(
    iteration: &Iteration,
    body: &[Statement],
    result: &ExprType,
    layout: &StructLayout,
    locals: &mut Locals,
) -> Result<(), Diagnostic> {
    let span = iteration.span;
    fresh(
        &iteration.pattern,
        locals,
        "duplicate, shadowed, or reserved const fn binding",
    )?;
    locals.forget_mutable();
    stride(
        iteration,
        layout,
        locals,
        0,
        "step_by stride must not depend on const fn locals or parameters",
    )?;
    let (ty, _) = element(iteration, layout, locals, 0)?;
    if matches!(iteration.source, Source::Range(..))
        && iteration.mods.stride.is_some()
        && ty == ExprType::Scalar(ScalarType::Bool)
    {
        return Err(invalid(span, "strided range requires integer bounds"));
    }
    let mut inner = locals.clone();
    iteration.pattern.check(ty, layout, &mut inner)?;
    let _ = block(body, result, layout, &mut inner, true)?;
    merge_locals(locals, &inner, span)
}

fn range_extent(
    iteration: &Iteration,
    stride: Option<i128>,
    layout: &StructLayout,
    locals: &Locals,
) -> Result<Extent, Diagnostic> {
    let span = iteration.span;
    let Source::Range(lo, hi, inclusive) = &iteration.source else {
        unreachable!()
    };
    if let Some(length) = crate::const_fn_generic_types::symbolic(hi, layout) {
        if !matches!(
            locals.constant(lo, layout),
            Some(ConstValue::Word(0) | ConstValue::Scalar(ScalarType::U32 | ScalarType::Word, 0))
        ) || *inclusive
        {
            return Err(invalid(span, "symbolic comprehension requires 0..N"));
        }
        return Ok(Extent::Symbolic(if iteration.mods.stride.is_some() {
            None
        } else {
            length
        }));
    }
    let bound = |value: &ConstExpr| {
        locals
            .constant(value, layout)
            .map(ConstExpr::Lit)
            .ok_or_else(|| invalid(span, "comprehension bound must have a constant value"))
    };
    let (start, end, _) =
        Evaluator::new(layout).range(&bound(lo)?, &bound(hi)?, *inclusive, span)?;
    let Some(stride) = stride else {
        return Ok(if start < end {
            Extent::Symbolic(None)
        } else {
            Extent::Count(0)
        });
    };
    Ok(Extent::Count(
        iteration.mods.sequence(start, end, stride).count,
    ))
}

pub(crate) fn comprehension(
    value: &ConstExpr,
    layout: &StructLayout,
    locals: &Locals,
    depth: usize,
) -> Result<ExprType, Diagnostic> {
    let ConstExpr::Comprehension(iteration, value) = value else {
        unreachable!()
    };
    let span = iteration.span;
    fresh(
        &iteration.pattern,
        locals,
        "comprehension shadows a binding",
    )?;
    let (ty, extent) = element(iteration, layout, locals, depth)?;
    if matches!(iteration.source, Source::Range(..))
        && iteration.mods.stride.is_some()
        && ty == ExprType::Scalar(ScalarType::Bool)
    {
        return Err(invalid(span, "strided range requires integer bounds"));
    }
    let step = stride(
        iteration,
        layout,
        locals,
        depth,
        "step_by stride must not depend on locals",
    )?;
    let extent = match (&iteration.source, extent, step) {
        (Source::Range(..), _, step) => range_extent(iteration, step, layout, locals)?,
        (_, Extent::Count(length), Some(step)) => {
            Extent::Count(iteration.mods.sequence(0, length, step).count)
        }
        (_, Extent::Count(length), None) => {
            if length > 0 {
                Extent::Symbolic(None)
            } else {
                Extent::Count(0)
            }
        }
        (_, Extent::Symbolic(length), _) => Extent::Symbolic(if iteration.mods.stride.is_some() {
            None
        } else {
            length
        }),
        (_, Extent::Unknown, _) if ty != ExprType::Unknown => {
            return Err(invalid(
                span,
                "comprehension byte string must have a constant value",
            ));
        }
        (_, extent, _) => extent,
    };
    if matches!(extent, Extent::Count(count) if !(1..=1024).contains(&count)) {
        return Err(invalid(span, ELEMENT_COUNT));
    }
    let mut inner = locals.clone();
    iteration.pattern.check(ty, layout, &mut inner)?;
    let element = placeholder(expr(value, layout, &inner, depth)?, span)?;
    match extent {
        Extent::Unknown => Ok(ExprType::Unknown),
        Extent::Symbolic(length) => {
            if leaves(&element) > 1024 {
                return Err(invalid(span, "constant array exceeds 1024 scalar leaves"));
            }
            Ok(ExprType::Aggregate(ConstValue::SymbolicArray(
                std::sync::Arc::new(element),
                length,
            )))
        }
        Extent::Count(count) => {
            if leaves(&element).saturating_mul(count as usize) > 1024 {
                return Err(invalid(span, "constant array exceeds 1024 scalar leaves"));
            }
            Ok(value_type(&ConstValue::RecordArray(
                vec![element; count as usize].into(),
            )))
        }
    }
}

pub(crate) enum Items {
    Range(Sequence, Option<ScalarType>),
    Values(Vec<ConstValue>, Sequence),
}

impl Items {
    pub(crate) fn count(&self) -> i128 {
        match self {
            Self::Range(sequence, _) | Self::Values(_, sequence) => sequence.count,
        }
    }

    pub(crate) fn at(&self, index: i128) -> ConstValue {
        match self {
            Self::Values(values, sequence) => values[sequence.at(index) as usize].clone(),
            Self::Range(sequence, ty) => {
                let value = sequence.at(index);
                match ty {
                    Some(t) if t.is_wide() => ConstValue::Scalar(*t, value as u64),
                    Some(t) => ConstValue::Scalar(*t, value as u32 as u64),
                    None if value < 0 => ConstValue::Integer(value),
                    None if value > i128::from(u32::MAX) => ConstValue::Wide(value as u64),
                    None => ConstValue::Word(value as u32),
                }
            }
        }
    }
}

impl Evaluator<'_> {
    pub(crate) fn items(&mut self, iteration: &Iteration) -> Result<Items, Diagnostic> {
        let span = iteration.span;
        let mods = &iteration.mods;
        match &iteration.source {
            Source::Range(lo, hi, inclusive) => {
                let (start, end, ty) = self.range(lo, hi, *inclusive, span)?;
                let stride = self.stride(mods, span)?;
                Ok(Items::Range(mods.sequence(start, end, stride), ty))
            }
            Source::Values(values) => {
                let values = match self.expr(values)? {
                    ConstValue::Bytes(bytes) => bytes
                        .iter()
                        .map(|byte| ConstValue::Word(u32::from(*byte)))
                        .collect(),
                    value @ (ConstValue::RecordArray(_) | ConstValue::Array(..)) => {
                        elements(&value, span)?
                    }
                    _ => return Err(invalid(span, NOT_ITERABLE)),
                };
                let stride = self.stride(mods, span)?;
                let sequence = mods.sequence(0, values.len() as i128, stride);
                Ok(Items::Values(values, sequence))
            }
        }
    }

    pub(crate) fn bind_item(
        &mut self,
        pattern: &Pattern,
        value: &ConstValue,
    ) -> Result<Vec<String>, Diagnostic> {
        let mut bound = Vec::new();
        let result = pattern.values(value, self.layout, &mut |name, mutable, value| {
            self.bind(name, value, mutable)?;
            bound.push(name.text.clone());
            Ok(())
        });
        if let Err(error) = result {
            self.unbind(bound);
            return Err(error);
        }
        Ok(bound)
    }

    pub(crate) fn for_each(
        &mut self,
        iteration: &Iteration,
        body: &[Statement],
    ) -> Result<Control, Diagnostic> {
        let items = self.items(iteration)?;
        for index in 0..items.count() {
            self.step(iteration.span)?;
            let bound = self.bind_item(&iteration.pattern, &items.at(index))?;
            let result = self.block(body);
            self.unbind(bound);
            match result? {
                Control::Break => break,
                Control::Return(value) => return Ok(Control::Return(value)),
                Control::Next | Control::Continue => {}
            }
        }
        Ok(Control::Next)
    }

    pub(crate) fn comprehension(&mut self, expr: &ConstExpr) -> Result<ConstValue, Diagnostic> {
        let ConstExpr::Comprehension(iteration, value) = expr else {
            unreachable!()
        };
        let span = iteration.span;
        let items = self.items(iteration)?;
        let count = items.count();
        if !(1..=1024).contains(&count) {
            return Err(invalid(span, ELEMENT_COUNT));
        }
        let mut out = Vec::new();
        for index in 0..count {
            self.step(span)?;
            let bound = self.bind_item(&iteration.pattern, &items.at(index))?;
            let item = self.expr(value);
            self.unbind(bound);
            let item = item?;
            if leaves(&item).saturating_mul(count as usize) > 1024 {
                return Err(invalid(span, "constant array exceeds 1024 scalar leaves"));
            }
            out.push(item);
        }
        crate::const_fn_array_ops::byte_rows(&out, span)?;
        checked_array(out, span)
    }
}
