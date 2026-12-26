#![doc = "Compact evaluated constants for source tools."]
use crate::const_expr::ConstValue;
use crate::file_context::{FileContext, ReadImport};
use crate::grammar::Rule;
use crate::read::Reader;
use crate::structs::{self, StructLayout};
use crate::types::ScalarType;
use recant_ast::diag::Diagnostic;
use std::collections::{BTreeMap, HashSet};
use std::path::Path;

#[doc = "Evaluate declarations with the compiler resolver and return compact display values."]
#[doc = "The caller must run on the parser stack and check the complete program separately."]
pub fn read(
    path: Option<&Path>,
    src: &str,
    read: &ReadImport<'_>,
) -> Result<BTreeMap<String, String>, Vec<Diagnostic>> {
    let (_, layout) = evaluate(path, src, read)?;
    Ok(format_consts(&layout))
}

pub(crate) fn format_consts(layout: &StructLayout) -> BTreeMap<String, String> {
    layout
        .consts
        .iter()
        .map(|(name, value)| (name.clone(), display(layout, value, 0)))
        .collect()
}

#[doc = "Evaluate the root module's host-exportable constants in source order."]
#[doc = "The caller must run on the parser stack; payload enums, empty arrays, and symbolic values are skipped."]
pub fn typed(
    path: Option<&Path>,
    src: &str,
    read: &ReadImport<'_>,
) -> Result<Vec<crate::const_typed::TypedConst>, Vec<Diagnostic>> {
    read_typed(path, src, read).map(|(_, typed)| typed)
}

#[doc = "Display values by name together with the root module's typed constants."]
pub type ReadTyped = (
    BTreeMap<String, String>,
    Vec<crate::const_typed::TypedConst>,
);

#[doc = "Evaluate declarations once for both [`read`] display values and [`typed`] root constants."]
#[doc = "The caller must run on the parser stack and check the complete program separately."]
pub fn read_typed(
    path: Option<&Path>,
    src: &str,
    read: &ReadImport<'_>,
) -> Result<ReadTyped, Vec<Diagnostic>> {
    let (names, layout) = evaluate(path, src, read)?;
    let values = layout
        .consts
        .iter()
        .map(|(name, value)| (name.clone(), display(&layout, value, 0)))
        .collect();
    let typed = names
        .into_iter()
        .filter_map(|name| {
            let value = layout.consts.get(&name)?;
            crate::const_typed::TypedConst::new(name, value, &layout)
        })
        .collect();
    Ok((values, typed))
}

pub(crate) fn extract_typed(
    decls: &[structs::TopDecl],
    layout: &StructLayout,
) -> Vec<crate::const_typed::TypedConst> {
    decls
        .iter()
        .filter_map(|d| match d {
            structs::TopDecl::Const { name, .. } => {
                let value = layout.consts.get(&name.text)?;
                crate::const_typed::TypedConst::new(name.text.clone(), value, layout)
            }
            _ => None,
        })
        .collect()
}

fn evaluate(
    path: Option<&Path>,
    src: &str,
    read: &ReadImport<'_>,
) -> Result<(Vec<String>, StructLayout), Vec<Diagnostic>> {
    crate::imports_span::Origins::around(|origins| {
        let parsed = crate::parse::parse_tokens(src, true)?;
        let (mut tokens, mut tree) = (parsed.tokens, parsed.tree);
        let imports = Reader::new(&tokens)
            .import_decls(&tree)
            .map_err(|d| vec![d])?;
        let mut errors = Vec::new();
        let mut modules = if let Some(path) = path {
            let file = FileContext::new(path, read).map_err(|d| vec![d])?;
            let (modules, found) = crate::imports_load::load_graph(&file, &imports);
            errors.extend(found);
            modules
        } else {
            Vec::new()
        };
        if !errors.is_empty() {
            return Err(errors);
        }
        crate::const_generic_types::prepare(&mut tree, &mut tokens, &mut modules)?;
        let mut initial = if imports.is_empty() {
            crate::impl_methods::definitions(&mut tree, &mut tokens).map_err(|d| vec![d])?;
            StructLayout::default()
        } else {
            crate::const_generic_impls::lower_modules(&mut tree, &mut tokens, &mut modules)?;
            let layout = crate::imports_decls::resolve_module_decls(&mut modules, &mut errors);
            *origins = crate::imports_span::Origins::of(&modules);
            layout
        };
        initial.aliases = crate::type_alias::prepare(&mut tree, &mut tokens, &mut initial)
            .map_err(|d| vec![d])?;
        let reader = Reader::new(&tokens);
        let decls = crate::read_decl::header_kids(&tree, Rule::Declaration)
            .into_iter()
            .map(|d| reader.top_decl(d))
            .collect::<Result<Vec<_>, _>>()
            .map_err(|d| vec![d])?;
        let names = decls
            .iter()
            .filter_map(|d| match d {
                structs::TopDecl::Const { name, .. } => Some(name.text.clone()),
                _ => None,
            })
            .collect();
        let (_, _, layout) = structs::build_decls(&decls, &HashSet::new(), initial, &mut errors);
        if !errors.is_empty() {
            return Err(errors);
        }
        Ok((names, layout))
    })
}

fn scalar(ty: ScalarType, value: u64) -> String {
    if ty == ScalarType::Bool {
        (value != 0).to_string()
    } else if ty.is_signed() {
        if ty.is_wide() {
            (value as i64).to_string()
        } else {
            (value as i32).to_string()
        }
    } else {
        value.to_string()
    }
}

pub(crate) fn sequence(len: usize, mut item: impl FnMut(usize) -> String) -> String {
    let mut items: Vec<_> = (0..len.min(6)).map(&mut item).collect();
    if len > 6 {
        items.push(format!("... ({len})"));
    }
    items.join(", ")
}

fn array(ty: ScalarType, values: &[u64], dims: &[u32], depth: usize) -> String {
    if depth >= 8 {
        return "...".into();
    }
    let len = dims.first().copied().unwrap_or(0) as usize;
    let stride = values.len().checked_div(len).unwrap_or(0);
    let items = sequence(len, |i| {
        if dims.len() == 1 {
            scalar(ty, values[i])
        } else {
            array(
                ty,
                &values[i * stride..(i + 1) * stride],
                &dims[1..],
                depth + 1,
            )
        }
    });
    format!("[{items}]")
}

pub(crate) fn display(layout: &StructLayout, value: &ConstValue, depth: usize) -> String {
    if depth >= 8 {
        return "...".into();
    }
    if let Some(text) = crate::const_enum_types::display(layout, value, depth) {
        return text;
    }
    match value {
        ConstValue::SymbolicArray(_, Some(length)) => format!("[...; {length}]"),
        ConstValue::SymbolicArray(_, None) => "[...]".into(),
        ConstValue::Word(v) | ConstValue::Tag(_, v) => v.to_string(),
        ConstValue::Wide(v) => v.to_string(),
        ConstValue::Integer(v) => v.to_string(),
        ConstValue::Scalar(ty, v) => scalar(*ty, *v),
        ConstValue::Array(ty, values, dims) => array(*ty, values, dims, depth),
        ConstValue::Bytes(values) => {
            format!("[{}]", sequence(values.len(), |i| values[i].to_string()))
        }
        ConstValue::RecordArray(values) => format!(
            "[{}]",
            sequence(values.len(), |i| display(layout, &values[i], depth + 1))
        ),
        ConstValue::Record(name, fields) => {
            let tuple = name.is_empty() || name.starts_with('(');
            let values = sequence(fields.len(), |i| {
                let (field, value) = &fields[i];
                let value = display(layout, value, depth + 1);
                if tuple {
                    value
                } else {
                    format!("{field}: {value}")
                }
            });
            if tuple {
                format!("({values}{})", if fields.len() == 1 { "," } else { "" })
            } else {
                format!("{name} {{ {values} }}")
            }
        }
    }
}

#[doc = "Evaluate ground call sites, keyed by the callee identifier span, within the constant step limit."]
#[doc = "The caller must run on the parser stack; runtime arguments are silently skipped."]
pub fn call_sites(
    path: Option<&Path>,
    src: &str,
    read: &ReadImport<'_>,
) -> Result<BTreeMap<recant_ast::span::Span, String>, Vec<Diagnostic>> {
    crate::const_call_values::read(path, src, read)
}
