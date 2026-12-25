use crate::engine::Cst;
use crate::grammar::Rule;
use crate::match_indexed::{Guard, guarded};
use crate::match_stmt::pattern;
use crate::params::{RawStmt, VarKind};
use crate::read::{Reader, kids};
use crate::resolve_path::PathTarget;
use crate::scoped::desugar;
use crate::wide64;
use recant_ast::ast::{BinOp, Name, UpdateOp};
use recant_ast::diag::Diagnostic;

impl Reader<'_> {
    pub(crate) fn retag(&self, node: &Cst) -> Result<Vec<RawStmt>, Diagnostic> {
        let span = self.span(node);
        if let Some(element) = kids(node, Rule::ArrayElement).first() {
            let mut source = self
                .array_path(element)
                .map_err(|_| pattern(span, "retag requires a field of a record array"))?;
            let target = self.locals.borrow_mut().arg_place(source.clone());
            if !kids(element, Rule::Identifier).is_empty()
                && !matches!(
                    target.kind,
                    VarKind::GlobalStruct(_) | VarKind::StructParam(_)
                )
            {
                return Err(pattern(span, "retag requires an enum element"));
            }
            source.push(Name {
                text: "tag".into(),
                span,
            });
            let (subject, swaps, slots) = self.indexed_argument(element, element, true)?;
            let body = self.retag_place(node, vec![subject.name.clone()], Some(source))?;
            let flag = self.locals.borrow_mut().fresh_temp("$retag_check", span);
            let checks = &body[..slots.len()];
            let mut out = crate::retag_indexed::preflight(&swaps, checks, &flag, span);
            let mut post = checks.to_vec();
            post[0] = body.last().expect("exit tag check").clone();
            let after = crate::retag_indexed::preflight(&swaps, &post, &flag, span);
            let guard = Guard::Indexed {
                subject,
                slots: slots.clone(),
            };
            out.extend(guarded(swaps, body, slots, guard, span));
            out.extend(after);
            return Ok(out);
        }
        let [place] = kids(node, Rule::Place)[..] else {
            return Err(self.odd(node));
        };
        self.retag_place(node, self.place(place)?, None)
    }

    fn retag_place(
        &self,
        node: &Cst,
        mut path: Vec<Name>,
        source: Option<Vec<Name>>,
    ) -> Result<Vec<RawStmt>, Diagnostic> {
        let span = self.span(node);
        let subject = self.locals.borrow_mut().arg_place(path.clone());
        let (VarKind::GlobalStruct(ty) | VarKind::StructParam(ty)) = subject.kind else {
            return Err(pattern(span, "retag requires an enum variable"));
        };
        let [from, to] = kids(node, Rule::VariantTag)[..] else {
            return Err(self.odd(node));
        };
        let (from_ty, from_variant) = self.variant_tag(from)?;
        let (to_ty, to_variant) = self.variant_tag(to)?;
        let mut locals = self.locals.borrow_mut();
        let definition = locals
            .structs
            .types
            .get(&ty)
            .filter(|d| d.variants.is_some() && !d.has_arrays)
            .ok_or_else(|| pattern(span, "retag requires an enum variable"))?;
        let words = definition.fields.len() - 1;
        let tag_value = |owner: &Name, variant: &Name| {
            crate::enums::tag(&locals.structs, owner, variant)
                .filter(|_| owner.text == ty)
                .ok_or_else(|| crate::enums::unknown_variant(owner, variant))
        };
        let from = tag_value(&from_ty, &from_variant)?;
        let to = tag_value(&to_ty, &to_variant)?;
        if from == to {
            return Err(pattern(span, "retag requires two different variants"));
        }
        let place = crate::resolve_path::path_text(&path);
        path.push(Name {
            text: "tag".into(),
            span,
        });
        let (tag, _) = locals.write_place(path.clone());
        if locals.is_secret(&tag.text) {
            let shown = match source {
                Some(source) => {
                    let (array, _) = locals.array_place(source);
                    Name {
                        text: locals.shown(&array.text),
                        span: tag.span,
                    }
                }
                None => Name {
                    text: place,
                    span: tag.span,
                },
            };
            locals.secret_control(&Some(shown), "the tag of this retag");
        }
        let mut payload = Vec::new();
        for word in 0..words {
            path.last_mut().expect("tag path").text = format!("p{word}");
            let PathTarget::Scalar { name, .. } = locals.resolve_field_path(&path, true) else {
                return Err(pattern(span, "retag payload word could not be resolved"));
            };
            payload.push(desugar::zero(&name, span));
        }
        let check = |value| {
            desugar::assert(
                wide64::bin(BinOp::Eq, wide64::var(&tag), wide64::lit(value, span), span),
                span,
            )
        };
        let mut out = vec![check(from)];
        out.extend(payload.iter().cloned());
        out.push(desugar::update(
            UpdateOp::Xor,
            &tag,
            wide64::lit(from ^ to, span),
            span,
        ));
        out.extend(payload);
        out.push(check(to));
        Ok(out)
    }
}

pub(crate) fn collect_types(
    node: &Cst,
    tokens: &[crate::lexer::Token],
    layout: &crate::structs::StructLayout,
    out: &mut Vec<String>,
) {
    if node.rule == Rule::RetagStatement {
        for variant in kids(node, Rule::VariantTag) {
            if let Some(id) = kids(variant, Rule::Identifier).first()
                && let Ok(name) = Reader::new(tokens).name(id)
            {
                let owner = match layout.aliases.get(&name.text) {
                    Some(crate::type_alias::Alias {
                        kind: crate::type_alias::AliasKind::Named(target, true),
                        ..
                    }) => target,
                    _ => &name.text,
                };
                out.push(crate::enums::type_key(owner));
            }
        }
    }
    for child in &node.kids {
        collect_types(child, tokens, layout, out);
    }
}
