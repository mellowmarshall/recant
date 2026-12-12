use crate::const_expr::{ConstExpr, ConstValue};
use crate::const_fn::{Statement, invalid};
use crate::const_fn_array_ops::{checked_array, leaves};
use crate::const_fn_eval::{Control, Evaluator};
use crate::const_fn_iter::{ELEMENT_COUNT, Iteration, NOT_ITERABLE, Source};
use crate::const_fn_pattern::Pattern;
use crate::const_record_reads::elements;
use crate::strided_range::Sequence;
use crate::types::ScalarType;
use recant_ast::diag::Diagnostic;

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
