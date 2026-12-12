use crate::const_assert::Assertion;
use crate::const_expr::{ConstArg, ConstExpr};
use crate::const_fn::{Access, Statement};
use crate::const_fn_iter::{Iteration, Source};
use crate::const_fn_match::{Arm, Pattern as MatchPattern};
use crate::const_fn_range_bounds::{Context, Resolved, finish};
use crate::const_value_expr::Branch;
use crate::strided_range::Modifiers;
use recant_ast::diag::Diagnostic;
use std::collections::HashSet;

impl Context<'_> {
    pub(crate) fn resolve_call(
        &self,
        name: &recant_ast::ast::Name,
        const_args: Option<&[ConstArg]>,
        args: &[ConstExpr],
        bound: &HashSet<String>,
        depth: usize,
    ) -> Result<Resolved, Diagnostic> {
        let mut open = false;
        let cargs = const_args
            .map(|cargs| {
                cargs
                    .iter()
                    .map(|carg| {
                        if carg.is_hole(self.layout, |n| {
                            bound.contains(n) || self.locals.contains_key(n)
                        }) {
                            Ok(carg.clone())
                        } else {
                            let expr = self.resolve_item(&carg.expr, bound, depth, &mut open)?;
                            Ok(ConstArg {
                                expr,
                                bare_underscore: carg.bare_underscore,
                            })
                        }
                    })
                    .collect::<Result<Vec<_>, Diagnostic>>()
            })
            .transpose()?;
        let args = args
            .iter()
            .map(|a| self.resolve_item(a, bound, depth, &mut open))
            .collect::<Result<Vec<_>, _>>()?;
        Ok(finish(open, ConstExpr::Call(name.clone(), cargs, args)))
    }

    pub(crate) fn resolve_iteration(
        &self,
        iteration: &Iteration,
        bound: &HashSet<String>,
        depth: usize,
        open: &mut bool,
    ) -> Result<Iteration, Diagnostic> {
        let stride = iteration
            .mods
            .stride
            .as_deref()
            .map(|s| self.resolve_item(s, bound, depth, open).map(Box::new))
            .transpose()?;
        let source = match &iteration.source {
            Source::Range(lo, hi, inclusive) => Source::Range(
                self.resolve_item(lo, bound, depth, open)?,
                self.resolve_item(hi, bound, depth, open)?,
                *inclusive,
            ),
            Source::Values(values) => {
                Source::Values(self.resolve_item(values, bound, depth, open)?)
            }
        };
        Ok(Iteration {
            pattern: iteration.pattern.clone(),
            source,
            mods: Modifiers {
                stride,
                reversed: iteration.mods.reversed,
                reverse_first: iteration.mods.reverse_first,
            },
            span: iteration.span,
        })
    }

    pub(crate) fn resolve_branch(
        &self,
        branch: &Branch,
        bound: &HashSet<String>,
        depth: usize,
    ) -> Result<Resolved, Diagnostic> {
        let mut open = false;
        let out = match branch {
            Branch::If(cond, yes, no, span) => Branch::If(
                self.resolve_item(cond, bound, depth, &mut open)?,
                self.resolve_block(yes, bound, depth, &mut open)?,
                self.resolve_block(no, bound, depth, &mut open)?,
                *span,
            ),
            Branch::Match(value, arms, span) => Branch::Match(
                self.resolve_item(value, bound, depth, &mut open)?,
                self.resolve_arms(arms, bound, depth, &mut open)?,
                *span,
            ),
        };
        Ok(finish(open, ConstExpr::Branch(Box::new(out))))
    }

    fn resolve_arms(
        &self,
        arms: &[Arm],
        bound: &HashSet<String>,
        depth: usize,
        open: &mut bool,
    ) -> Result<Vec<Arm>, Diagnostic> {
        arms.iter()
            .map(|arm| {
                let patterns = arm
                    .patterns
                    .iter()
                    .map(|p| match p {
                        MatchPattern::Value(e) => self
                            .resolve_item(e, bound, depth, open)
                            .map(MatchPattern::Value),
                        MatchPattern::Range(lo, hi, inc) => Ok(MatchPattern::Range(
                            self.resolve_item(lo, bound, depth, open)?,
                            self.resolve_item(hi, bound, depth, open)?,
                            *inc,
                        )),
                        MatchPattern::Wildcard | MatchPattern::Variant(_) => Ok(p.clone()),
                    })
                    .collect::<Result<Vec<_>, Diagnostic>>()?;
                let mut inner = bound.clone();
                arm.bindings().for_each(|n| {
                    inner.insert(n.text.clone());
                });
                let guard = arm
                    .guard
                    .as_ref()
                    .map(|g| self.resolve_item(g, &inner, depth, open))
                    .transpose()?;
                let body = self.resolve_block(&arm.body, &inner, depth, open)?;
                Ok(Arm {
                    patterns,
                    guard,
                    body,
                    span: arm.span,
                })
            })
            .collect()
    }

    fn resolve_block(
        &self,
        body: &[Statement],
        bound: &HashSet<String>,
        depth: usize,
        open: &mut bool,
    ) -> Result<Vec<Statement>, Diagnostic> {
        let mut inner = bound.clone();
        body.iter()
            .map(|stmt| match stmt {
                Statement::Assert(a) => Ok(Statement::Assert(Assertion {
                    condition: self.resolve_item(&a.condition, &inner, depth, open)?,
                    message: a.message.clone(),
                    span: a.span,
                })),
                Statement::Let(pattern, annotation, value) => {
                    let value = self.resolve_item(value, &inner, depth, open)?;
                    let _ = pattern.names(&mut |name| {
                        inner.insert(name.text.clone());
                        Ok(())
                    });
                    Ok(Statement::Let(pattern.clone(), annotation.clone(), value))
                }
                Statement::Assign(name, path, op, value) => {
                    if self.unknown_name(&name.text, &inner) {
                        return Err(self.non_const());
                    }
                    let path = path
                        .iter()
                        .map(|step| match step {
                            Access::Field(f) => Ok(Access::Field(f.clone())),
                            Access::Index(idx, span) => Ok(Access::Index(
                                self.resolve_item(idx, &inner, depth, open)?,
                                *span,
                            )),
                        })
                        .collect::<Result<Vec<_>, Diagnostic>>()?;
                    let value = self.resolve_item(value, &inner, depth, open)?;
                    Ok(Statement::Assign(name.clone(), path, *op, value))
                }
                Statement::Match(value, arms, span) => Ok(Statement::Match(
                    self.resolve_item(value, &inner, depth, open)?,
                    self.resolve_arms(arms, &inner, depth, open)?,
                    *span,
                )),
                Statement::If(cond, yes, no, span) => Ok(Statement::If(
                    self.resolve_item(cond, &inner, depth, open)?,
                    self.resolve_block(yes, &inner, depth, open)?,
                    self.resolve_block(no, &inner, depth, open)?,
                    *span,
                )),
                Statement::For(iteration, loop_body) => {
                    let it = self.resolve_iteration(iteration, &inner, depth, open)?;
                    let mut loop_bound = inner.clone();
                    let _ = iteration.pattern.names(&mut |name| {
                        loop_bound.insert(name.text.clone());
                        Ok(())
                    });
                    let b = self.resolve_block(loop_body, &loop_bound, depth, open)?;
                    Ok(Statement::For(it, b))
                }
                Statement::While(cond, loop_body, span) => Ok(Statement::While(
                    self.resolve_item(cond, &inner, depth, open)?,
                    self.resolve_block(loop_body, &inner, depth, open)?,
                    *span,
                )),
                Statement::Return(value, span) => Ok(Statement::Return(
                    self.resolve_item(value, &inner, depth, open)?,
                    *span,
                )),
                Statement::Break(_) | Statement::Continue(_) => Ok(stmt.clone()),
            })
            .collect()
    }
}
