#![doc = "Source-ordered host layouts for Recant's runtime word representation."]

use crate::engine::Cst;
use crate::grammar::Rule;
use crate::host_layout_records::{
    array_kind, borrowed_records, host_record, tuple_host_names, used_records,
};
use crate::lexer::Token;
use crate::read::{Reader, kids};
use crate::read_decl::header_kids;
use crate::structs::{self, TopDecl};
use recant_ast::diag::{Code, Diagnostic};
use recant_ast::span::Span;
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
    let file = crate::file_context::FileContext::new(path, &|p| std::fs::read_to_string(p))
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
    let file = crate::file_context::FileContext::new(path, read).map_err(|d| vec![d])?;
    read_with(src, Some(&file), true, cpp)
}

fn read_with(
    src: &str,
    file: Option<&crate::file_context::FileContext<'_>>,
    tagged_enums: bool,
    cpp: bool,
) -> Result<Layout, Vec<Diagnostic>> {
    crate::imports_span::Origins::around(|origins| {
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
            initial = crate::imports_decls::resolve_module_decls(&mut modules, &mut errors);
            *origins = crate::imports_span::Origins::of(&modules);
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
        initial.aliases = crate::type_alias::prepare(&mut tree, &mut tokens, &mut initial)
            .map_err(|d| vec![d])?;
        let import_span = imports.first().map(|(_, s, _)| *s).unwrap_or_default();
        let (mut out, _) = from_prepared(
            &tokens,
            &tree,
            initial,
            borrowed_imports,
            import_span,
            LayoutFlags {
                tagged_enums,
                cpp,
                capture_consts: false,
            },
        )?;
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
    })
}

#[doc = "Capture a tagged host layout and optional root constants from an already-parsed CST and imported module set without re-parsing."]
pub(crate) fn capture(
    file: Option<&crate::file_context::FileContext<'_>>,
    tokens: &[Token],
    tree: &Cst,
    initial: &structs::StructLayout,
    modules: &[crate::imports_load::LoadedModule],
) -> Option<crate::contracts::CapturedHost> {
    let file = file.filter(|f| f.capture_layout)?;
    if !initial.bad_types.is_empty()
        || !initial.bad_consts.is_empty()
        || !initial.bad_vars.is_empty()
    {
        return None;
    }
    let mut borrowed_imports = HashSet::new();
    for module in modules {
        borrowed_imports.extend(borrowed_records(
            &kids(&module.cst, Rule::Procedure),
            &module.tokens,
            &module.visible_layout,
        ));
    }
    match from_prepared(
        tokens,
        tree,
        initial.clone(),
        borrowed_imports,
        Span::default(),
        LayoutFlags {
            tagged_enums: true,
            cpp: file.layout_cpp,
            capture_consts: file.capture_consts,
        },
    ) {
        Ok((layout, typed_consts)) => Some(crate::contracts::CapturedHost {
            layout: Ok(layout),
            typed_consts,
        }),
        Err(mut ds) => {
            crate::imports_span::Origins::of(modules).name_all(&mut ds);
            Some(crate::contracts::CapturedHost {
                layout: Err(ds),
                typed_consts: Vec::new(),
            })
        }
    }
}

struct LayoutFlags {
    tagged_enums: bool,
    cpp: bool,
    capture_consts: bool,
}

fn from_prepared(
    tokens: &[Token],
    tree: &Cst,
    initial: structs::StructLayout,
    borrowed_imports: HashSet<String>,
    import_span: Span,
    flags: LayoutFlags,
) -> Result<(Layout, Vec<crate::const_typed::TypedConst>), Vec<Diagnostic>> {
    let LayoutFlags {
        tagged_enums,
        cpp,
        capture_consts,
    } = flags;
    let imported_names: HashSet<String> = initial.types.keys().cloned().collect();
    let reader = Reader::new(tokens);
    let decls = header_kids(tree, Rule::Declaration)
        .into_iter()
        .map(|d| reader.top_decl(d))
        .collect::<Result<Vec<_>, _>>()
        .map_err(|d| vec![d])?;
    let proc_csts = kids(tree, Rule::Procedure);
    let reserved = reader
        .collect_param_names(&proc_csts)
        .map_err(|d| vec![d])?;
    let mut errors = Vec::new();
    let (_, arrays, mut layout) = structs::build_decls(&decls, &reserved, initial, &mut errors);
    crate::const_word::validate_aliases(&layout, &mut errors);
    crate::record_arrays::prepare_params(tree, tokens, &mut layout, &mut errors);
    if !errors.is_empty()
        || !layout.bad_vars.is_empty()
        || !layout.bad_types.is_empty()
        || !layout.bad_consts.is_empty()
    {
        return Err(errors);
    }
    let typed_consts = if capture_consts {
        crate::const_values::extract_typed(&decls, &layout)
    } else {
        Vec::new()
    };
    let mut borrowed_types = borrowed_records(&proc_csts, tokens, &layout);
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
                let Some(inst) = layout.instances.get(&name.text) else {
                    return Err(errors);
                };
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
                let Some(arr) = arrays.arrays.get(&name.text) else {
                    return Err(errors);
                };
                let Some(dims) = layout.array_dims.get(&name.text) else {
                    return Err(errors);
                };
                let len = arr.len;
                out.array_leaves
                    .push((name.text.clone(), name.text.clone(), len));
                (name.clone(), array_kind(dims, elem_ty.name()))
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
    Ok((out, typed_consts))
}
