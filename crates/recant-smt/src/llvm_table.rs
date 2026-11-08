//! The checker's reading of constant global arrays (#361), written apart
//! from the lifter's (`recant_lift::table`). Trusted code, with
//! [`crate::llvm_mem`].
//!
//! A global `@G = <linkage and attributes> constant <init>` is read when
//! `<init>` is `[N x i8] c"..."` (a string constant: printable bytes, and
//! `\HH` or `\\` escapes) or `[N x iK] [iK v, ...]`, `K` in 8, 16, 32;
//! `constant` makes every load of it read its initializer (LLVM Language
//! Reference, Global Variables). Its bytes are little-endian (the module's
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
