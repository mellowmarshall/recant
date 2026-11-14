//! The checker's reading of constant global arrays (#361), written apart
//! from the lifter's (`recant_lift::table`). Trusted code, with
//! [`crate::llvm_mem`].
//!
//! A table is a global that a `getelementptr` or a copy of a function the
//! checker reads names, so its definition line is the module production
//! `global` of `crate::llvm_gate_module` whole: `@G = private
//! unnamed_addr|local_unnamed_addr constant [N x i8] c"...", align N`.
//! `constant` with a definitive linkage makes every load of it read its
//! initializer (LLVM Language Reference, Global Variables), and the
//! module's layout is rustc's little-endian one (`crate::llvm_gate_text`).
//! So no other linkage, initializer or byte order reaches this reading
//! (#516 removed its rules for them: the production and the layout rule
//! refuse each first). Its bytes are the string's (printable bytes, and
//! `\HH` or `\\` escapes); the line is cut at its last `, align`, so a
//! string that holds `, align` is read whole.

/// The bytes of constant global `@g` of module `ir`.
pub(crate) fn read(ir: &str, g: &str) -> Result<Vec<u8>, String> {
    let line = ir
        .lines()
        .find(|l| l.split(" = ").next() == Some(&format!("@{g}")))
        .ok_or(format!("global @{g} is not defined"))?;
    let init = line.rsplit_once(", align ").map_or(line, |(i, _)| i);
    let bad = || format!("global @{g}: initializer `{init}` is not read");
    let (_, table) = init.split_once(" constant [").ok_or_else(bad)?;
    let (count, text) = table.split_once(" x i8] c\"").ok_or_else(bad)?;
    let count: usize = count.parse().map_err(|_| bad())?;
    let bytes = string(text.strip_suffix('"').ok_or_else(bad)?).ok_or_else(bad)?;
    match bytes.len() == count {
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
