use crate::engine::Cst;
use crate::grammar::Rule::*;
use crate::lexer::Token;
use crate::read::{Reader, kids};
use crate::structs::{FieldKind, StructInstance, StructLayout};
use crate::type_alias::{Alias, AliasKind};
use crate::types::ScalarType;
use recant_ast::ast::Name;
use recant_ast::diag::{Code, Diagnostic};
use std::collections::HashMap;

#[derive(Clone)]
pub(crate) enum PayloadType {
    Scalar(ScalarType),
    Record(Name),
}

pub(crate) fn expand_types(
    node: &mut Cst,
    tokens: &mut Vec<Token>,
    aliases: &HashMap<String, Alias>,
) -> Result<(), Diagnostic> {
    for child in &mut node.kids {
        if child.rule != ModernScalarType {
            continue;
        }
        let alias =
            crate::type_alias::read_type(child, &Reader::new(tokens), &mut |name, span| {
                aliases.get(name).cloned().ok_or_else(|| {
                    Diagnostic::new(Code::UnknownStruct, span, format!("unknown type `{name}`"))
                })
            })?;
        if let AliasKind::Named(name, _) = alias.kind {
            let span = Reader::new(tokens).span(child);
            let secret = alias.secret || !kids(child, SecretQualifier).is_empty();
            let id = crate::impl_methods::token(tokens, Identifier, &name, span);
            child.rule = ModernNamedType;
            child.kids = vec![id];
            if secret {
                let qualifier = crate::impl_methods::token(tokens, SecretQualifier, "secret", span);
                child.kids.insert(0, qualifier);
            }
        }
    }
    Ok(())
}

pub(crate) fn payload(reader: &Reader<'_>, node: &Cst) -> Result<(PayloadType, bool), Diagnostic> {
    let secret = !kids(node, SecretQualifier).is_empty();
    if node.rule == ModernNamedType {
        Ok((
            PayloadType::Record(reader.name(kids(node, Identifier)[0])?),
            secret,
        ))
    } else {
        ScalarType::from_rule(node.kids[0].rule)
            .map(|ty| (PayloadType::Scalar(ty), secret))
            .ok_or_else(|| reader.odd(node))
    }
}

pub(crate) fn leaves(
    layout: &StructLayout,
    ty: &str,
    prefix: &str,
    secret: bool,
) -> Option<Vec<(String, ScalarType, bool)>> {
    let def = layout.types.get(ty)?;
    let mut out = Vec::new();
    for field in &def.fields {
        let path = if prefix.is_empty() {
            field.name.clone()
        } else {
            format!("{prefix}.{}", field.name)
        };
        match &field.kind {
            FieldKind::Scalar(ty) => out.push((path, *ty, secret || field.secret)),
            FieldKind::Struct { type_name } => {
                out.extend(leaves(layout, type_name, &path, secret || field.secret)?)
            }
            _ => return None,
        }
    }
    Some(out)
}

pub(crate) fn bind(
    locals: &mut crate::scoped::Locals,
    binding: Name,
    field: &crate::enums::Field,
    path: &[Name],
    ty: &str,
) -> Result<(), Diagnostic> {
    let members = leaves(&locals.structs, ty, "", false).ok_or_else(|| {
        Diagnostic::new(Code::MatchPattern, binding.span, "invalid record payload")
    })?;
    let mut payload = Payload::default();
    let mut offset = field.offset;
    let mut secret = Vec::new();
    let mut param = false;
    for (member, scalar, declared_secret) in members {
        let mut member_path = path.to_vec();
        member_path.last_mut().unwrap().text = format!("p{offset}");
        let crate::resolve_path::PathTarget::Scalar { name, kind, .. } =
            locals.resolve_field_path(&member_path, true)
        else {
            return Err(Diagnostic::new(
                Code::MatchPattern,
                binding.span,
                "cannot resolve record payload",
            ));
        };
        param |= matches!(kind, crate::params::VarKind::ParamField(_));
        let hidden = declared_secret || locals.is_secret(&name.text);
        if hidden {
            secret.push(member.clone());
        }
        payload.word(&member, &name.text, hidden);
        if scalar.is_wide() {
            member_path.last_mut().unwrap().text = format!("p{}", offset + 1);
            let crate::resolve_path::PathTarget::Scalar { name: high, .. } =
                locals.resolve_field_path(&member_path, true)
            else {
                return Err(Diagnostic::new(
                    Code::MatchPattern,
                    binding.span,
                    "cannot resolve record payload high word",
                ));
            };
            for (word, lane) in [&name, &high]
                .into_iter()
                .zip(crate::wide_places::PARAM_LANES)
            {
                payload.word(&format!("{member}{lane}"), &word.text, hidden);
            }
            locals.arm_word_pairs.push([name, high]);
        }
        offset += scalar.words() as usize;
    }
    let stem = format!(
        "{}__payload_{}",
        path.iter()
            .map(|n| n.text.as_str())
            .collect::<Vec<_>>()
            .join("_"),
        binding.span.start
    );
    let key = fresh_key(locals, stem);
    let instance = payload.nest(&locals.structs, ty, &key, "");
    payload.made.push((key.clone(), instance));
    for (sub_key, sub) in payload.made {
        locals.taken.insert(sub_key.clone());
        locals.structs.payloads.insert(sub_key.clone());
        locals.structs.instances.insert(sub_key, sub);
    }
    locals.secret_params.extend(payload.marks);
    locals.structs.vars.insert(key.clone());
    let arg = crate::params::Arg {
        indexed: None,
        range: None,
        dims: Vec::new(),
        borrow: crate::borrow::Borrow::Bare,
        name: Name {
            text: key,
            span: binding.span,
        },
        source: binding.text.clone(),
        kind: if param {
            crate::params::VarKind::StructParam(ty.to_owned())
        } else {
            crate::params::VarKind::GlobalStruct(ty.to_owned())
        },
        secret,
    };
    locals
        .arm_bindings
        .push((binding.text, arg, ScalarType::Word));
    Ok(())
}

fn fresh_key(locals: &crate::scoped::Locals, stem: String) -> String {
    let free = |key: &str| {
        let nested = format!("{key}__");
        locals
            .taken
            .iter()
            .chain(locals.structs.instances.keys())
            .all(|k| k != key && !k.starts_with(&nested))
    };
    let mut key = stem.clone();
    let mut n = 1;
    while !free(&key) {
        n += 1;
        key = format!("{stem}_{n}");
    }
    key
}

#[derive(Default)]
struct Payload {
    words: HashMap<String, String>,
    secret: std::collections::HashSet<String>,
    made: Vec<(String, StructInstance)>,
    marks: Vec<String>,
}

impl Payload {
    fn word(&mut self, rel: &str, word: &str, secret: bool) {
        self.words.insert(rel.to_owned(), word.to_owned());
        if secret {
            self.secret.insert(rel.to_owned());
        }
    }

    fn nest(&mut self, layout: &StructLayout, ty: &str, key: &str, prefix: &str) -> StructInstance {
        let mut instance = StructInstance {
            type_name: ty.to_owned(),
            scalars: HashMap::new(),
            arrays: HashMap::new(),
            sub_structs: HashMap::new(),
            ordered_slots: Vec::new(),
            ordered_arrays: Vec::new(),
        };
        let fields = layout
            .types
            .get(ty)
            .map(|d| d.fields.clone())
            .unwrap_or_default();
        for field in fields {
            let path = match prefix {
                "" => field.name.clone(),
                _ => format!("{prefix}.{}", field.name),
            };
            match &field.kind {
                FieldKind::Scalar(scalar) => {
                    let lanes: &[&str] = if scalar.is_wide() {
                        &[
                            "",
                            crate::wide_places::PARAM_LANES[0],
                            crate::wide_places::PARAM_LANES[1],
                        ]
                    } else {
                        &[""]
                    };
                    for lane in lanes {
                        let Some(word) = self.words.get(&format!("{path}{lane}")).cloned() else {
                            continue;
                        };
                        let rel = format!("{}{lane}", field.name);
                        if self.secret.contains(&format!("{path}{lane}")) {
                            self.marks.push(format!("{key}.{rel}"));
                        }
                        if !scalar.is_wide() || !lane.is_empty() {
                            instance.ordered_slots.push(word.clone());
                        }
                        instance.scalars.insert(rel, word);
                    }
                }
                FieldKind::Struct { type_name } => {
                    let sub_key = format!("{key}__{}", field.name);
                    let child = self.nest(layout, type_name, &sub_key, &path);
                    for (rel, word) in &child.scalars {
                        if self.secret.contains(&format!("{path}.{rel}")) {
                            self.marks.push(format!("{key}.{}.{rel}", field.name));
                        }
                        instance
                            .scalars
                            .insert(format!("{}.{rel}", field.name), word.clone());
                    }
                    for (rel, k) in &child.sub_structs {
                        instance
                            .sub_structs
                            .insert(format!("{}.{rel}", field.name), k.clone());
                    }
                    instance
                        .sub_structs
                        .insert(field.name.clone(), sub_key.clone());
                    instance
                        .ordered_slots
                        .extend(child.ordered_slots.iter().cloned());
                    self.made.push((sub_key, child));
                }
                FieldKind::Array { .. } | FieldKind::Invalid => {}
            }
        }
        instance
    }
}
