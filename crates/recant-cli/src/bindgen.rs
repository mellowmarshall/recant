#![doc = "Deterministic native host bindings for checked Recant kernels."]

use crate::{exit::Exit, stages};
use recant_mir::ir::{Dir, Expr, Instr, Link, Module, Proc, Value};
use recant_syntax::host_layout::Layout;
use std::collections::{BTreeMap, BTreeSet};

#[path = "bindgen_c.rs"]
mod c;
#[path = "bindgen_c_expr.rs"]
mod c_expr;
#[path = "bindgen_cells.rs"]
mod cells;
#[path = "bindgen_cpp.rs"]
mod cpp;
#[path = "bindgen_cpp_expr.rs"]
mod cpp_expr;
#[path = "bindgen_cpp_layout.rs"]
mod cpp_layout;
#[path = "bindgen_cpp_proc.rs"]
mod cpp_proc;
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

#[doc = "The bindgen command's arguments."]
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Args {
    file: String,
    lang: String,
    out: Option<String>,
    name: String,
}

#[doc = "Parse bindgen's file and flags, rejecting duplicates and unknown options."]
pub fn parse(args: &[String]) -> Result<Args, String> {
    let mut file = None;
    let mut options = BTreeMap::new();
    let mut files_only = false;
    let mut it = args.iter();
    while let Some(a) = it.next() {
        if a == "--" && !files_only {
            files_only = true;
        } else if !files_only && a.starts_with('-') && a != "-" {
            if !matches!(a.as_str(), "--lang" | "--out" | "--name") {
                return Err(format!("unknown bindgen option `{a}`"));
            }
            let value = it
                .next()
                .filter(|v| !v.starts_with("--"))
                .ok_or_else(|| format!("{a} needs a value"))?;
            if options.insert(a.as_str(), value.clone()).is_some() {
                return Err(format!("duplicate option {a}"));
            }
        } else if file.replace(a.clone()).is_some() {
            return Err("bindgen takes exactly one file".into());
        }
    }
    let file = file.ok_or("bindgen needs FILE.rc")?;
    let lang = options
        .remove("--lang")
        .ok_or("bindgen needs --lang c|rust|python|cpp (aliases py, c++)")?;
    if !matches!(
        lang.as_str(),
        "c" | "rust" | "python" | "py" | "cpp" | "c++"
    ) {
        return Err("bindgen --lang must be c, rust, python or py, cpp or c++".into());
    }
    let name = options.remove("--name").unwrap_or_else(|| "recant".into());
    host_identifier(&name, &lang)?;
    if matches!(lang.as_str(), "cpp" | "c++") && (name.ends_with('_') || name == "std") {
        return Err("C++ namespace must not be std or end with an underscore".into());
    }
    let out = options.remove("--out");
    if out
        .as_ref()
        .is_some_and(|p| crate::args::same_file(p, &file))
    {
        return Err("--out must not replace the input file".into());
    }
    Ok(Args {
        file,
        lang,
        out,
        name,
    })
}

#[doc = "Check the kernel, generate its bindings, and write the requested output."]
pub fn command(args: &Args) -> Result<Exit, Exit> {
    let src = stages::read(&args.file)?;
    let module = stages::module(&args.file, &src, false)?;
    let path = std::path::Path::new(&args.file);
    let layout = if matches!(args.lang.as_str(), "python" | "py" | "cpp" | "c++") {
        recant_syntax::host_layout::read_file_tagged(
            path,
            &src,
            matches!(args.lang.as_str(), "cpp" | "c++"),
        )
    } else {
        recant_syntax::host_layout::read_file(path, &src)
    }
    .map_err(|ds| {
        stages::report(&args.file, &ds, &src);
        Exit::Diagnostics
    })?;
    let kernel = stages::checked(&module, |_| {
        Kernel::new(&module, layout, &args.name, &args.lang)
            .map_err(|e| stages::fail(Exit::Compile, format!("bindgen: {e}")))
    })?;
    let text = if args.lang == "c" {
        c::generate(&kernel)
    } else if args.lang == "rust" {
        rust::generate(&kernel)
    } else if matches!(args.lang.as_str(), "cpp" | "c++") {
        cpp::generate(&kernel)
    } else {
        python::generate(&kernel)
    };
    match &args.out {
        None => stages::say(&text)?,
        Some(path) => std::fs::write(path, text)
            .map_err(|e| stages::fail(Exit::Io, format!("{path}: {e}")))?,
    }
    Ok(Exit::Ok)
}

fn is_c_std_macro(name: &str) -> bool {
    const EXACT: &str = "NULL offsetof SIZE_MAX PTRDIFF_MIN PTRDIFF_MAX SIG_ATOMIC_MIN SIG_ATOMIC_MAX WCHAR_MIN WCHAR_MAX WINT_MIN WINT_MAX INTPTR_MIN INTPTR_MAX UINTPTR_MAX INTMAX_MIN INTMAX_MAX UINTMAX_MAX INTMAX_C UINTMAX_C";
    if EXACT.split_whitespace().any(|s| s == name) {
        return true;
    }
    let Some(rest) = name
        .strip_prefix("UINT")
        .or_else(|| name.strip_prefix("INT"))
    else {
        return false;
    };
    let rest = rest
        .strip_prefix("_LEAST")
        .or_else(|| rest.strip_prefix("_FAST"))
        .unwrap_or(rest);
    let Some((digits, suffix)) = rest.split_once('_') else {
        return false;
    };
    !digits.is_empty()
        && digits.bytes().all(|b| b.is_ascii_digit())
        && matches!(suffix, "MIN" | "MAX" | "C")
}

fn identifier(name: &str) -> Result<(), String> {
    const RESERVED: &str = "auto break case char const continue default do double else enum extern float for goto if inline int long register restrict return short signed sizeof static struct switch typedef union unsigned void volatile while alignas alignof bool complex imaginary noreturn static_assert thread_local as async await become box crate dyn false final fn gen impl in let loop macro match mod move mut override priv pub ref self Self super trait true try type typeof unsafe unsized use virtual where yield abstract RecantStop";
    if !name.starts_with(|c: char| c.is_ascii_alphabetic())
        || !name.chars().all(|c| c.is_ascii_alphanumeric() || c == '_')
        || name.starts_with("recant_")
        || is_c_std_macro(name)
        || RESERVED.split_whitespace().any(|s| s == name)
    {
        Err(format!("unsupported host identifier `{name}`"))
    } else {
        Ok(())
    }
}

fn host_identifier(name: &str, lang: &str) -> Result<(), String> {
    if matches!(lang, "python" | "py") {
        python_layout::identifier(name)
    } else if matches!(lang, "cpp" | "c++") {
        cpp_layout::identifier(name)
    } else {
        identifier(name)
    }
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
    fn new(m: &Module, layout: Layout, prefix: &str, lang: &str) -> Result<Self, String> {
        let python = matches!(lang, "python" | "py");
        if m.has_io() {
            return Err("I/O horizon instructions are not supported in host bindings".into());
        }
        let mut ty = prefix.to_string();
        ty[..1].make_ascii_uppercase();
        let mut records = BTreeSet::new();
        for r in &layout.records {
            host_identifier(&r.name, lang)?;
            if !records.insert(&r.name) {
                return Err(format!("duplicate host record name {}", r.name));
            }
            if !python && r.name == "State" {
                return Err("struct State conflicts with the host state type".into());
            }
            if !python && format!("{ty}{}", r.name) == "RecantStop" {
                return Err(format!("struct {} conflicts with RecantStop", r.name));
            }
            for f in &r.fields {
                if matches!(lang, "cpp" | "c++") && f.name == r.name {
                    return Err(format!(
                        "field {} conflicts with its C++ record name",
                        f.name
                    ));
                }
                host_identifier(&f.name, lang)?;
            }
        }
        for f in &layout.globals {
            host_identifier(&f.name, lang)?;
        }
        if matches!(lang, "cpp" | "c++") {
            cpp_layout::validate_guard(&layout, prefix)?;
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

fn block_transfers(block: &recant_mir::ir::Block) -> (Vec<Transfer>, Vec<Transfer>) {
    let head = block.head.values();
    let tail = block.tail.values();
    if block.body.iter().any(|i| matches!(i, Instr::Call { .. })) {
        return (
            head.iter().copied().enumerate().collect(),
            tail.iter().copied().enumerate().collect(),
        );
    }
    let mut used = BTreeSet::new();
    if let Link::Fork(f) = &block.head {
        f.cond.each_value(&mut |v| {
            used.insert(v);
        });
    }
    for i in &block.body {
        match i {
            Instr::Update { src, e, .. } => {
                used.insert(*src);
                e.each_value(&mut |v| {
                    used.insert(v);
                });
            }
            Instr::Swap { src, .. } => {
                used.insert(src.0);
                used.insert(src.1);
            }
            Instr::Mem { src, addr, .. } => {
                used.insert(*src);
                addr.each_value(&mut |v| {
                    used.insert(v);
                });
            }
            Instr::Flag { src, .. } => {
                used.insert(*src);
            }
            Instr::Call { .. } => unreachable!(),
        }
    }
    if let Link::Fork(f) = &block.tail {
        f.cond.each_value(&mut |v| {
            used.insert(v);
        });
    }
    let stores: Vec<(usize, Value)> = tail
        .iter()
        .copied()
        .enumerate()
        .filter(|&(i, v)| head.get(i) != Some(&v))
        .collect();
    for &(_, v) in &stores {
        used.insert(v);
    }
    let loads: Vec<(usize, Value)> = head
        .iter()
        .copied()
        .enumerate()
        .filter(|&(_, v)| used.contains(&v))
        .collect();
    (loads, stores)
}
fn capacity(p: &Proc) -> usize {
    p.blocks
        .iter()
        .flat_map(|b| {
            b.head
                .values()
                .iter()
                .chain(b.tail.values())
                .copied()
                .chain(b.body.iter().flat_map(|i| match i {
                    Instr::Update { dst, src, .. }
                    | Instr::Mem { dst, src, .. }
                    | Instr::Flag { dst, src, .. } => vec![*dst, *src],
                    Instr::Swap { dst, src } => vec![dst.0, dst.1, src.0, src.1],
                    Instr::Call { args, results, .. } => {
                        args.iter().chain(results).copied().collect()
                    }
                }))
        })
        .map(|v| v.0 as usize + 1)
        .max()
        .unwrap_or(1)
}
fn landing(p: &Proc, label: recant_mir::ir::Label) -> usize {
    p.blocks
        .iter()
        .position(|b| b.head.labels().contains(&label))
        .expect("checked link")
}
fn entry(p: &Proc) -> usize {
    p.blocks
        .iter()
        .position(|b| matches!(b.head, Link::Ends(_)))
        .expect("checked entry")
}

fn array_path(path: &str, index: u32) -> String {
    if path.contains("[]") {
        path.replace("[]", &format!("[{index}]"))
    } else {
        format!("{path}[{index}]")
    }
}
