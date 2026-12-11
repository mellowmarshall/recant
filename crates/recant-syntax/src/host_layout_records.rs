#![doc = "Host record naming, reachability, and field-shape lowering for `host_layout`."]

use crate::borrow::Borrow;
use crate::engine::Cst;
use crate::grammar::Rule;
use crate::host_layout::{Field, Kind, Record};
use crate::lexer::Token;
use crate::read::{Reader, kids};
use crate::structs::{self, FieldKind, TopDecl};
use std::collections::{HashMap, HashSet};

fn raw_record_name(name: &str, cpp: bool) -> String {
    let bare = name.strip_prefix("enum ").unwrap_or(name);
    let clean = bare
        .strip_prefix('$')
        .map_or_else(|| bare.to_owned(), |rest| format!("m{rest}"));
    clean.replace("::", if cpp { "_" } else { "__" })
}

pub(crate) fn tuple_host_names(
    records: &[(&String, &structs::StructDef)],
    cpp: bool,
) -> HashMap<String, String> {
    let mut taken: HashSet<String> = records
        .iter()
        .filter(|(name, _)| crate::tuples::host_name(name).is_none())
        .map(|(name, _)| raw_record_name(name, cpp))
        .collect();
    taken.insert("State".into());
    taken.insert("RecantStop".into());
    let mut names = HashMap::new();
    for (name, _) in records {
        let Some(base) = crate::tuples::host_name(name) else {
            names.insert((*name).clone(), raw_record_name(name, cpp));
            continue;
        };
        let mut candidate = base.clone();
        let mut suffix = 1usize;
        while !taken.insert(candidate.clone()) {
            candidate = format!("{base}_{suffix}");
            suffix += 1;
        }
        names.insert((*name).clone(), candidate);
    }
    names
}

pub(crate) fn record_name(name: &str, tuple_names: &HashMap<String, String>) -> String {
    if let Some(renamed) = tuple_names.get(name) {
        return renamed.clone();
    }
    if let Some(name) = crate::tuples::host_name(name) {
        return name;
    }
    raw_record_name(name, false)
}

pub(crate) fn used_records(
    decls: &[TopDecl],
    borrowed: &HashSet<String>,
    layout: &structs::StructLayout,
    fallback: recant_ast::span::Span,
    defs: bool,
) -> HashMap<String, recant_ast::span::Span> {
    let mut todo: Vec<(String, recant_ast::span::Span)> = borrowed
        .iter()
        .map(|name| (name.clone(), fallback))
        .collect();
    for d in decls {
        match d {
            TopDecl::StructDef { name, .. } if defs => todo.push((name.text.clone(), name.span)),
            TopDecl::StructVar {
                type_name,
                infer_enum,
                ..
            } => todo.push((
                layout.record_key(&type_name.text, *infer_enum).into_owned(),
                type_name.span,
            )),
            _ => {}
        }
    }
    let mut found = HashMap::new();
    while let Some((name, span)) = todo.pop() {
        if let Some(def) = layout.types.get(&name)
            && !found.contains_key(&name)
        {
            if let Some((record, _)) = crate::record_arrays::parts(&name) {
                todo.push((record.to_owned(), span));
            }
            found.insert(name, span);
            todo.extend(def.fields.iter().filter_map(|f| match &f.kind {
                FieldKind::Struct { type_name } => Some((type_name.clone(), span)),
                _ => None,
            }));
        }
    }
    found
}

pub(crate) fn borrowed_records(
    procs: &[&Cst],
    tokens: &[Token],
    layout: &structs::StructLayout,
) -> HashSet<String> {
    let reader = Reader::new(tokens);
    let mut todo: Vec<_> = procs
        .iter()
        .flat_map(|p| kids(p, Rule::ParameterList))
        .flat_map(|p| kids(p, Rule::Parameter))
        .filter(|p| {
            Borrow::read(p) != Borrow::Bare
                || kids(p, Rule::ParameterDeclaration)
                    .first()
                    .and_then(|d| d.kids.first())
                    .and_then(|d| kids(d, Rule::Identifier).last().copied())
                    .is_some_and(|id| reader.name(id).is_ok_and(|n| n.text == "self"))
        })
        .filter_map(|p| kids(p, Rule::ParameterDeclaration).first()?.kids.first())
        .filter_map(|decl| {
            let name = reader
                .name(kids(decl, Rule::Identifier).first()?)
                .ok()?
                .text;
            match decl.rule {
                Rule::StructDeclaration => Some(
                    layout
                        .record_key(&name, crate::read_decl::infer_enum(decl))
                        .into_owned(),
                ),
                Rule::EnumDeclaration => Some(crate::enums::type_key(&name)),
                _ => None,
            }
        })
        .collect();
    for proc in procs {
        crate::local_records::collect_types(proc, tokens, &mut todo);
        crate::retag::collect_types(proc, tokens, layout, &mut todo);
    }
    let mut found = HashSet::new();
    while let Some(name) = todo.pop() {
        if let Some(def) = layout.types.get(&name)
            && found.insert(name.clone())
        {
            if let Some((record, _)) = crate::record_arrays::parts(&name) {
                todo.push(record.to_owned());
            }
            todo.extend(def.fields.iter().filter_map(|f| match &f.kind {
                FieldKind::Struct { type_name } => Some(type_name.clone()),
                _ => None,
            }));
        }
    }
    found
}

pub(crate) fn host_record(
    name: &str,
    def: &structs::StructDef,
    tuple_names: &HashMap<String, String>,
) -> Record {
    Record {
        name: record_name(name, tuple_names),
        fields: def
            .fields
            .iter()
            .map(|f| Field {
                name: crate::tuples::host_field(&f.name),
                kind: match &f.kind {
                    FieldKind::Scalar(t) => Kind::Word(t.name()),
                    FieldKind::Array { dims, elem_ty, .. } => array_kind(dims, elem_ty.name()),
                    FieldKind::Struct { type_name } => {
                        crate::record_array_host::kind(type_name, tuple_names)
                    }
                    FieldKind::Invalid => unreachable!("declarations passed resolution"),
                },
            })
            .collect(),
    }
}

pub(crate) fn array_kind(dims: &[u32], ty: &'static str) -> Kind {
    if dims.len() == 1 {
        Kind::Array(dims[0], ty)
    } else {
        Kind::MultiArray(dims.to_vec(), ty)
    }
}
