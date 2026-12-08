use crate::const_enum_check::field_type;
use crate::const_enum_types::{bare, decode, fields, is_enum, owner_key, unknown, variant};
use crate::const_expr::{ConstExpr, ConstValue};
use crate::const_fn::invalid;
use crate::const_fn_check::{ExprType, Locals};
use crate::const_fn_eval::Evaluator;
use crate::const_fn_match::{Arm, Pattern};
use crate::engine::Cst;
use crate::enums::{Variant, VariantFields};
use crate::grammar::Rule;
use crate::read::{Reader, kids};
use crate::structs::StructLayout;
use recant_ast::ast::Name;
use recant_ast::diag::Diagnostic;
use recant_ast::span::Span;
use std::collections::HashSet;

#[derive(Clone, Debug)]
pub(crate) struct VariantPattern {
    ty: Name,
    variant: Name,
    payload: Payload,
    span: Span,
}

#[derive(Clone, Debug)]
enum Payload {
    Unit,
    Tuple(Vec<Name>),
    Record(Vec<Name>, bool),
}

#[derive(Default)]
pub(crate) struct ArmPlan {
    tags: Vec<u32>,
    wildcard: bool,
    bindings: Vec<(Name, usize)>,
}

impl Reader<'_> {
    pub(crate) fn const_variant_pattern(
        &self,
        alternative: &Cst,
    ) -> Result<Option<VariantPattern>, Diagnostic> {
        let Some(tag) = kids(alternative, Rule::VariantTag).first().copied() else {
            return Ok(None);
        };
        let (ty, variant) = self.variant_tag(tag)?;
        let names = |node: &Cst| {
            kids(node, Rule::Identifier)
                .into_iter()
                .map(|n| self.name(n))
                .collect::<Result<Vec<_>, _>>()
        };
        let record = alternative
            .kids
            .iter()
            .find(|n| matches!(n.rule, Rule::ModernRecordPattern | Rule::RecordPattern));
        let payload = if let Some(tuple) = kids(alternative, Rule::TuplePattern).first() {
            Payload::Tuple(names(tuple)?)
        } else if let Some(record) = record {
            Payload::Record(
                names(record)?,
                !kids(record, Rule::ExclusiveRange).is_empty(),
            )
        } else {
            Payload::Unit
        };
        Ok(Some(VariantPattern {
            ty,
            variant,
            payload,
            span: self.span(alternative),
        }))
    }
}

impl VariantPattern {
    pub(crate) fn scalar(&self) -> Option<ConstExpr> {
        matches!(self.payload, Payload::Unit)
            .then(|| ConstExpr::Variant(self.ty.clone(), self.variant.clone()))
    }

    pub(crate) fn names(&self) -> impl Iterator<Item = &Name> {
        let names: &[Name] = match &self.payload {
            Payload::Unit => &[],
            Payload::Tuple(names) | Payload::Record(names, _) => names,
        };
        names.iter().filter(|name| name.text != "_")
    }

    fn bind(&self, found: &Variant) -> Result<Vec<(Name, usize)>, Diagnostic> {
        let member = &found.name;
        let error = |message: String| Err(invalid(self.span, message));
        let bound: Vec<(Name, usize)> = match (&self.payload, &found.fields) {
            (Payload::Unit, VariantFields::Unit) => Vec::new(),
            (Payload::Unit, _) => {
                return error(format!(
                    "variant `{member}` has a payload; match it with a payload pattern"
                ));
            }
            (_, VariantFields::Unit) => {
                return error(format!("unit variant `{member}` has no payload"));
            }
            (Payload::Tuple(names), VariantFields::Tuple(fields)) => {
                if names.len() != fields.len() {
                    return error(format!(
                        "variant `{member}` has {} payload values, the pattern has {}",
                        fields.len(),
                        names.len()
                    ));
                }
                names.iter().cloned().zip(0..).collect()
            }
            (Payload::Record(names, rest), VariantFields::Record(fields)) => {
                let mut seen = HashSet::new();
                let mut bound = Vec::new();
                for name in names {
                    let index = fields
                        .iter()
                        .position(|(field, _)| field == &name.text)
                        .filter(|_| seen.insert(&name.text))
                        .ok_or_else(|| {
                            invalid(
                                name.span,
                                format!("duplicate or unknown variant field `{}`", name.text),
                            )
                        })?;
                    bound.push((name.clone(), index));
                }
                if !rest && let Some((missing, _)) = fields.iter().find(|(f, _)| !seen.contains(f))
                {
                    return error(format!(
                        "missing variant field `{missing}`; use `..` to discard"
                    ));
                }
                bound
            }
            (Payload::Tuple(_), _) => {
                return error(format!(
                    "record variant `{member}` requires a `{{ }}` pattern"
                ));
            }
            (Payload::Record(..), _) => {
                return error(format!("tuple variant `{member}` requires a `( )` pattern"));
            }
        };
        let mut seen = HashSet::new();
        let mut out = Vec::new();
        for (name, index) in bound {
            if name.text == "_" {
                continue;
            }
            if !seen.insert(name.text.clone()) {
                return Err(invalid(
                    name.span,
                    format!("duplicate payload binding `{}`", name.text),
                ));
            }
            out.push((name, index));
        }
        Ok(out)
    }
}

pub(crate) fn plan(
    arms: &[Arm],
    key: &str,
    layout: &StructLayout,
    span: Span,
) -> Result<Vec<ArmPlan>, Diagnostic> {
    let variants = layout
        .types
        .get(key)
        .and_then(|def| def.variants.as_ref())
        .ok_or_else(|| invalid(span, "match requires a declared enum"))?;
    let mut covered = HashSet::<u32>::new();
    let mut wildcard = false;
    let mut out = Vec::new();
    for arm in arms {
        if wildcard {
            return Err(invalid(arm.span, "arm after wildcard is unreachable"));
        }
        let mut entry = ArmPlan::default();
        for pattern in &arm.patterns {
            match pattern {
                Pattern::Wildcard => {
                    if arm.patterns.len() != 1 {
                        return Err(invalid(arm.span, "wildcard cannot appear in OR-pattern"));
                    }
                    wildcard = arm.guard.is_none();
                    entry.wildcard = true;
                }
                Pattern::Variant(pattern) => {
                    let owner = owner_key(layout, &pattern.ty.text);
                    if owner.as_deref() != Some(key) {
                        return Err(foreign(pattern, key));
                    }
                    let found = variant(layout, key, &pattern.variant.text)
                        .ok_or_else(|| unknown(key, &pattern.variant.text, pattern.span))?;
                    let bindings = pattern.bind(found.variant)?;
                    if arm.patterns.len() != 1 && !bindings.is_empty() {
                        return Err(invalid(
                            pattern.span,
                            "an OR-pattern cannot bind payload values",
                        ));
                    }
                    if covered.contains(&found.tag) || entry.tags.contains(&found.tag) {
                        return Err(invalid(
                            pattern.span,
                            format!(
                                "variant `{}` is already matched; this pattern is unreachable",
                                pattern.variant.text
                            ),
                        ));
                    }
                    entry.tags.push(found.tag);
                    entry.bindings = bindings;
                }
                _ => {
                    return Err(invalid(
                        arm.span,
                        format!("a match on enum `{}` requires variant patterns", bare(key)),
                    ));
                }
            }
        }
        if arm.guard.is_none() {
            covered.extend(&entry.tags);
        }
        out.push(entry);
    }
    if !wildcard && covered.len() != variants.len() {
        let missing = variants
            .iter()
            .enumerate()
            .filter(|(tag, _)| !covered.contains(&(*tag as u32)))
            .map(|(_, v)| v.name.as_str())
            .collect::<Vec<_>>()
            .join(", ");
        return Err(invalid(
            span,
            format!("match is missing variants {missing}; cover them or add a wildcard"),
        ));
    }
    Ok(out)
}

pub(crate) fn tag_arms(
    arms: &[Arm],
    scrutinee: &ExprType,
    layout: &StructLayout,
) -> Result<(), Diagnostic> {
    let ExprType::Tag(key) = scrutinee else {
        return Ok(());
    };
    for pattern in arms.iter().flat_map(|arm| &arm.patterns) {
        if let Pattern::Variant(pattern) = pattern
            && owner_key(layout, &pattern.ty.text).is_some_and(|owner| owner != *key)
        {
            return Err(foreign(pattern, key));
        }
    }
    Ok(())
}

fn foreign(pattern: &VariantPattern, key: &str) -> Diagnostic {
    invalid(
        pattern.span,
        format!(
            "pattern `{}::{}` is not a variant of the matched enum `{}`",
            bare(&pattern.ty.text),
            pattern.variant.text,
            bare(key)
        ),
    )
}

pub(crate) fn arm_locals(
    arms: &[Arm],
    key: &str,
    layout: &StructLayout,
    locals: &Locals,
    span: Span,
) -> Result<Vec<Locals>, Diagnostic> {
    let variants = layout.types.get(key).and_then(|def| def.variants.as_ref());
    plan(arms, key, layout, span)?
        .into_iter()
        .map(|entry| {
            let mut inner = locals.clone();
            let found = entry
                .tags
                .first()
                .and_then(|tag| variants?.get(*tag as usize));
            for (name, index) in &entry.bindings {
                if matches!(name.text.as_str(), "m" | "self") || locals.contains_key(&name.text) {
                    return Err(invalid(
                        name.span,
                        format!("payload binding `{}` shadows a constant binding", name.text),
                    ));
                }
                let field = found
                    .and_then(|found| fields(found).get(*index).map(|(_, field)| *field))
                    .ok_or_else(|| invalid(name.span, "invalid enum payload"))?;
                inner.insert(
                    name.text.clone(),
                    (field_type(field, layout, name.span)?, false),
                );
            }
            Ok(inner)
        })
        .collect()
}

impl Evaluator<'_> {
    pub(crate) fn enum_arm<'b>(
        &mut self,
        arms: &'b [Arm],
        value: &ConstValue,
        span: Span,
    ) -> Result<Option<(&'b Arm, Vec<String>)>, Diagnostic> {
        let layout = self.layout;
        let ConstValue::Record(key, _) = value else {
            return Ok(None);
        };
        if !is_enum(key) {
            return Ok(None);
        }
        let plans = plan(arms, key, layout, span)?;
        let decoded = decode(layout, value).ok_or_else(|| invalid(span, "invalid enum value"))?;
        for (arm, entry) in arms.iter().zip(plans) {
            self.step(span)?;
            if !entry.wildcard && !entry.tags.contains(&decoded.tag) {
                continue;
            }
            let mut bound = Vec::new();
            if !entry.bindings.is_empty() {
                let payload = decoded.payload(layout, span)?;
                for (name, index) in entry.bindings {
                    self.bind(&name, payload[index].clone(), false)?;
                    bound.push(name.text);
                }
            }
            let holds = self.guard_holds(arm);
            if !matches!(holds, Ok(true)) {
                self.unbind(bound);
                holds?;
                continue;
            }
            return Ok(Some((arm, bound)));
        }
        Err(invalid(span, "match has no matching arm"))
    }

    pub(crate) fn unbind(&mut self, names: Vec<String>) {
        for name in names {
            self.locals.remove(&name);
        }
    }
}
