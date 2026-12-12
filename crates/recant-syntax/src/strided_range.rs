use crate::const_expr::ConstExpr;
use crate::const_fn::{Access, Statement, invalid};
use crate::const_fn_eval::Evaluator;
use crate::const_fn_match::{Arm, Pattern as MatchPattern};
use crate::const_fn_scalar::{integer, parts};
use crate::const_value_expr::Branch;
use crate::engine::Cst;
use crate::grammar::Rule;
use crate::read::{Reader, kids};
use crate::structs::StructLayout;
use crate::types::ScalarType;
use recant_ast::diag::Diagnostic;
use recant_ast::span::Span;
use std::collections::HashSet;

#[derive(Clone, Debug, Default)]
pub(crate) struct Modifiers {
    pub(crate) stride: Option<Box<ConstExpr>>,
    pub(crate) reversed: bool,
    pub(crate) reverse_first: bool,
}

impl Reader<'_> {
    pub(crate) fn range_modifiers(&self, node: &Cst) -> Result<Modifiers, Diagnostic> {
        let Some(mods) = kids(node, Rule::RangeModifiers).first().copied() else {
            return Ok(Modifiers::default());
        };
        let step = kids(mods, Rule::StepBy);
        Ok(Modifiers {
            stride: step
                .first()
                .map(|s| self.const_expr(kids(s, Rule::Expression)[0]).map(Box::new))
                .transpose()?,
            reversed: !kids(mods, Rule::ReverseRange).is_empty(),
            reverse_first: mods.kids[0].rule == Rule::ReverseRange,
        })
    }
}

impl Modifiers {
    pub(crate) fn stride(&self, layout: &StructLayout, span: Span) -> Result<i128, Diagnostic> {
        Evaluator::new(layout).stride(self, span)
    }

    pub(crate) fn sequence(&self, start: i128, end: i128, step: i128) -> Sequence {
        if start >= end {
            return Sequence {
                first: start,
                step: if self.reversed { -step } else { step },
                count: 0,
            };
        }
        let last = end - 1;
        let span = last.abs_diff(start);
        let step_u = step as u128;
        let steps = span / step_u;
        let count = i128::try_from(steps.saturating_add(1)).unwrap_or(i128::MAX);
        let first = if self.reversed {
            if self.reverse_first {
                last
            } else {
                start.wrapping_add_unsigned(steps * step_u)
            }
        } else {
            start
        };
        Sequence {
            first,
            step: if self.reversed { -step } else { step },
            count,
        }
    }
}

impl Evaluator<'_> {
    pub(crate) fn stride(&mut self, modifiers: &Modifiers, span: Span) -> Result<i128, Diagnostic> {
        let Some(expr) = &modifiers.stride else {
            return Ok(1);
        };
        if reads_local(expr, &|name| self.locals.contains_key(name)) {
            return Err(invalid(
                span,
                "step_by stride must be independent of local bindings",
            ));
        }
        let value = self.expr(expr)?;
        let (ty, _) = parts(&value, span)?;
        let value = integer(&value, span)?;
        if value < 1 || ty == Some(ScalarType::Bool) {
            return Err(invalid(
                span,
                "step_by requires a positive constant integer",
            ));
        }
        Ok(value)
    }
}

pub(crate) struct Sequence {
    first: i128,
    step: i128,
    pub(crate) count: i128,
}

impl Sequence {
    pub(crate) fn at(&self, index: i128) -> i128 {
        let delta = (index as u128).wrapping_mul(self.step.unsigned_abs());
        if self.step >= 0 {
            self.first.wrapping_add_unsigned(delta)
        } else {
            self.first.wrapping_sub_unsigned(delta)
        }
    }
}

pub(crate) fn reads_local(expr: &ConstExpr, local: &dyn Fn(&str) -> bool) -> bool {
    match expr {
        ConstExpr::Name(name) | ConstExpr::Boolean(name, _) => local(&name.text),
        ConstExpr::Record(_, fields, base, _) => fields
            .iter()
            .map(|(_, e)| e)
            .chain(base.as_deref())
            .any(|e| reads_local(e, local)),
        ConstExpr::Call(_, const_args, args) => args
            .iter()
            .chain(const_args.iter().flatten().map(|a| &a.expr))
            .any(|e| reads_local(e, local)),
        ConstExpr::Typed(_, e, _)
        | ConstExpr::Cast(_, e, _)
        | ConstExpr::Unary(_, _, e)
        | ConstExpr::ByteLength(e, _)
        | ConstExpr::Field(e, _) => reads_local(e, local),
        ConstExpr::Bin(_, _, a, b) | ConstExpr::ByteIndex(a, b, _) => {
            reads_local(a, local) || reads_local(b, local)
        }
        ConstExpr::ArrayLength(path, indices, _) => {
            local(&path[0].text) || indices.iter().any(|e| reads_local(e, local))
        }
        ConstExpr::Array(values, repeat, _) => values
            .iter()
            .chain(repeat.as_deref())
            .any(|e| reads_local(e, local)),
        ConstExpr::Branch(branch) => branch_reads_local(branch, local),
        ConstExpr::Comprehension(iteration, value) => {
            iteration.any(&|e| reads_local(e, local))
                || reads_local(value, &|name| !iteration.pattern.binds(name) && local(name))
        }
        _ => false,
    }
}

fn branch_reads_local(branch: &Branch, local: &dyn Fn(&str) -> bool) -> bool {
    match branch {
        Branch::If(cond, yes, no, _) => {
            reads_local(cond, local)
                || block_reads_local(yes, local)
                || block_reads_local(no, local)
        }
        Branch::Match(value, arms, _) => reads_local(value, local) || arms_read_local(arms, local),
    }
}

fn arms_read_local(arms: &[Arm], local: &dyn Fn(&str) -> bool) -> bool {
    arms.iter().any(|arm| {
        if arm.patterns.iter().any(|pattern| match pattern {
            MatchPattern::Value(expr) => reads_local(expr, local),
            MatchPattern::Range(lo, hi, _) => reads_local(lo, local) || reads_local(hi, local),
            MatchPattern::Wildcard | MatchPattern::Variant(_) => false,
        }) {
            return true;
        }
        let bound: HashSet<&str> = arm.bindings().map(|name| name.text.as_str()).collect();
        let inner = |name: &str| !bound.contains(name) && local(name);
        arm.guard.as_ref().is_some_and(|g| reads_local(g, &inner))
            || block_reads_local(&arm.body, &inner)
    })
}

fn block_reads_local(body: &[Statement], local: &dyn Fn(&str) -> bool) -> bool {
    let mut bound = HashSet::new();
    for statement in body {
        let outer = |name: &str| !bound.contains(name) && local(name);
        let found = match statement {
            Statement::Assert(assertion) => reads_local(&assertion.condition, &outer),
            Statement::Let(pattern, _, value) => {
                if reads_local(value, &outer) {
                    true
                } else {
                    let _ = pattern.names(&mut |name| {
                        bound.insert(name.text.clone());
                        Ok(())
                    });
                    false
                }
            }
            Statement::Assign(name, path, _, value) => outer(&name.text)
                || path.iter().any(
                    |step| matches!(step, Access::Index(index, _) if reads_local(index, &outer)),
                )
                || reads_local(value, &outer),
            Statement::Match(value, arms, _) => {
                reads_local(value, &outer) || arms_read_local(arms, &outer)
            }
            Statement::If(cond, yes, no, _) => {
                reads_local(cond, &outer)
                    || block_reads_local(yes, &outer)
                    || block_reads_local(no, &outer)
            }
            Statement::For(iteration, body) => {
                iteration.any(&|e| reads_local(e, &outer))
                    || block_reads_local(body, &|name| {
                        !iteration.pattern.binds(name) && outer(name)
                    })
            }
            Statement::While(cond, body, _) => {
                reads_local(cond, &outer) || block_reads_local(body, &outer)
            }
            Statement::Return(value, _) => reads_local(value, &outer),
            Statement::Break(_) | Statement::Continue(_) => false,
        };
        if found {
            return true;
        }
    }
    false
}
