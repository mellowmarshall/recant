use crate::const_expr::{ConstExpr, ConstValue};
use crate::const_fn::invalid;
use crate::const_fn_check::ExprType;
use crate::const_fn_eval::Evaluator;
use crate::const_fn_records::expect;
use crate::structs::StructLayout;
use crate::types::ScalarType;
use recant_ast::diag::Diagnostic;
use recant_ast::span::Span;
use std::collections::{HashMap, HashSet};
use std::ops::{Deref, DerefMut};

#[derive(Clone, Default)]
pub(crate) struct Locals {
    pub(crate) deferred: bool,
    pub(crate) generic_instance: bool,
    pub(crate) inference: bool,
    pub(crate) type_calls: HashSet<String>,
    types: HashMap<String, (ExprType, bool)>,
    known: HashMap<String, ConstValue>,
}

impl Deref for Locals {
    type Target = HashMap<String, (ExprType, bool)>;
    fn deref(&self) -> &Self::Target {
        &self.types
    }
}

impl DerefMut for Locals {
    fn deref_mut(&mut self) -> &mut Self::Target {
        &mut self.types
    }
}

impl Locals {
    pub(crate) fn new() -> Self {
        Self::default()
    }

    pub(crate) fn constant(&self, expr: &ConstExpr, layout: &StructLayout) -> Option<ConstValue> {
        self.eval_constant(expr, layout).ok().flatten()
    }

    pub(crate) fn is_unknown_local(&self, name: &str, layout: &StructLayout) -> bool {
        self.types.contains_key(name)
            && !self.known.contains_key(name)
            && !layout.generic_consts.contains_key(name)
    }

    pub(crate) fn eval_constant(
        &self,
        expr: &ConstExpr,
        layout: &StructLayout,
    ) -> Result<Option<ConstValue>, Diagnostic> {
        if crate::strided_range::reads_local(expr, &|name| self.is_unknown_local(name, layout)) {
            return Ok(self.array_length(expr));
        }
        if self.inference && !self.type_value(expr, layout) {
            return Ok(self.array_length(expr));
        }
        let mut evaluator = Evaluator::new(layout);
        evaluator.type_calls = self.type_calls.clone();
        evaluator.type_probe = true;
        evaluator.locals = self
            .known
            .iter()
            .map(|(n, v)| (n.clone(), (v.clone(), false)))
            .collect();
        match evaluator.expr(expr) {
            Ok(value) => Ok(Some(value)),
            Err(error) => match self.array_length(expr) {
                Some(value) => Ok(Some(value)),
                None => Err(error),
            },
        }
    }

    fn type_value(&self, expr: &ConstExpr, layout: &StructLayout) -> bool {
        match expr {
            ConstExpr::Lit(_) | ConstExpr::Variant(..) => true,
            ConstExpr::Boolean(name, _) => {
                !layout.const_exprs.contains_key(&name.text)
                    || self.known.contains_key(&name.text)
                    || layout.consts.contains_key(&name.text)
            }
            ConstExpr::Call(name, const_args, args) => {
                !self.type_calls.contains(&name.text)
                    && args.iter().all(|e| self.type_value(e, layout))
                    && const_args.iter().flatten().all(|arg| {
                        (arg.is_hole(layout, |n| self.contains_key(n))
                            && crate::const_fn_generics::can_infer_holes(name, layout))
                            || self.type_value(&arg.expr, layout)
                    })
            }
            ConstExpr::Branch(_) | ConstExpr::Comprehension(..) => true,
            ConstExpr::Record(_, fields, base, _) => fields
                .iter()
                .map(|(_, e)| e)
                .chain(base.as_deref())
                .all(|e| self.type_value(e, layout)),
            ConstExpr::Array(values, repeat, _) => values
                .iter()
                .chain(repeat.as_deref())
                .all(|e| self.type_value(e, layout)),
            ConstExpr::Name(name) => {
                self.known.contains_key(&name.text) || layout.consts.contains_key(&name.text)
            }
            ConstExpr::Field(value, _)
            | ConstExpr::Typed(_, value, _)
            | ConstExpr::Unary(_, _, value)
            | ConstExpr::Cast(_, value, _)
            | ConstExpr::ByteLength(value, _) => self.type_value(value, layout),
            ConstExpr::Bin(_, _, a, b) | ConstExpr::ByteIndex(a, b, _) => {
                self.type_value(a, layout) && self.type_value(b, layout)
            }
            ConstExpr::ArrayLength(path, indices, _) => {
                (self.known.contains_key(&path[0].text)
                    || layout.consts.contains_key(&path[0].text)
                    || layout.array_dims.contains_key(&path[0].text)
                    || layout.array_lengths.contains_key(&path[0].text)
                    || layout.instances.contains_key(&path[0].text))
                    && indices.iter().all(|e| self.type_value(e, layout))
            }
            _ => false,
        }
    }

    pub(crate) fn array_length(&self, expr: &ConstExpr) -> Option<ConstValue> {
        let ConstExpr::ArrayLength(path, indices, span) = expr else {
            return None;
        };
        let (ExprType::Aggregate(mut value), _) = self.types.get(&path[0].text)?.clone() else {
            return None;
        };
        for field in &path[1..] {
            value = crate::const_records::field(&value, field).ok()?;
        }
        for _ in indices {
            value = crate::const_record_reads::elements(&value, *span)
                .ok()?
                .first()?
                .clone();
        }
        match value {
            ConstValue::Array(_, _, dims) => Some(ConstValue::Word(dims[0])),
            ConstValue::RecordArray(values) => Some(ConstValue::Word(values.len() as u32)),
            _ => None,
        }
    }

    pub(crate) fn remember_value(&mut self, name: &recant_ast::ast::Name, value: ConstValue) {
        self.known.insert(name.text.clone(), value);
    }

    pub(crate) fn forget(&mut self, name: &str) {
        self.known.remove(name);
    }

    pub(crate) fn forget_mutable(&mut self) {
        self.known
            .retain(|n, _| self.types.get(n).is_some_and(|(_, mutable)| !mutable));
    }
}

pub(crate) fn merge_locals(
    outer: &mut Locals,
    branch: &Locals,
    span: Span,
) -> Result<(), Diagnostic> {
    outer.forget_mutable();
    for (name, (outer_ty, mutable)) in outer.iter_mut() {
        if !*mutable {
            continue;
        }
        let Some((branch_ty, _)) = branch.get(name) else {
            continue;
        };
        match (&*outer_ty, branch_ty) {
            (ExprType::UntypedInt, ExprType::Scalar(ty)) => {
                *outer_ty = ExprType::Scalar(*ty);
            }
            (ExprType::Tag(tag), branch) if !matches!(branch, ExprType::Tag(other) if other == tag) =>
            {
                *outer_ty = match branch {
                    ExprType::Tag(_) => ExprType::UntypedInt,
                    other => other.clone(),
                };
            }
            (ExprType::Scalar(a), ExprType::Scalar(b))
                if a != b && *a != ScalarType::Word && *b != ScalarType::Word =>
            {
                return Err(invalid(span, "const fn scalar type mismatch"));
            }
            (ExprType::Aggregate(_), ExprType::Aggregate(_)) => {
                expect(outer_ty, branch_ty, span)?;
                *outer_ty =
                    crate::const_fn_records::refine(outer_ty.clone(), branch_ty.clone(), span)?;
            }
            _ => {}
        }
    }
    Ok(())
}
