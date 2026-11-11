//! The checker's reading of constant global arrays (#361), written apart
//! from the lifter's (`recant_lift::table`). Trusted code, with
//! [`crate::llvm_mem`].
//!
//! A global `@G = <linkage and attributes> constant <init>` is read when
//! `<init>` is `[N x i8] c"..."` (a string constant: printable bytes, and
//! `\HH` or `\\` escapes) or `[N x iK] [iK v, ...]`, `K` in 8, 16, 32;
//! `constant` makes every load of it read its initializer (LLVM Language
//! Reference, Global Variables) when that initializer is definitive: each
//! word before `constant` must be `private`, `internal`, `external`, a
//! preemption specifier, an `unnamed_addr` or a visibility, so a linkage
//! that lets another definition replace it (`weak`, `linkonce`, `common`,
//! `extern_weak`, `available_externally`, ...) and `externally_initialized`
//! are refused. Its bytes are little-endian (the module's
//! `target datalayout` must begin with `e`). Any other global, or a global
//! with any other initializer, is refused.

/// The bytes of constant global `@g` of module `ir`.
pub(crate) fn read(ir: &str, g: &str) -> Result<Vec<u8>, String> {
    for l in ir.lines() {
        if let Some(d) = l.strip_prefix("target datalayout = \"")
            && !d.starts_with('e')
        {
            return Err("the module is not little-endian".to_string());
        }
    }
    let line = ir
        .lines()
        .find(|l| l.split(" = ").next() == Some(&format!("@{g}")))
        .ok_or(format!("global @{g} is not defined"))?;
    let toks: Vec<&str> = line
        .split_once(" = ")
        .map(|x| x.1)
        .unwrap_or_default()
        .split(' ')
        .collect();
    let at = toks
        .iter()
        .position(|t| *t == "constant")
        .ok_or(format!("global @{g} is not `constant`"))?;
    // only a definitive initializer is what every run reads: the words
    // before `constant` must each be one of these (no linkage that lets
    // another definition replace it, no `externally_initialized`)
    const DEFINITIVE: [&str; 10] = [
        "private",
        "internal",
        "external",
        "dso_local",
        "dso_preemptable",
        "unnamed_addr",
        "local_unnamed_addr",
        "hidden",
        "protected",
        "default",
    ];
    if let Some(t) = toks[..at].iter().find(|t| !DEFINITIVE.contains(t)) {
        return Err(format!(
            "global @{g} has `{t}`: its initializer is not definitive"
        ));
    }
    let init = toks[at + 1..].join(" ");
    let init = init
        .rsplit_once(", align ")
        .map_or(init.as_str(), |(i, _)| i);
    let bad = || format!("global @{g}: initializer `{init}` is not read");
    let inner = init.strip_prefix('[').ok_or_else(bad)?;
    let (count, rest) = inner.split_once(" x ").ok_or_else(bad)?;
    let (elem, value) = rest.split_once("] ").ok_or_else(bad)?;
    let count: usize = count.parse().map_err(|_| bad())?;
    let size: usize = match elem {
        "i8" => 1,
        "i16" => 2,
        "i32" => 4,
        _ => return Err(bad()),
    };
    let bytes = if let Some(text) = value.strip_prefix("c\"").and_then(|v| v.strip_suffix('"')) {
        if size != 1 {
            return Err(bad());
        }
        string(text).ok_or_else(bad)?
    } else {
        let list = value
            .strip_prefix('[')
            .and_then(|v| v.strip_suffix(']'))
            .ok_or_else(bad)?;
        let mut out = Vec::new();
        for item in list.split(", ") {
            let n = item.strip_prefix(elem).ok_or_else(bad)?.trim();
            let v: i64 = n.parse().map_err(|_| bad())?;
            for k in 0..size {
                out.push((v >> (8 * k)) as u8);
            }
        }
        out
    };
    match bytes.len() == count * size {
        true => Ok(bytes),
        false => Err(bad()),
    }
}

/// The bytes a string constant's text stands for.
fn string(t: &str) -> Option<Vec<u8>> {
    let mut out = Vec::new();
    let mut it = t.bytes();
    while let Some(c) = it.next() {
        if c != b'\\' {
            out.push(c);
            continue;
        }
        let h = it.next()?;
        if h == b'\\' {
            out.push(b'\\');
            continue;
        }
        let l = it.next()?;
        let hex = |d: u8| (d as char).to_digit(16);
        out.push((hex(h)? * 16 + hex(l)?) as u8);
    }
    Some(out)
}

/// The words of a table accessed at width `w`, each zero-extended.
pub(crate) fn words(bytes: &[u8], w: u32) -> Vec<u32> {
    let size = (w / 8) as usize;
    (0..bytes.len() / size)
        .map(|i| {
            (0..size)
                .map(|k| u32::from(bytes[i * size + k]) << (8 * k))
                .sum()
        })
        .collect()
}

/// Place or look up constant global `@g` in `arrays`, returning its array index.
pub(crate) type RawArray = (String, u32, Option<u32>, Option<Vec<u8>>);

pub(crate) fn place(ir: &str, g: &str, arrays: &mut Vec<RawArray>) -> Result<usize, String> {
    let key = format!("@{g}");
    if let Some(k) = arrays.iter().position(|a| a.0 == key) {
        return Ok(k);
    }
    let bytes = read(ir, g)?;
    let len = u32::try_from(bytes.len()).map_err(|_| format!("global {key} too large"))?;
    arrays.push((key, len, None, Some(bytes)));
    Ok(arrays.len() - 1)
}

/// Narrow-element preconditions (`pre_narrow_<array>`) for [`crate::llvm_mem::narrow`].
pub(crate) fn narrow_premises(f: &crate::llvm_ir::Func, mem: &str) -> Vec<(String, String)> {
    use crate::llvm_ir::Kind;
    use crate::smtlib::{and, app, lit};
    let Some(m) = f.memory.as_ref().filter(|m| m.indexed) else {
        return Vec::new();
    };
    let read: Vec<usize> = f
        .blocks
        .iter()
        .flat_map(|b| &b.insts)
        .filter_map(|i| match i.kind {
            Kind::Load { array, .. } => Some(array),
            _ => None,
        })
        .collect();
    let mut pre = Vec::new();
    for (k, a) in m.arrays.iter().enumerate() {
        if a.width < 32 && a.init.is_none() && a.shadow.is_none() && read.contains(&k) {
            let below: Vec<String> = (0..a.bytes / (a.width / 8))
                .map(|i| {
                    let word = app("select", &[mem, &lit(32, u64::from(a.base + i))]);
                    app("bvult", &[&word, &lit(32, 1 << a.width)])
                })
                .collect();
            pre.push((format!("pre_narrow_{k}"), and(&below)));
        }
    }
    pre
}
