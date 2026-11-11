//! Constant global arrays (#361, part of #51): lookup tables such as
//! the table of a table-driven CRC-32.
//!
//! **Which globals.** A global `@G = ... constant [N x i8] c"..."` (rustc's
//! form of a `static` or `const` array: its bytes) or `constant [N x iK]
//! [iK v, ...]` (`K` 8, 16 or 32). `constant` says no store ever changes
//! it (LLVM Language Reference, Global Variables), so every load of it
//! reads its initializer, when that initializer is definitive: a global
//! whose linkage lets another definition replace it (`weak`, `linkonce`,
//! `common`, `extern_weak`, `available_externally`, ...) or that is
//! `externally_initialized` is refused by name. A global that is not
//! `constant`, or whose initializer is any other form, is refused by name.
//!
//! **Its bytes**, in the module's byte order: little-endian only (the
//! `target datalayout` starts with `e`); a big-endian module is refused.
//! The words of an array accessed at width `w` are its bytes in groups of
//! `w / 8`, little-endian, each zero-extended to the data word
//! ([`words`]).

/// The linkages (and `externally_initialized`) whose initializer is not
/// definitive: another definition may replace it at link time, or the
/// program's loader may write it (LLVM Language Reference, Linkage Types).
const NOT_DEFINITIVE: [&str; 9] = [
    "weak",
    "weak_odr",
    "linkonce",
    "linkonce_odr",
    "common",
    "extern_weak",
    "available_externally",
    "appending",
    "externally_initialized",
];

/// The bytes of constant global `name` (without the `@`) of module `ir`,
/// or why it is refused.
pub(crate) fn bytes(ir: &str, name: &str) -> Result<Vec<u8>, String> {
    if ir
        .lines()
        .find_map(|l| l.strip_prefix("target datalayout = \""))
        .is_some_and(|d| !d.starts_with('e'))
    {
        return Err("a big-endian module".into());
    }
    let def = ir
        .lines()
        .find_map(|l| l.strip_prefix(&format!("@{name} = ")))
        .ok_or_else(|| format!("no definition of global `@{name}`"))?;
    let def = def.split(", align").next().unwrap_or(def);
    let def = format!(" {def}");
    let (head, init) = def
        .split_once(" constant ")
        .ok_or_else(|| format!("a global `@{name}` that is not `constant`"))?;
    if let Some(t) = head.split_whitespace().find(|t| NOT_DEFINITIVE.contains(t)) {
        return Err(format!(
            "a global `@{name}` with `{t}`: its initializer is not the one every run reads"
        ));
    }
    let refused = || format!("global `@{name}` with initializer `{init}`");
    let (ty, rest) = init
        .strip_prefix('[')
        .and_then(|t| t.split_once(']'))
        .ok_or_else(refused)?;
    let (n, elem) = ty.split_once(" x ").ok_or_else(refused)?;
    let n: usize = n.trim().parse().map_err(|_| refused())?;
    let rest = rest.trim();
    let out = match (elem.trim(), rest.strip_prefix("c\"")) {
        ("i8", Some(s)) => escaped(s.strip_suffix('"').ok_or_else(refused)?).ok_or_else(refused)?,
        (e @ ("i8" | "i16" | "i32"), None) => {
            let size = e[1..].parse::<usize>().map_err(|_| refused())? / 8;
            let body = rest
                .strip_prefix('[')
                .and_then(|b| b.strip_suffix(']'))
                .ok_or_else(refused)?;
            let mut out = Vec::new();
            for v in body.split(',') {
                let v = v.trim().strip_prefix(e).ok_or_else(refused)?.trim();
                let v: i64 = v.parse().map_err(|_| refused())?;
                out.extend_from_slice(&(v as u32).to_le_bytes()[..size]);
            }
            out.truncate(n * size);
            (out.len() == n * size).then_some(out).ok_or_else(refused)?
        }
        _ => return Err(refused()),
    };
    match elem.trim() == "i8" && out.len() != n {
        true => Err(refused()),
        false => Ok(out),
    }
}

/// The bytes of an LLVM string constant's text (`\XX` hex escapes, `\\`).
fn escaped(s: &str) -> Option<Vec<u8>> {
    let b = s.as_bytes();
    let mut out = Vec::with_capacity(b.len());
    let mut i = 0;
    while i < b.len() {
        if b[i] != b'\\' {
            out.push(b[i]);
            i += 1;
        } else if b.get(i + 1) == Some(&b'\\') {
            out.push(b'\\');
            i += 2;
        } else {
            let hex = std::str::from_utf8(b.get(i + 1..i + 3)?).ok()?;
            out.push(u8::from_str_radix(hex, 16).ok()?);
            i += 3;
        }
    }
    Some(out)
}

/// The words of `bytes` accessed at width `w`: little-endian groups of
/// `w / 8` bytes, zero-extended.
pub fn words(bytes: &[u8], w: u32) -> Vec<u32> {
    bytes
        .chunks((w / 8) as usize)
        .map(|c| c.iter().rev().fold(0, |acc, b| (acc << 8) | u32::from(*b)))
        .collect()
}

/// Place or look up constant global `@g` in `arrays`, returning its array index.
pub(crate) type RawArray = (String, u32, Option<u32>, Option<Vec<u8>>);

pub(crate) fn place(ir: &str, g: &str, arrays: &mut Vec<RawArray>) -> Result<usize, String> {
    let name = format!("@{g}");
    if let Some(a) = arrays.iter().position(|a| a.0 == name) {
        return Ok(a);
    }
    let bs = bytes(ir, g)?;
    let n = u32::try_from(bs.len()).map_err(|_| format!("a global `{name}` of 2^32 bytes"))?;
    arrays.push((name, n, None, Some(bs)));
    Ok(arrays.len() - 1)
}

/// Upper bound of an `and` or `lshr` instruction by a non-negative 31-bit constant.
pub(crate) fn const_mask_bound(
    r: &crate::parse::Reader,
    line: usize,
    op: &str,
    rest: &str,
) -> Option<u32> {
    let ps = crate::parse::parts(rest);
    let [a, c] = ps.as_slice() else { return None };
    let (w, _) = r.typed(line, a).ok()?;
    let c = c.trim().parse::<u32>().ok().filter(|c| *c < 1 << 31)?;
    Some(match op {
        "and" => c,
        _ => crate::ops::mask(w).checked_shr(c).unwrap_or(0),
    })
}
