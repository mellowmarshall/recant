use crate::const_expr::ConstValue;
use crate::engine::Cst;
use crate::grammar::Rule;
use crate::match_stmt::pattern;
use crate::params::RawStmt;
use crate::read::{Reader, kids};
use crate::read_expr::Value;
use crate::scoped::desugar;
use crate::types::{ExprType, ScalarType};
use crate::wide64::{bin, lit};
use recant_ast::ast::BinOp;
use recant_ast::diag::Diagnostic;

pub(crate) fn domain(ty: ScalarType) -> (i128, i128) {
    let width = ty.width().unwrap_or(1);
    if ty.is_signed() {
        (-(1i128 << (width - 1)), (1i128 << (width - 1)) - 1)
    } else {
        (0, (1i128 << width) - 1)
    }
}

impl Reader<'_> {
    pub(crate) fn scalar_match(&self, n: &Cst, value: Value) -> Result<Vec<RawStmt>, Diagnostic> {
        let span = self.span(n);
        if !crate::edition::is_modern(self.toks) {
            return Err(pattern(span, "scalar match requires edition 2027"));
        }
        let ExprType::Known(ty) = value.ty else {
            return Err(pattern(span, "match requires a scalar or enum place"));
        };
        self.locals
            .borrow_mut()
            .secret_control(&value.taint, "the scalar of this match");
        let mut covered = Vec::<(i128, i128)>::new();
        let mut arms = Vec::new();
        let mut otherwise = None;
        for arm in kids(n, Rule::MatchArm) {
            let ([pat], [body]) = (
                &kids(arm, Rule::MatchPattern)[..],
                &kids(arm, Rule::Statements)[..],
            ) else {
                return Err(self.odd(arm));
            };
            if otherwise.is_some() {
                return Err(pattern(
                    self.span(pat),
                    "an arm after a wildcard is unreachable",
                ));
            }
            let alternatives = kids(pat, Rule::ModernPatternAlternative);
            let guarded = crate::match_arm_guard::has_guard(arm);
            let mut conditions = Vec::new();
            let mut any = false;
            for alternative in &alternatives {
                if self.toks[alternative.start..alternative.end]
                    .iter()
                    .map(|t| t.text.as_str())
                    .eq(["_"])
                {
                    if alternatives.len() != 1 {
                        return Err(pattern(
                            self.span(alternative),
                            "wildcard cannot be used in an OR-pattern",
                        ));
                    }
                    any = true;
                    continue;
                }
                let interval = self.scalar_interval(alternative, ty)?;
                if covered
                    .iter()
                    .any(|&(lo, hi)| interval.0 <= hi && lo <= interval.1)
                {
                    return Err(pattern(
                        self.span(alternative),
                        "scalar match patterns overlap",
                    ));
                }
                if !guarded {
                    covered.push(interval);
                }
                conditions.push(crate::scalar_match_condition::interval(
                    &value,
                    ty,
                    interval,
                    self.span(alternative),
                ));
            }
            let guard = self.arm_guard(arm)?;
            let body = self.stmts(body)?;
            if any && guard.is_none() {
                otherwise = Some(body);
            } else {
                let condition = conditions
                    .into_iter()
                    .reduce(|a, b| bin(BinOp::Or, a, b, span));
                arms.push((condition, guard, body));
            }
        }
        covered.sort_unstable();
        let (min, max) = domain(ty);
        let mut next = min;
        for &(lo, hi) in &covered {
            if lo != next {
                break;
            }
            next = hi + 1;
        }
        if otherwise.is_none() && next != max + 1 {
            return Err(pattern(
                span,
                "scalar match is not exhaustive; add a wildcard",
            ));
        }
        let mut out = otherwise.unwrap_or_else(|| vec![desugar::assert(lit(0, span), span)]);
        for (condition, guard, body) in arms.into_iter().rev() {
            out = self.guarded_arm(condition, guard, body, out, span)?;
        }
        let dependency = match value.hi {
            Some(hi) => bin(BinOp::Or, value.lo, hi, span),
            None => value.lo,
        };
        Ok(crate::match_indexed::guarded(
            Vec::new(),
            out,
            Vec::new(),
            crate::match_indexed::Guard::Condition {
                expr: dependency,
                reads: Vec::new(),
            },
            span,
        ))
    }

    fn scalar_interval(&self, n: &Cst, ty: ScalarType) -> Result<(i128, i128), Diagnostic> {
        if let Some(range) = kids(n, Rule::ScalarPatternRange).first() {
            let atoms = kids(range, Rule::ScalarPatternAtom);
            let lo = self.scalar_endpoint(atoms[0], ty)?;
            let mut hi = self.scalar_endpoint(atoms[1], ty)?;
            if !kids(range, Rule::ExclusiveRange).is_empty() {
                hi -= 1;
            }
            if lo > hi {
                return Err(pattern(
                    self.span(n),
                    "scalar pattern range is empty or inverted",
                ));
            }
            Ok((lo, hi))
        } else {
            if !kids(n, Rule::TuplePattern).is_empty() || !kids(n, Rule::RecordPattern).is_empty() {
                return Err(pattern(
                    self.span(n),
                    "enum variant patterns cannot match a scalar",
                ));
            }
            let atom = kids(n, Rule::ScalarPatternAtom)
                .first()
                .copied()
                .unwrap_or(n);
            let value = self.scalar_endpoint(atom, ty)?;
            Ok((value, value))
        }
    }

    fn scalar_endpoint(&self, n: &Cst, ty: ScalarType) -> Result<i128, Diagnostic> {
        let span = self.span(n);
        let invalid = || {
            pattern(
                span,
                "expected a scalar constant of the scrutinee type and range",
            )
        };
        let node = n
            .kids
            .iter()
            .find(|k| {
                matches!(
                    k.rule,
                    Rule::ConstCall
                        | Rule::Number
                        | Rule::CharacterLiteral
                        | Rule::ScalarLimit
                        | Rule::VariantTag
                        | Rule::Identifier
                )
            })
            .ok_or_else(invalid)?;
        let negative = !kids(n, Rule::Minus).is_empty();
        let value = if node.rule == Rule::VariantTag {
            let (owner, name) = self.variant_tag(node)?;
            self.locals
                .borrow()
                .structs
                .consts
                .get(&format!(
                    "{}::{}",
                    owner.text.trim_start_matches("enum "),
                    name.text
                ))
                .cloned()
                .ok_or_else(invalid)?
        } else {
            let expr = self.const_expr(node).map_err(|_| invalid())?;
            expr.eval(&self.locals.borrow().structs, &mut Vec::new())
                .ok_or_else(invalid)?
        };
        let value = match value {
            ConstValue::Word(v) => i128::from(v),
            ConstValue::Wide(v) => i128::from(v),
            ConstValue::Scalar(t, v) if t == ty => {
                if t.is_signed() {
                    if t.is_wide() {
                        i128::from(v as i64)
                    } else {
                        i128::from(v as i32)
                    }
                } else {
                    i128::from(v)
                }
            }
            _ => return Err(invalid()),
        };
        let value = if negative { -value } else { value };
        let (lo, hi) = domain(ty);
        if value < lo || value > hi {
            return Err(invalid());
        }
        Ok(value)
    }
}
