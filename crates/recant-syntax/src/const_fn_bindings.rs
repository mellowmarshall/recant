use crate::const_expr::{ConstExpr, ConstValue};
use crate::const_fn_check::ExprType;
use crate::const_fn_eval::Evaluator;
use crate::structs::StructLayout;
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
        if crate::strided_range::reads_local(expr, &|name| {
            self.types.contains_key(name)
                && !self.known.contains_key(name)
                && !layout.generic_consts.contains_key(name)
        }) {
            return self.array_length(expr);
        }
        if self.inference && !self.type_value(expr, layout) {
            return self.array_length(expr);
        }
        let mut evaluator = Evaluator::new(layout);
        evaluator.type_calls = self.type_calls.clone();
        evaluator.type_probe = true;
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
                    && args
                        .iter()
                        .chain(const_args.iter().flatten())
                        .all(|e| self.type_value(e, layout))
            }
            ConstExpr::Branch(_) | ConstExpr::Comprehension(..) => true,
            ConstExpr::Record(_, fields, _) => {
                fields.iter().all(|(_, e)| self.type_value(e, layout))
            }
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
            _ => false,
        }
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
