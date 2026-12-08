use crate::const_expr::ConstExpr;
use crate::const_fn::{Statement, invalid};
use crate::const_fn_eval::Evaluator;
use crate::const_fn_scalar::{integer, parts};
use crate::engine::Cst;
use crate::grammar::Rule;
use crate::read::{Reader, kids};
use crate::types::ScalarType;
use recant_ast::diag::Diagnostic;
use recant_ast::span::Span;

#[derive(Clone, Debug)]
pub(crate) struct Arm {
    pub(crate) patterns: Vec<Pattern>,
    pub(crate) guard: Option<ConstExpr>,
    pub(crate) body: Vec<Statement>,
    pub(crate) span: Span,
}

#[derive(Clone, Debug)]
pub(crate) enum Pattern {
    Wildcard,
    Value(ConstExpr),
    Range(ConstExpr, ConstExpr, bool),
    Variant(crate::const_enum_match::VariantPattern),
}

impl Arm {
    pub(crate) fn bindings(&self) -> impl Iterator<Item = &recant_ast::ast::Name> {
        self.patterns
            .iter()
            .flat_map(|pattern| match pattern {
                Pattern::Variant(pattern) => Some(pattern.names()),
                _ => None,
            })
            .flatten()
    }
}

impl Reader<'_> {
    pub(crate) fn const_match(&self, node: &Cst) -> Result<Statement, Diagnostic> {
        let arms = kids(node, Rule::ConstMatchArm)
            .into_iter()
            .map(|arm| self.const_match_arm(arm, self.const_block(kids(arm, Rule::ConstBlock)[0])?))
            .collect::<Result<Vec<_>, Diagnostic>>()?;
        Ok(Statement::Match(
            self.const_expr(kids(node, Rule::Expression)[0])?,
            arms,
            self.span(node),
        ))
    }
    pub(crate) fn const_match_arm(
        &self,
        arm: &Cst,
        body: Vec<Statement>,
    ) -> Result<Arm, Diagnostic> {
        let pat = kids(arm, Rule::MatchPattern)[0];
        let patterns = kids(pat, Rule::ModernPatternAlternative)
            .into_iter()
            .map(|alt| {
                if self.toks[alt.start..alt.end]
                    .iter()
                    .map(|t| t.text.as_str())
                    .eq(["_"])
                {
                    return Ok(Pattern::Wildcard);
                }
                if let Some(range) = kids(alt, Rule::ScalarPatternRange).first() {
                    let atoms = kids(range, Rule::ScalarPatternAtom);
                    return Ok(Pattern::Range(
                        self.const_expr(atoms[0])?,
                        self.const_expr(atoms[1])?,
                        !kids(range, Rule::InclusiveRange).is_empty(),
                    ));
                }
                if let Some(pattern) = self.const_variant_pattern(alt)? {
                    return Ok(Pattern::Variant(pattern));
                }
                Ok(Pattern::Value(self.const_expr(alt)?))
            })
            .collect::<Result<Vec<_>, Diagnostic>>()?;
        let guard = kids(arm, Rule::ConstMatchGuard)
            .first()
            .map(|guard| self.const_expr(kids(guard, Rule::Expression)[0]))
            .transpose()?;
        Ok(Arm {
            patterns,
            guard,
            body,
            span: self.span(arm),
        })
    }
}

pub(crate) fn intervals(
    arms: &[Arm],
    ty: ScalarType,
    evaluator: &mut Evaluator<'_>,
    span: Span,
) -> Result<Vec<Vec<(i128, i128)>>, Diagnostic> {
    let (min, max) = crate::scalar_match::domain(ty);
    let mut endpoint = |expr: &ConstExpr, span| -> Result<i128, Diagnostic> {
        let locals = std::mem::take(&mut evaluator.locals);
        let value = evaluator.expr(expr);
        evaluator.locals = locals;
        let value = value?;
        let (actual, _) = parts(&value, span)?;
        if actual.is_some_and(|t| t != ty && t != ScalarType::Word) {
            return Err(invalid(span, "match pattern type differs from scrutinee"));
        }
        let n = integer(&value, span)?;
        if n < min || n > max {
            return Err(invalid(span, "match pattern outside scalar range"));
        }
        Ok(n)
    };
    let mut covered = Vec::<(i128, i128)>::new();
    let mut wildcard = false;
    let mut out = Vec::new();
    for arm in arms {
        if wildcard {
            return Err(invalid(arm.span, "arm after wildcard is unreachable"));
        }
        let mut ranges = Vec::new();
        for pattern in &arm.patterns {
            let (lo, hi) = match pattern {
                Pattern::Wildcard => {
                    if arm.patterns.len() != 1 {
                        return Err(invalid(arm.span, "wildcard cannot appear in OR-pattern"));
                    }
                    wildcard = arm.guard.is_none();
                    continue;
                }
                Pattern::Value(value) => {
                    let value = endpoint(value, arm.span)?;
                    (value, value)
                }
                Pattern::Variant(pattern) => {
                    let value = pattern.scalar().ok_or_else(|| {
                        invalid(arm.span, "a payload pattern requires an enum scrutinee")
                    })?;
                    let value = endpoint(&value, arm.span)?;
                    (value, value)
                }
                Pattern::Range(lo, hi, inclusive) => (
                    endpoint(lo, arm.span)?,
                    endpoint(hi, arm.span)? - i128::from(!inclusive),
                ),
            };
            if lo > hi {
                return Err(invalid(
                    arm.span,
                    "match pattern range is empty or inverted",
                ));
            }
            if covered
                .iter()
                .chain(&ranges)
                .any(|&(a, b)| lo <= b && a <= hi)
            {
                return Err(invalid(arm.span, "match patterns overlap"));
            }
            ranges.push((lo, hi));
        }
        if arm.guard.is_none() {
            covered.extend(&ranges);
        }
        out.push(ranges);
    }
    covered.sort_unstable();
    let mut next = min;
    for (lo, hi) in covered {
        if lo != next {
            break;
        }
        next = hi + 1;
    }
    if !wildcard && next != max + 1 {
        return Err(invalid(span, "match is not exhaustive; add a wildcard"));
    }
    Ok(out)
}

pub(crate) fn check_guard(
    arm: &Arm,
    layout: &crate::structs::StructLayout,
    locals: &crate::const_fn_check::Locals,
) -> Result<(), Diagnostic> {
    if let Some(guard) = &arm.guard {
        let ty = crate::const_fn_check::expr(guard, layout, locals, 0)?;
        crate::const_fn_types::check_condition(&ty, arm.span)?;
    }
    Ok(())
}

impl Evaluator<'_> {
    pub(crate) fn guard_holds(&mut self, arm: &Arm) -> Result<bool, Diagnostic> {
        let Some(guard) = &arm.guard else {
            return Ok(true);
        };
        let value = self.expr(guard)?;
        let (ty, bits) = parts(&value, arm.span)?;
        if ty.is_some_and(|t| t != ScalarType::Bool && t != ScalarType::Word) {
            return Err(invalid(arm.span, "condition requires bool or word"));
        }
        Ok(bits != 0)
    }

    pub(crate) fn scalar_arm<'b>(
        &mut self,
        arms: &'b [Arm],
        value: &crate::const_expr::ConstValue,
        span: Span,
    ) -> Result<Option<&'b Arm>, Diagnostic> {
        let ty = scalar(value, span)?;
        let intervals = intervals(arms, ty, self, span)?;
        let value = integer(value, span)?;
        for (arm, ranges) in arms.iter().zip(intervals) {
            self.step(span)?;
            if (ranges.is_empty() || ranges.iter().any(|&(lo, hi)| lo <= value && value <= hi))
                && self.guard_holds(arm)?
            {
                return Ok(Some(arm));
            }
        }
        Ok(None)
    }
}

pub(crate) fn scalar(
    value: &crate::const_expr::ConstValue,
    span: Span,
) -> Result<ScalarType, Diagnostic> {
    let (ty, _) = parts(value, span)?;
    if let Some(ty) = ty {
        return Ok(ty);
    }
    let n = integer(value, span)?;
    Ok(if n < i128::from(i32::MIN) {
        ScalarType::I64
    } else if n < 0 {
        ScalarType::I32
    } else if n > i128::from(u32::MAX) {
        ScalarType::U64
    } else {
        ScalarType::U32
    })
}
