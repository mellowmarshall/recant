use super::input::split_top;
use super::session::{Defs, EXPR};
use recant_ast::contracts::Region;
use recant_ast::diag::Diagnostic;
use recant_mir::ir::Module;
use recant_mir::lower::lower_contracted;
use recant_mir::{park, wf};
use recant_syntax::const_typed::ConstShape;
use std::path::Path;

pub(super) struct Built {
    pub(super) module: Module,
    pub(super) words: Vec<String>,
    pub(super) arrays: Vec<Region>,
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
    let fail = |ds: Vec<Diagnostic>| diagnostics(&ds);
    let parsed = recant_syntax::contracts::parse_file(path, src).map_err(fail)?;
    let (module, map) = lower_contracted(&parsed).map_err(fail)?;
    let checked = wf::check(&module)
        .map_err(|_| "the lowered R-MIR is not well formed (a compiler bug)".to_string())?;
    let ds = park::diagnostics(&checked, &map);
    if !ds.is_empty() {
        return Err(fail(ds));
    }
    let words = module.vars[..parsed.declared.min(module.vars.len())].to_vec();
    Ok(Built {
        module,
        words,
        arrays: parsed.arrays,
    })
}

pub(super) fn defs(d: &Defs) -> Result<Built, String> {
    build(&d.path(), &d.source(None, None))
}

fn read_import(path: &Path) -> std::io::Result<String> {
    std::fs::read_to_string(path)
}

fn annotation(d: &Defs, expr: &str) -> Option<String> {
    let expr = expr.trim();
    if let Some(inner) = expr.strip_prefix('[').and_then(|e| e.strip_suffix(']')) {
        let (first, len) = match split_top(inner, ';').as_slice() {
            [e, n] => (e.clone(), n.trim().to_owned()),
            _ => {
                let items = split_top(inner, ',');
                let n = items.iter().filter(|p| !p.trim().is_empty()).count();
                (items[0].clone(), n.to_string())
            }
        };
        let element = match first.trim().starts_with('[') {
            true => annotation(d, &first)?,
            false => "u32".to_owned(),
        };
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
    let plain = format!(" = {expr}");
    match annotation(d, expr) {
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
