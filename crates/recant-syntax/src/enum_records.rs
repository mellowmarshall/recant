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
            let id = crate::impl_methods::token(tokens, Identifier, &name, span);
            child.rule = ModernNamedType;
            child.kids = vec![id];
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
    let mut instance = StructInstance {
        type_name: ty.to_owned(),
        scalars: HashMap::new(),
        arrays: HashMap::new(),
        sub_structs: HashMap::new(),
        ordered_slots: Vec::new(),
        ordered_arrays: Vec::new(),
    };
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
        if declared_secret || locals.is_secret(&name.text) {
            secret.push(member.clone());
        }
        instance.scalars.insert(member.clone(), name.text.clone());
        instance.ordered_slots.push(name.text.clone());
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
                instance
                    .scalars
                    .insert(format!("{member}{lane}"), word.text.clone());
            }
            instance.ordered_slots.push(high.text.clone());
            locals.arm_word_pairs.push([name, high]);
        }
        offset += scalar.words() as usize;
    }
    let key = format!(
        "{}__payload_{}",
        path.iter()
            .map(|n| n.text.as_str())
            .collect::<Vec<_>>()
            .join("_"),
        binding.span.start
    );
    locals.structs.instances.insert(key.clone(), instance);
    locals.structs.vars.insert(key.clone());
    let arg = crate::params::Arg {
        indexed: None,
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
