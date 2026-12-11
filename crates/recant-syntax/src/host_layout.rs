#![doc = "Source-ordered host layouts for Recant's runtime word representation."]

use crate::borrow::Borrow;
use crate::engine::Cst;
use crate::grammar::Rule;
use crate::lexer::Token;
use crate::read::{Reader, kids};
use crate::read_decl::header_kids;
use crate::structs::{self, FieldKind, TopDecl};
use recant_ast::diag::{Code, Diagnostic};
use std::collections::{HashMap, HashSet};

#[doc = "A field's host representation, before scalar types are erased."]
#[derive(Clone, Debug)]
pub enum Kind {
    #[doc = "A runtime word and its source type spelling."]
    Word(&'static str),
    #[doc = "A fixed array's length and source element type."]
    Array(u32, &'static str),
    #[doc = "A row-major scalar array with outermost axis first."]
    MultiArray(Vec<u32>, &'static str),
    #[doc = "A named record."]
    Record(String),
    #[doc = "A fixed array of host records mapped to core field slices."]
    RecordArray(u32, String),
}

#[doc = "One source field or global declaration."]
#[derive(Clone, Debug)]
pub struct Field {
    #[doc = "The declared name."]
    pub name: String,
    #[doc = "The declared shape."]
    pub kind: Kind,
}

#[doc = "A named record with fields in source order."]
#[derive(Clone, Debug)]
pub struct Record {
    #[doc = "The declared type name."]
    pub name: String,
    #[doc = "The ordered fields."]
    pub fields: Vec<Field>,
}

#[doc = "Exact core locations and host type of a 64-bit scalar."]
#[derive(Clone, Debug)]
pub struct WideScalar {
    #[doc = "Core word names, low word first."]
    pub words: [String; 2],
    #[doc = "Dotted path in the host state."]
    pub path: String,
    #[doc = "Whether the host field uses a signed type."]
    pub signed: bool,
}

#[doc = "Host-visible declarations and their concrete core memory mapping."]
#[derive(Clone, Debug)]
pub struct Layout {
    #[doc = "Record definitions in source order."]
    pub records: Vec<Record>,
    #[doc = "Global fields in source order."]
    pub globals: Vec<Field>,
    #[doc = "Exact lowered core scalar variable name to host dotted path."]
    pub scalar_leaves: Vec<(String, String)>,
    #[doc = "Two-word scalar fields."]
    pub wide_scalars: Vec<WideScalar>,
    #[doc = "Two-word arrays by core key and signedness."]
    pub wide_arrays: Vec<(String, bool)>,
    #[doc = "Dimensions of each lowered scalar array."]
    pub array_dims: HashMap<String, Vec<u32>>,
    #[doc = "Exact lowered core array key, host dotted path, and element count."]
    pub array_leaves: Vec<(String, String, u32)>,
    #[doc = "Array core names and memory regions, in address order."]
    pub arrays: Vec<(String, u32, u32)>,
    #[doc = "Enum types that host records store."]
    pub enums: Vec<crate::host_enums::EnumInfo>,
}

#[doc = "Read layouts with the compiler's declaration and constant resolver. Imports are currently refused."]
pub fn read(src: &str) -> Result<Layout, Vec<Diagnostic>> {
    read_with(src, None, false, false)
}

#[doc = "Read host layouts with file-relative imports and type aliases."]
pub fn read_file(path: &std::path::Path, src: &str) -> Result<Layout, Vec<Diagnostic>> {
    let file = crate::parse::FileContext::new(path, &|p| std::fs::read_to_string(p))
        .map_err(|d| vec![d])?;
    read_with(src, Some(&file), false, false)
}

#[doc = "Read tagged host storage, optionally with C++ compatible qualified type names."]
pub fn read_file_tagged(
    path: &std::path::Path,
    src: &str,
    cpp: bool,
) -> Result<Layout, Vec<Diagnostic>> {
    read_file_tagged_with(path, src, cpp, &|p| std::fs::read_to_string(p))
}

#[doc = "Read tagged host storage using `read` to load imported files."]
pub fn read_file_tagged_with(
    path: &std::path::Path,
    src: &str,
    cpp: bool,
    read: &(dyn Fn(&std::path::Path) -> std::io::Result<String> + Sync),
) -> Result<Layout, Vec<Diagnostic>> {
    let file = crate::parse::FileContext::new(path, read).map_err(|d| vec![d])?;
    read_with(src, Some(&file), true, cpp)
}

fn read_with(
    src: &str,
    file: Option<&crate::parse::FileContext<'_>>,
    tagged_enums: bool,
    cpp: bool,
) -> Result<Layout, Vec<Diagnostic>> {
    let (mut tokens, mut tree) = crate::parse::concrete(src)?;
    let imports = Reader::new(&tokens)
        .import_decls(&tree)
        .map_err(|d| vec![d])?;
    let mut initial = structs::StructLayout::default();
    let mut borrowed_imports = HashSet::new();
    if let Some((_, span, _)) = imports.first() {
        let Some(file) = file else {
            return Err(vec![Diagnostic::new(
                Code::Import,
                *span,
                "imported host layouts require a source file path",
            )]);
        };
        let (mut modules, mut errors) = crate::imports_load::load_graph(file, &imports);
        crate::const_generic_types::prepare(&mut tree, &mut tokens, &mut modules)?;
        crate::const_generic_impls::lower_modules(&mut tree, &mut tokens, &mut modules)?;
        initial = crate::imports_load::resolve_module_decls(&mut modules, &mut errors);
        for module in &modules {
            borrowed_imports.extend(borrowed_records(
                &kids(&module.cst, Rule::Procedure),
                &module.tokens,
                &module.visible_layout,
            ));
        }
        if !errors.is_empty() {
            return Err(errors);
        }
    } else {
        crate::const_generic_types::prepare(&mut tree, &mut tokens, &mut [])?;
        crate::impl_methods::definitions(&mut tree, &mut tokens).map_err(|d| vec![d])?;
    }
    initial.aliases =
        crate::type_alias::prepare(&mut tree, &mut tokens, &mut initial).map_err(|d| vec![d])?;
    let imported_names: HashSet<String> = initial.types.keys().cloned().collect();
    let import_span = imports.first().map(|(_, s, _)| *s).unwrap_or_default();
    let reader = Reader::new(&tokens);
    let decls = header_kids(&tree, Rule::Declaration)
        .into_iter()
        .map(|d| reader.top_decl(d))
        .collect::<Result<Vec<_>, _>>()
        .map_err(|d| vec![d])?;
    let proc_csts = kids(&tree, Rule::Procedure);
    let reserved = reader
        .collect_param_names(&proc_csts)
        .map_err(|d| vec![d])?;
    let mut errors = Vec::new();
    let (_, arrays, mut layout) = structs::build_decls(&decls, &reserved, initial, &mut errors);
    crate::const_word::validate_aliases(&layout, &mut errors);
    crate::record_arrays::prepare_params(&tree, &tokens, &mut layout, &mut errors);
    if !errors.is_empty() {
        return Err(errors);
    }
    let mut borrowed_types = borrowed_records(&proc_csts, &tokens, &layout);
    borrowed_types.extend(borrowed_imports);
    let used_types = used_records(&decls, &borrowed_types, &layout, import_span, true);
    let state_types = used_records(&decls, &HashSet::new(), &layout, import_span, false);
    let mut imported: Vec<_> = imported_names
        .iter()
        .filter(|name| crate::record_arrays::parts(name).is_none())
        .filter(|name| used_types.contains_key(name.as_str()))
        .filter_map(|name| layout.types.get(name).map(|def| (name.as_str(), def)))
        .collect();
    imported.sort_by_key(|(name, def)| (def.depth, *name));
    for (name, def) in imported {
        if !tagged_enums && def.variants.is_some() && !borrowed_types.contains(name) {
            return Err(vec![Diagnostic::new(
                Code::StructKind,
                used_types[name],
                "bindgen does not support tagged enums",
            )]);
        }
    }
    let mut records: Vec<_> = layout
        .types
        .iter()
        .filter(|(name, _)| {
            used_types.contains_key(*name) && crate::record_arrays::parts(name).is_none()
        })
        .collect();
    records.sort_by_key(|(name, def)| (def.depth, *name));
    if cpp {
        let source_order: Vec<_> = decls
            .iter()
            .filter_map(|d| match d {
                TopDecl::StructDef { name, .. } => Some(name.text.clone()),
                TopDecl::EnumDef { name, .. } => Some(crate::enums::type_key(&name.text)),
                _ => None,
            })
            .collect();
        records.sort_by_key(|(name, def)| {
            (
                source_order
                    .iter()
                    .position(|n| n == *name)
                    .map_or(0, |i| i + 1),
                def.depth,
                *name,
            )
        });
    }
    let tuple_names = tuple_host_names(&records, cpp);
    let mut out = Layout {
        records: Vec::new(),
        globals: Vec::new(),
        scalar_leaves: Vec::new(),
        wide_scalars: Vec::new(),
        wide_arrays: Vec::new(),
        array_leaves: Vec::new(),
        array_dims: layout.array_dims.clone(),
        arrays: Vec::new(),
        enums: crate::host_enums::collect(&records, &tuple_names, &layout),
    };
    for d in decls {
        let (name, kind) = match d {
            TopDecl::Const { .. } | TopDecl::ConstFunction(_) | TopDecl::ConstAssert(_) => continue,
            TopDecl::EnumDef { name, variants }
                if !tagged_enums
                    && !borrowed_types.contains(&name.text)
                    && (!crate::enums::unit_only(&variants)
                        || state_types.contains_key(&name.text)
                        || state_types.contains_key(&crate::enums::type_key(&name.text))) =>
            {
                return Err(vec![Diagnostic::new(
                    Code::StructKind,
                    name.span,
                    "bindgen does not support tagged enums",
                )]);
            }
            TopDecl::StructDef { .. } | TopDecl::EnumDef { .. } => continue,
            TopDecl::StructVar { name, .. } => {
                let inst = &layout.instances[&name.text];
                let mut scalars: Vec<_> = inst.scalars.iter().collect();
                scalars.sort_by_key(|(rel, _)| *rel);
                for (rel, core) in scalars {
                    if rel.contains(".$") {
                        continue;
                    }
                    let path =
                        crate::record_array_host::path(&layout, &inst.type_name, &name.text, rel);
                    if let Some(ty) = layout.scalar_types.get(core).filter(|ty| ty.is_wide()) {
                        let words = crate::wide_places::PARAM_LANES
                            .map(|lane| inst.scalars[&format!("{rel}{lane}")].clone());
                        out.wide_scalars.push(WideScalar {
                            words,
                            path,
                            signed: ty.is_signed(),
                        });
                    } else {
                        out.scalar_leaves.push((core.clone(), path));
                    }
                }
                let mut inst_arrays: Vec<_> = inst.arrays.iter().collect();
                inst_arrays.sort_by_key(|(rel, _)| *rel);
                for (rel, (core, len, ty)) in inst_arrays {
                    if ty.is_wide() {
                        out.wide_arrays.push((core.clone(), ty.is_signed()));
                    }
                    out.array_leaves.push((
                        core.clone(),
                        crate::record_array_host::path(&layout, &inst.type_name, &name.text, rel),
                        *len,
                    ));
                }
                (
                    name,
                    crate::record_array_host::kind(&inst.type_name, &tuple_names),
                )
            }
            TopDecl::Array { name, elem_ty, .. } => {
                if elem_ty.is_wide() {
                    out.wide_arrays
                        .push((name.text.clone(), elem_ty.is_signed()));
                }
                let len = arrays.arrays[&name.text].len;
                out.array_leaves
                    .push((name.text.clone(), name.text.clone(), len));
                (
                    name.clone(),
                    array_kind(&layout.array_dims[&name.text], elem_ty.name()),
                )
            }
            TopDecl::Scalar { name, ty, .. } => {
                if ty.is_wide() {
                    out.wide_scalars.push(WideScalar {
                        words: crate::wide_places::core_words(&name).map(|word| word.text),
                        path: name.text.clone(),
                        signed: ty.is_signed(),
                    });
                } else {
                    out.scalar_leaves
                        .push((name.text.clone(), name.text.clone()));
                }
                (name, Kind::Word(ty.name()))
            }
        };
        out.globals.push(Field {
            name: name.text,
            kind,
        });
    }
    out.records = records
        .into_iter()
        .map(|(name, def)| host_record(name, def, &tuple_names))
        .collect();
    out.arrays = arrays
        .arrays
        .into_iter()
        .map(|(name, a)| (name, a.base, a.len * a.elem_ty.words()))
        .collect();
    out.arrays.sort_by_key(|a| a.1);
    let parsed = match file {
        Some(file) => crate::contracts::parse_file_with(file.path, src, file.read),
        None => crate::contracts::parse(src),
    }?;
    for region in parsed.arrays {
        if !out.arrays.iter().any(|(name, _, _)| name == &region.name) {
            out.arrays.push((region.name, region.base, region.len));
        }
    }
    out.arrays.sort_by_key(|a| a.1);
    Ok(out)
}

fn raw_record_name(name: &str, cpp: bool) -> String {
    let bare = name.strip_prefix("enum ").unwrap_or(name);
    let clean = bare
        .strip_prefix('$')
        .map_or_else(|| bare.to_owned(), |rest| format!("m{rest}"));
    clean.replace("::", if cpp { "_" } else { "__" })
}

fn tuple_host_names(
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

fn used_records(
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

fn borrowed_records(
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

fn host_record(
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

fn array_kind(dims: &[u32], ty: &'static str) -> Kind {
    if dims.len() == 1 {
        Kind::Array(dims[0], ty)
    } else {
        Kind::MultiArray(dims.to_vec(), ty)
    }
}
