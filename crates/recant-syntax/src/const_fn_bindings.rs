use crate::const_expr::{ConstExpr, ConstValue};
use crate::const_fn_check::ExprType;
use crate::const_fn_eval::Evaluator;
use crate::structs::StructLayout;
use std::collections::HashMap;
use std::ops::{Deref, DerefMut};

#[derive(Clone, Default)]
pub(crate) struct Locals {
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
        let mut evaluator = Evaluator::new(layout);
        evaluator.locals = self
            .known
            .iter()
            .map(|(n, v)| (n.clone(), (v.clone(), false)))
            .collect();
        evaluator
            .expr(expr)
            .ok()
            .or_else(|| self.array_length(expr))
    }

    fn array_length(&self, expr: &ConstExpr) -> Option<ConstValue> {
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

    pub(crate) fn remember(
        &mut self,
        name: &recant_ast::ast::Name,
        value: &ConstExpr,
        ty: &ExprType,
        layout: &StructLayout,
    ) -> Result<(), recant_ast::diag::Diagnostic> {
        if let Some(value) = self.constant(value, layout) {
            let value = if *ty == ExprType::Bytes {
                value
            } else {
                let target = crate::const_fn_records::placeholder(ty.clone(), name.span)?;
                crate::const_fn_records::assign_value(&target, value, name.span)?
            };
            self.known.insert(name.text.clone(), value);
        }
        Ok(())
    }

    pub(crate) fn forget(&mut self, name: &str) {
        self.known.remove(name);
    }

    pub(crate) fn forget_mutable(&mut self) {
        self.known
            .retain(|n, _| self.types.get(n).is_some_and(|(_, mutable)| !mutable));
    }
}
