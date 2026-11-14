//! Constant global arrays (#361, part of #51): lookup tables such as
//! the table of a table-driven CRC-32.
//!
//! **Which globals.** A table is a global that a `getelementptr` or a
//! copy of the function names, so the gate has made its definition line
//! the module production `global` (`crate::gate_module`): `@G = private
//! unnamed_addr|local_unnamed_addr constant [N x i8] c"...", align N`,
//! rustc's form of a `static` or `const` array. `constant` with a
//! definitive linkage says every load of it reads its initializer (LLVM
//! Language Reference, Global Variables). #516 removed the older rules for
//! another linkage, another initializer and a big-endian layout: the
//! production and the layout rule (`crate::gate_text`) refuse each first.
//!
//! **Its bytes**, little-endian (rustc's layout, the only one the module
//! text takes): the words of an array accessed at width `w` are its bytes
//! in groups of `w / 8`, each zero-extended to the data word ([`words`]).

/// The bytes of constant global `name` (without the `@`) of module `ir`,
/// or why it is refused. The line is cut at its last `, align` (the
/// production's own), so a string that holds `, align` is read whole, as
/// recant-smt reads it.
pub(crate) fn bytes(ir: &str, name: &str) -> Result<Vec<u8>, String> {
    let def = ir
        .lines()
        .find_map(|l| l.strip_prefix(&format!("@{name} = ")))
        .ok_or_else(|| format!("no definition of global `@{name}`"))?;
    let def = def.rsplit_once(", align").map_or(def, |(d, _)| d);
    let refused = || format!("global `@{name}` with initializer `{def}`");
    let (_, init) = def.split_once(" constant [").ok_or_else(refused)?;
    let (n, text) = init.split_once(" x i8] c\"").ok_or_else(refused)?;
    let n: usize = n.parse().map_err(|_| refused())?;
    let out = escaped(text.strip_suffix('"').ok_or_else(refused)?).ok_or_else(refused)?;
    (out.len() == n).then_some(out).ok_or_else(refused)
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
