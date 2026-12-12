use super::input::split_top;
use super::session::{Defs, EXPR};
use recant_ast::contracts::Region;
use recant_ast::diag::Diagnostic;
use recant_mir::ir::Module;
use recant_mir::lower::lower_contracted;
use recant_mir::{park, wf};
use recant_syntax::const_typed::ConstShape;
use std::collections::HashMap;
use std::path::Path;

pub(super) struct Built {
    pub(super) module: Module,
    pub(super) words: Vec<String>,
    pub(super) arrays: Vec<Region>,
    pub(super) origins: HashMap<String, String>,
    pub(super) layout: Option<recant_syntax::contracts::CapturedLayout>,
}

impl Built {
    pub(super) fn msize(&self) -> usize {
        self.arrays
            .iter()
            .map(|a| (a.base + a.len) as usize)
            .max()
            .unwrap_or(0)
    }
}

pub(super) fn diagnostics(ds: &[Diagnostic]) -> String {
    ds.iter()
        .map(|d| format!("{} {}: {}", d.code.id(), d.code.name(), d.message))
        .collect::<Vec<_>>()
        .join("\n")
}

pub(super) fn build(path: &Path, src: &str) -> Result<Built, String> {
    build_with_layout(path, src, false)
}

fn build_with_layout(path: &Path, src: &str, with_layout: bool) -> Result<Built, String> {
    let fail = |ds: Vec<Diagnostic>| diagnostics(&ds);
    let (parsed, layout, _) =
        recant_syntax::contracts::parse_file_with_layout_result(path, src, with_layout)
            .map_err(fail)?;
    let (module, map) = lower_contracted(&parsed).map_err(fail)?;
    let checked = wf::check_links(&module)
        .map_err(|_| "the lowered R-MIR is not well formed (a compiler bug)".to_string())?;
    let ds = park::diagnostics_links(&checked, &map);
    if !ds.is_empty() {
        return Err(fail(ds));
    }
    let words = module.vars[..parsed.declared.min(module.vars.len())].to_vec();
    Ok(Built {
        module,
        words,
        arrays: parsed.arrays,
        origins: parsed.origins,
        layout,
    })
}

pub(super) fn defs(d: &Defs) -> Result<Built, String> {
    build(&d.path(), &d.source(None, None))
}

pub(super) fn defs_with_layout(d: &Defs) -> Result<Built, String> {
    build_with_layout(&d.path(), &d.source(None, None), true)
}

fn read_import(path: &Path) -> std::io::Result<String> {
    std::fs::read_to_string(path)
}

const MAX_ANNOTATION_DEPTH: usize = 8;

fn bracketed(expr: &str) -> Option<&str> {
    let bytes = expr.as_bytes();
    if bytes.first() != Some(&b'[') || bytes.last() != Some(&b']') {
        return None;
    }
    let mut depth = 0usize;
    let mut string = false;
    let mut escape = false;
    for (i, &b) in bytes.iter().enumerate() {
        if string {
            if escape {
                escape = false;
            } else if b == b'\\' {
                escape = true;
            } else if b == b'"' {
                string = false;
            }
            continue;
        }
        match b {
            b'"' => string = true,
            b'[' => depth += 1,
            b']' => {
                depth = depth.checked_sub(1)?;
                if depth == 0 {
                    return (i + 1 == bytes.len()).then_some(&expr[1..bytes.len() - 1]);
                }
            }
            _ => {}
        }
    }
    None
}

fn is_default_u32(mut ty: &str) -> bool {
    while let Some(inner) = ty.strip_prefix('[').and_then(|s| s.strip_suffix(']')) {
        let Some((elem, _)) = inner.rsplit_once(';') else {
            return false;
        };
        ty = elem.trim();
    }
    ty == "u32"
}

fn infer_element(d: &Defs, items: &[String], depth: usize) -> Option<String> {
    let mut explicit: Option<String> = None;
    let mut fallback: Option<String> = None;
    for item in items {
        let item = item.trim();
        if item.is_empty() {
            continue;
        }
        let ty = if bracketed(item).is_some() {
            annotation(d, item, depth + 1)?
        } else if let Ok((_, Some(shape))) = typed_at(d, item, depth + 1) {
            super::inspect::shape(&shape)
        } else {
            return None;
        };
        if !is_default_u32(&ty) {
            if explicit.as_ref().is_some_and(|prev| prev != &ty) {
                return None;
            }
            explicit = Some(ty);
        } else if fallback.is_none() {
            fallback = Some(ty);
        }
    }
    explicit.or(fallback)
}

fn annotation(d: &Defs, expr: &str, depth: usize) -> Option<String> {
    if depth >= MAX_ANNOTATION_DEPTH {
        return None;
    }
    let expr = expr.trim();
    if let Some(inner) = bracketed(expr) {
        let semi = split_top(inner, ';');
        let (items, len) = if semi.len() == 2 {
            (vec![semi[0].clone()], semi[1].trim().to_owned())
        } else {
            let items: Vec<String> = split_top(inner, ',')
                .into_iter()
                .filter(|p| !p.trim().is_empty())
                .collect();
            if items.is_empty() {
                return None;
            }
            let len = items.len().to_string();
            (items, len)
        };
        let element = infer_element(d, &items, depth)?;
        return Some(format!("[{element}; {len}]"));
    }
    let name = expr
        .split_once("::")
        .map(|(n, _)| n)
        .or_else(|| expr.split_once('{').map(|(n, _)| n))?
        .trim();
    d.entries
        .iter()
        .any(|e| e.key.as_deref() == Some(name))
        .then(|| name.to_owned())
}

pub(super) fn eval(d: &Defs, expr: &str) -> Result<String, String> {
    typed(d, expr).map(|(value, _)| value)
}

pub(super) fn typed(d: &Defs, expr: &str) -> Result<(String, Option<ConstShape>), String> {
    typed_at(d, expr, 0)
}

fn typed_at(d: &Defs, expr: &str, depth: usize) -> Result<(String, Option<ConstShape>), String> {
    let plain = format!(" = {expr}");
    match annotation(d, expr, depth) {
        Some(ty) => {
            evaluate(d, &format!(": {ty}{plain}"), expr).or_else(|_| evaluate(d, &plain, expr))
        }
        None => evaluate(d, &plain, expr),
    }
}

fn evaluate(d: &Defs, decl: &str, expr: &str) -> Result<(String, Option<ConstShape>), String> {
    let src = d.source(None, Some(decl));
    let path = d.path();
    let path = path.as_path();
    let src = src.as_str();
    let (values, typed) = recant_syntax::parse::with_concrete(src, move |_, _| {
        recant_syntax::const_values::read_typed(Some(path), src, &read_import)
    })
    .and_then(|r| r)
    .map_err(|ds| diagnostics(&ds))?;
    let value = values
        .get(EXPR)
        .cloned()
        .ok_or_else(|| format!("`{expr}` is not a constant expression"))?;
    let shape = typed.into_iter().find(|t| t.name == EXPR).map(|t| t.shape);
    Ok((value, shape))
}
