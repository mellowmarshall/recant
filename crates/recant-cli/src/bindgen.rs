#![doc = "Deterministic native host bindings for checked Recant kernels."]

use crate::{exit::Exit, stages};
use recant_mir::ir::{Dir, Expr, Instr, Module, Proc, Value};
use recant_syntax::host_layout::Layout;
use std::collections::{BTreeMap, BTreeSet};

#[path = "bindgen_args.rs"]
pub mod args;
#[path = "bindgen_c.rs"]
mod c;
#[path = "bindgen_c_expr.rs"]
mod c_expr;
#[path = "bindgen_cells.rs"]
mod cells;
#[path = "bindgen_compact.rs"]
mod compact;
#[path = "bindgen_consts.rs"]
mod consts;
#[path = "bindgen_consts_c.rs"]
mod consts_c;
#[path = "bindgen_consts_native.rs"]
mod consts_native;
#[path = "bindgen_consts_script.rs"]
mod consts_script;
#[path = "bindgen_cpp.rs"]
mod cpp;
#[path = "bindgen_cpp_expr.rs"]
mod cpp_expr;
#[path = "bindgen_cpp_layout.rs"]
mod cpp_layout;
#[path = "bindgen_cpp_proc.rs"]
mod cpp_proc;
#[path = "bindgen_go.rs"]
mod go;
#[path = "bindgen_go_expr.rs"]
mod go_expr;
#[path = "bindgen_go_layout.rs"]
mod go_layout;
#[path = "bindgen_go_proc.rs"]
mod go_proc;
#[path = "bindgen_ident.rs"]
mod ident;
#[path = "bindgen_js.rs"]
mod js;
#[path = "bindgen_js_expr.rs"]
mod js_expr;
#[path = "bindgen_js_layout.rs"]
mod js_layout;
#[path = "bindgen_js_proc.rs"]
mod js_proc;
#[path = "bindgen_js_values.rs"]
mod js_values;
#[path = "bindgen_json.rs"]
mod json;
#[path = "bindgen_plan.rs"]
mod plan;
#[path = "bindgen_python.rs"]
mod python;
#[path = "bindgen_python_expr.rs"]
mod python_expr;
#[path = "bindgen_python_layout.rs"]
mod python_layout;
#[path = "bindgen_python_proc.rs"]
mod python_proc;
#[path = "bindgen_rust.rs"]
mod rust;
use cells::Cell;
use json::Status;

#[doc = "Check the kernel, generate its bindings, and write the requested output."]
pub fn command(args: &args::Args) -> Result<Exit, Exit> {
    let name = args.path();
    let src = if args.stdin {
        crate::check_gate::read_stdin()?
    } else {
        stages::read(&args.file)?
    };
    let module = stages::module(name, &src, args.opt)?;
    let path = std::path::Path::new(name);
    let layout = recant_syntax::host_layout::read_file_tagged(path, &src, true).map_err(|ds| {
        stages::report(name, &ds, &src);
        Exit::Diagnostics
    })?;
    let kernel = stages::checked(&module, |_| {
        Kernel::new(&module, layout, &args.name, &args.lang)
            .map_err(|e| stages::fail(Exit::Compile, format!("bindgen: {e}")))
    })?;
    let burn_sites = json::burn_sites(&module);
    let mut stats = json::Stats::of(&module, &kernel);
    if args.zero_burn && burn_sites > 0 {
        return json::report(args, &Status::Refused, burn_sites, &stats);
    }
    let text = if args.lang == "c" {
        c::generate(&kernel)
    } else if args.lang == "rust" {
        rust::generate(&kernel)
    } else if matches!(args.lang.as_str(), "cpp" | "c++") {
        cpp::generate(&kernel)
    } else if args.lang == "go" {
        go::generate(&kernel)
    } else if js::language(&args.lang) {
        js::generate(&kernel, matches!(args.lang.as_str(), "ts" | "typescript"))
    } else {
        python::generate(&kernel)
    };
    let text = if args.consts {
        let exported = exported(path, &src, name)?;
        stats.consts = exported.len();
        consts::attach(text, &exported, &args.lang, &args.name)
    } else {
        text
    };
    stats.text(&text);
    let status = match &args.out {
        Some(path) if args.check => check(path, &text, args.diff)?,
        None => Status::Generated(text),
        Some(path) => {
            std::fs::write(path, text)
                .map_err(|e| stages::fail(Exit::Io, format!("{path}: {e}")))?;
            Status::Written
        }
    };
    json::report(args, &status, burn_sites, &stats)
}

fn check(path: &str, text: &str, diff: bool) -> Result<Status, Exit> {
    let old = match std::fs::read(path) {
        Ok(old) => old,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(Status::Missing),
        Err(e) => return Err(stages::fail(Exit::Io, format!("{path}: {e}"))),
    };
    if old == text.as_bytes() {
        return Ok(Status::UpToDate);
    }
    let line = old
        .split_inclusive(|b| *b == b'\n')
        .zip(text.as_bytes().split_inclusive(|b| *b == b'\n'))
        .take_while(|(a, b)| a == b)
        .count()
        + 1;
    let diff = diff.then(|| recant_fmt::unified_diff(path, &String::from_utf8_lossy(&old), text));
    Ok(Status::OutOfDate { line, diff })
}

fn exported(
    path: &std::path::Path,
    src: &str,
    file: &str,
) -> Result<Vec<recant_syntax::const_typed::TypedConst>, Exit> {
    let read = |p: &std::path::Path| std::fs::read_to_string(p);
    recant_syntax::parse::with_concrete(src, move |_, _| {
        recant_syntax::const_values::typed(Some(path), src, &read)
    })
    .and_then(|r| r)
    .map_err(|ds| {
        stages::report(file, &ds, src);
        Exit::Diagnostics
    })
}

struct Kernel {
    layout: Layout,
    prefix: String,
    ty: String,
    words: Vec<Cell>,
    memory: Vec<Cell>,
    slots: usize,
    funcs: Vec<(usize, Proc)>,
    entry: usize,
}

impl Kernel {
    fn new(m: &Module, mut layout: Layout, prefix: &str, lang: &str) -> Result<Self, String> {
        if matches!(lang, "c" | "rust") {
            ident::rename_state_record(&mut layout);
        }
        if lang == "go" {
            go_layout::validate(&layout)?;
        }
        let python = matches!(lang, "python" | "py");
        if m.has_io() {
            return Err("I/O horizon instructions are not supported in host bindings".into());
        }
        let mut ty = prefix.to_string();
        ty[..1].make_ascii_uppercase();
        if js::language(lang) {
            js_layout::validate(&layout, prefix, &ty)?;
        }
        let mut records = BTreeSet::new();
        for r in &layout.records {
            ident::host_identifier(&r.name, lang)?;
            if !records.insert(&r.name) {
                return Err(format!("duplicate host record name {}", r.name));
            }
            if !python && r.name == "State" {
                return Err("struct State conflicts with the host state type".into());
            }
            if !python && !js::language(lang) && format!("{ty}{}", r.name) == "RecantStop" {
                return Err(format!("struct {} conflicts with RecantStop", r.name));
            }
            for f in &r.fields {
                if matches!(lang, "cpp" | "c++") && f.name == r.name {
                    return Err(format!(
                        "field {} conflicts with its C++ record name",
                        f.name
                    ));
                }
                ident::host_identifier(&f.name, lang)?;
            }
        }
        for f in &layout.globals {
            ident::host_identifier(&f.name, lang)?;
        }
        if matches!(lang, "cpp" | "c++") {
            cpp_layout::validate_guard(&layout, &cpp_layout::guard(prefix))?;
        } else if lang == "c" {
            cpp_layout::validate_guard(&layout, &c::guard(prefix))?;
        }
        let mut scalar = BTreeMap::new();
        for (core, path) in &layout.scalar_leaves {
            if scalar
                .insert(core.as_str(), Cell::word(path.clone()))
                .is_some()
            {
                return Err(format!("duplicate host scalar layout for `{core}`"));
            }
        }
        for field in &layout.wide_scalars {
            for (word, cell) in field
                .words
                .iter()
                .zip(Cell::pair(&field.path, field.signed))
            {
                if scalar.insert(word.as_str(), cell).is_some() {
                    return Err(format!("duplicate host scalar layout for {word}"));
                }
            }
        }
        let mut array_map = BTreeMap::new();
        for (core, path, len) in &layout.array_leaves {
            if array_map
                .insert(core.as_str(), (path.as_str(), *len))
                .is_some()
            {
                return Err(format!("duplicate host array layout for `{core}`"));
            }
        }
        let mut slots = 0;
        let words: Vec<_> = m
            .vars
            .iter()
            .map(|v| {
                scalar.get(v.as_str()).cloned().unwrap_or_else(|| {
                    let path = format!("recant_slots[{slots}]");
                    slots += 1;
                    Cell::word(path)
                })
            })
            .collect();
        if scalar.keys().any(|s| !m.vars.iter().any(|v| v == s)) {
            return Err("host scalar layout does not match R-MIR".into());
        }
        let mut memory = Vec::new();
        for (name, base, len) in &layout.arrays {
            if *base as usize != memory.len() {
                return Err("noncontiguous data memory layout".into());
            }
            if name.starts_with("$local_") && !array_map.contains_key(name.as_str()) {
                memory.extend((0..*len).map(|_| Cell::Zero));
                continue;
            }
            let (path, mapped_len) = array_map
                .get(name.as_str())
                .copied()
                .ok_or("host array layout does not match R-MIR")?;
            let element_path = |mut i: u32| {
                if let Some(dims) = layout.array_dims.get(name).filter(|dims| dims.len() > 1) {
                    let mut indices = Vec::new();
                    for d in dims.iter().rev() {
                        indices.push(i % d);
                        i /= d;
                    }
                    format!(
                        "{path}{}",
                        indices
                            .iter()
                            .rev()
                            .map(|i| format!("[{i}]"))
                            .collect::<String>()
                    )
                } else {
                    array_path(path, i)
                }
            };
            if let Some((_, signed)) = layout.wide_arrays.iter().find(|(key, _)| key == name) {
                if mapped_len.checked_mul(2) != Some(*len) {
                    return Err("host wide array layout does not match R-MIR".into());
                }
                memory.extend((0..mapped_len).flat_map(|i| Cell::pair(&element_path(i), *signed)));
            } else {
                if mapped_len != *len {
                    return Err("host array layout does not match R-MIR".into());
                }
                memory.extend((0..*len).map(|i| Cell::word(element_path(i))));
            }
        }
        if memory.is_empty() && stages::uses_memory(m) {
            return Err("raw data memory needs declared fixed arrays".into());
        }
        let entry = m.procs.len() * 2;
        let mut pending = vec![entry, entry + 1];
        let mut funcs = BTreeMap::new();
        while let Some(id) = pending.pop() {
            if funcs.contains_key(&id) {
                continue;
            }
            let p = if id / 2 == m.procs.len() {
                &m.main
            } else {
                &m.procs[id / 2]
            };
            let p = if id % 2 == 0 {
                p.clone()
            } else {
                recant_mir::invert::proc(p)
            };
            pending.extend(calls(&p));
            funcs.insert(id, p);
        }
        let mut resolved = BTreeSet::new();
        loop {
            let before = resolved.len();
            for (id, p) in &funcs {
                if calls(p).iter().all(|c| resolved.contains(c)) {
                    resolved.insert(*id);
                }
            }
            if resolved.len() == funcs.len() {
                break;
            }
            if before == resolved.len() {
                return Err("recursive host calls are not supported".into());
            }
        }
        Ok(Self {
            layout,
            prefix: prefix.into(),
            ty,
            words,
            memory,
            slots,
            funcs: funcs.into_iter().collect(),
            entry,
        })
    }
    fn state(&self) -> String {
        format!("{}State", self.ty)
    }
    fn function(&self, id: usize) -> String {
        format!("{}_p{id}", self.prefix)
    }
}

fn target(proc: usize, dir: Dir) -> usize {
    proc * 2 + usize::from(dir == Dir::Backward)
}
fn calls(p: &Proc) -> Vec<usize> {
    p.blocks
        .iter()
        .flat_map(|b| &b.body)
        .filter_map(|i| match i {
            Instr::Call { proc, dir, .. } => Some(target(*proc, *dir)),
            _ => None,
        })
        .collect()
}
fn read_values(e: &Expr) -> BTreeSet<Value> {
    let mut values = BTreeSet::new();
    e.each_value(&mut |v| {
        values.insert(v);
    });
    values
}
type Transfer = (usize, Value);

fn array_path(path: &str, index: u32) -> String {
    if path.contains("[]") {
        path.replace("[]", &format!("[{index}]"))
    } else {
        format!("{path}[{index}]")
    }
}
