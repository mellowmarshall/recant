//! `static const` lookup-table normalization for the clang front
//! (`crate::clang`, #4, #51, #53).
//!
//! Scans module-level global variable definitions lazily and normalizes Clang
//! 21.1.8 constant integer-array tables (`internal`/`private` `[N x i8|i16|i32]`
//! with `c"..."`, `[iK ...]`, or `zeroinitializer` initializers) into the exact
//! little-endian byte-string form accepted by `crate::gate_module` and
//! `crate::table`:
//!
//! `@TBL = private unnamed_addr constant [B x i8] c"...", align A`
//!
//! Resolution is lazy per referenced global so an unsupported global belonging
//! to a refused neighbor in the same module does not block lifting a valid
//! function, while any function referencing a mutable, non-constant, external
//! linkage, float/pointer, misaligned, or malformed global fails closed by name.

use std::collections::HashMap;
use std::fmt::Write as _;

/// Upper bound on normalized constant table byte length (matches
/// `crate::local::MAX_COPY` and keeps memory well below backend caps).
const MAX_CONST_BYTES: u32 = 65_536;

/// One validated `static const` integer-array global.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct ConstGlobal {
    pub(crate) line: usize,
    pub(crate) bytes: u32,
    pub(crate) elem_bytes: u32,
    pub(crate) normalized: String,
}

#[derive(Clone, Debug)]
enum Entry {
    Valid(ConstGlobal),
    Refused(usize, String),
}

/// Module-level global table with lazy per-function validation.
#[derive(Debug, Default)]
pub(crate) struct ConstTable {
    entries: HashMap<String, Entry>,
}

fn is_valid_global_name(name: &str) -> bool {
    !name.is_empty() && name.chars().all(crate::lex::name_char)
}

fn parse_pos_nat(s: &str) -> Option<u32> {
    if s.is_empty() || s.starts_with('0') || !s.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    s.parse::<u32>().ok().filter(|&n| n > 0)
}

fn parse_int_elem(tok: &str, bits: u32) -> Option<u32> {
    let tok = tok.trim();
    if let Some(rest) = tok.strip_prefix('-') {
        if rest.is_empty() || rest.starts_with('0') || !rest.bytes().all(|b| b.is_ascii_digit()) {
            return None;
        }
        let mag = rest.parse::<u64>().ok()?;
        let max_neg = 1u64 << (bits - 1);
        if mag > max_neg {
            return None;
        }
        let mask = if bits == 32 {
            u64::from(u32::MAX)
        } else {
            (1u64 << bits) - 1
        };
        Some((0u64.wrapping_sub(mag) & mask) as u32)
    } else {
        if tok.is_empty()
            || (tok.len() > 1 && tok.starts_with('0'))
            || !tok.bytes().all(|b| b.is_ascii_digit())
        {
            return None;
        }
        let val = tok.parse::<u64>().ok()?;
        let limit = 1u64 << bits;
        (val < limit).then_some(val as u32)
    }
}

fn unescape_llvm_bytes(s: &str) -> Option<Vec<u8>> {
    let b = s.as_bytes();
    let mut out = Vec::with_capacity(b.len());
    let mut i = 0;
    while i < b.len() {
        if b[i] == b'\\' {
            if b.get(i + 1) == Some(&b'\\') {
                out.push(b'\\');
                i += 2;
            } else {
                let hex = std::str::from_utf8(b.get(i + 1..i + 3)?).ok()?;
                if !hex.bytes().all(|d| d.is_ascii_hexdigit()) {
                    return None;
                }
                out.push(u8::from_str_radix(hex, 16).ok()?);
                i += 3;
            }
        } else if (b' '..=b'~').contains(&b[i]) && b[i] != b'"' {
            out.push(b[i]);
            i += 1;
        } else {
            return None;
        }
    }
    Some(out)
}

fn encode_llvm_bytes(bytes: &[u8]) -> String {
    let mut out = String::with_capacity(bytes.len() * 2);
    for &b in bytes {
        if b == b'\\' {
            out.push_str("\\\\");
        } else if (b' '..=b'~').contains(&b) && b != b'"' {
            out.push(b as char);
        } else {
            let _ = write!(out, "\\{b:02X}");
        }
    }
    out
}

fn split_array_type(s: &str) -> Option<(&str, &str)> {
    if !s.starts_with('[') {
        return None;
    }
    let mut depth = 0usize;
    for (i, ch) in s.char_indices() {
        match ch {
            '[' => depth += 1,
            ']' => {
                depth -= 1;
                if depth == 0 {
                    return Some((&s[1..i], s[i + 1..].trim()));
                }
            }
            _ => {}
        }
    }
    None
}

fn take_word<'a>(s: &mut &'a str) -> Option<&'a str> {
    let t = s.trim_start();
    if t.is_empty() || t.starts_with(['[', '{', '<', '"']) {
        return None;
    }
    let end = t.find(' ').unwrap_or(t.len());
    let w = &t[..end];
    *s = t[end..].trim_start();
    Some(w)
}

fn parse_global_rhs(name: &str, line: usize, rhs: &str) -> Entry {
    let refuse = |msg: String| Entry::Refused(line, msg);
    let mut rest = rhs.trim();
    let Some(linkage) = take_word(&mut rest) else {
        return refuse(format!("malformed global `@{name}`"));
    };
    match linkage {
        "internal" | "private" => {}
        "global" => {
            return refuse(format!(
                "mutable global `@{name}` (`global`, not `constant`)"
            ));
        }
        _ => {
            return refuse(format!(
                "external or non-internal linkage global `@{name}` (`{linkage}`; must be `static const`)"
            ));
        }
    }
    let mut next = take_word(&mut rest);
    if matches!(next, Some("unnamed_addr" | "local_unnamed_addr")) {
        next = take_word(&mut rest);
    }
    match next {
        Some("constant") => {}
        Some("global") => {
            return refuse(format!(
                "mutable global `@{name}` (`global`, not `constant`)"
            ));
        }
        Some(w) => {
            return refuse(format!("unsupported global attribute `{w}` on `@{name}`"));
        }
        None => return refuse(format!("malformed global `@{name}`")),
    }

    let Some((ty_and_init, align_raw)) = rest.rsplit_once(", align ") else {
        return refuse(format!("missing alignment on constant global `@{name}`"));
    };
    let Some(align) = parse_pos_nat(align_raw.trim()).filter(|a| a.is_power_of_two()) else {
        return refuse(format!(
            "invalid alignment `{}` on constant global `@{name}`",
            align_raw.trim()
        ));
    };

    let Some((arr_inner, init)) = split_array_type(ty_and_init.trim()) else {
        return refuse(format!(
            "non-array constant global `@{name}` (expected `[N x i8|i16|i32]`)"
        ));
    };
    let Some((count_raw, elem_raw)) = arr_inner.split_once(" x ") else {
        return refuse(format!(
            "malformed array type `[{arr_inner}]` on constant global `@{name}`"
        ));
    };
    let Some(len) = parse_pos_nat(count_raw.trim()) else {
        return refuse(format!(
            "invalid array length `{}` on constant global `@{name}`",
            count_raw.trim()
        ));
    };
    let elem_ty = elem_raw.trim();
    let (elem_bytes, elem_bits) = match elem_ty {
        "i8" => (1u32, 8u32),
        "i16" => (2u32, 16u32),
        "i32" => (4u32, 32u32),
        "float" | "double" | "half" | "bfloat" | "fp128" | "x86_fp80" | "ppc_fp128" => {
            return refuse(format!(
                "floating-point element type `{elem_ty}` in constant global `@{name}`"
            ));
        }
        "ptr" => {
            return refuse(format!(
                "pointer element type `ptr` in constant global `@{name}`"
            ));
        }
        _ => {
            return refuse(format!(
                "unsupported element type `{elem_ty}` in constant global `@{name}`"
            ));
        }
    };
    if align < elem_bytes {
        return refuse(format!(
            "misaligned constant global `@{name}` (align {align} < {elem_bytes})"
        ));
    }
    let Some(total_bytes) = len
        .checked_mul(elem_bytes)
        .filter(|&b| b <= MAX_CONST_BYTES)
    else {
        return refuse(format!(
            "constant global `@{name}` exceeds {MAX_CONST_BYTES} bytes"
        ));
    };

    let raw_bytes = if init == "zeroinitializer" {
        vec![0u8; total_bytes as usize]
    } else if elem_bytes == 1
        && let Some(inner) = init.strip_prefix("c\"").and_then(|s| s.strip_suffix('"'))
    {
        let Some(bs) = unescape_llvm_bytes(inner).filter(|b| b.len() == total_bytes as usize)
        else {
            return refuse(format!(
                "malformed string initializer on constant global `@{name}`"
            ));
        };
        bs
    } else if let Some(inner) = init.strip_prefix('[').and_then(|s| s.strip_suffix(']')) {
        let parts = crate::parse::parts(inner);
        if parts.len() != len as usize {
            return refuse(format!(
                "initializer element count {} does not match [{len} x {elem_ty}] on `@{name}`",
                parts.len()
            ));
        }
        let mut bs = Vec::with_capacity(total_bytes as usize);
        let prefix = format!("{elem_ty} ");
        for item in parts {
            let Some(val_tok) = item.strip_prefix(&prefix) else {
                return refuse(format!(
                    "malformed element `{item}` in constant global `@{name}`"
                ));
            };
            let Some(val) = parse_int_elem(val_tok, elem_bits) else {
                return refuse(format!(
                    "invalid `{elem_ty}` literal `{val_tok}` in constant global `@{name}`"
                ));
            };
            bs.extend_from_slice(&val.to_le_bytes()[..elem_bytes as usize]);
        }
        bs
    } else {
        return refuse(format!(
            "malformed initializer on constant global `@{name}`"
        ));
    };

    let encoded = encode_llvm_bytes(&raw_bytes);
    let normalized = format!(
        "@{name} = private unnamed_addr constant [{total_bytes} x i8] c\"{encoded}\", align {align}"
    );
    Entry::Valid(ConstGlobal {
        line,
        bytes: total_bytes,
        elem_bytes,
        normalized,
    })
}

/// Extract all `@name` global references outside comments and string literals
/// in `line`, excluding `@llvm.*` intrinsics.
fn global_refs(line: &str) -> Vec<String> {
    let text = crate::gate_text::uncommented(line);
    let bytes = text.as_bytes();
    let mut out = Vec::new();
    let mut i = 0;
    let mut quoted = false;
    while i < bytes.len() {
        let b = bytes[i];
        if quoted {
            if b == b'"' {
                quoted = false;
            }
            i += 1;
            continue;
        }
        if b == b'"' {
            quoted = true;
            i += 1;
            continue;
        }
        if b == b'@' {
            i += 1;
            let name = if bytes.get(i) == Some(&b'"') {
                i += 1;
                let start = i;
                while i < bytes.len() && bytes[i] != b'"' {
                    i += 1;
                }
                let n = &text[start..i];
                if i < bytes.len() {
                    i += 1;
                }
                n
            } else {
                let start = i;
                while i < bytes.len() && crate::lex::name_char(bytes[i] as char) {
                    i += 1;
                }
                &text[start..i]
            };
            if !name.is_empty() && !name.starts_with("llvm.") {
                out.push(name.to_string());
            }
            continue;
        }
        i += 1;
    }
    out
}

impl ConstTable {
    /// Scan all module-level `@name = ...` lines outside function bodies.
    pub(crate) fn parse(ir: &str) -> Result<Self, (usize, String)> {
        let mut table = ConstTable::default();
        let mut in_body = false;
        for (k, l) in ir.split('\n').enumerate() {
            if in_body {
                if l == "}" {
                    in_body = false;
                }
                continue;
            }
            if l.starts_with("define ") && l.ends_with(" {") {
                in_body = true;
                continue;
            }
            if !l.starts_with('@') {
                continue;
            }
            let text = crate::gate_text::uncommented(l).trim_end();
            let Some((raw_lhs, rhs)) = text.split_once(" = ") else {
                continue;
            };
            let line_no = k + 1;
            let raw_name = &raw_lhs[1..];
            let quoted_num = raw_name
                .strip_prefix('"')
                .and_then(|s| s.strip_suffix('"'))
                .is_some_and(|s| !s.is_empty() && s.bytes().all(|b| b.is_ascii_digit()));
            let name = raw_name
                .strip_prefix('"')
                .and_then(|s| s.strip_suffix('"'))
                .unwrap_or(raw_name);
            let entry = if quoted_num || !is_valid_global_name(name) {
                Entry::Refused(line_no, format!("invalid global name `{raw_lhs}`"))
            } else {
                parse_global_rhs(name, line_no, rhs)
            };
            if table.entries.insert(name.to_string(), entry).is_some() {
                return Err((line_no, format!("clang C: duplicate global `@{name}`")));
            }
        }
        Ok(table)
    }

    /// Look up global `name` (without `@`): `Ok(Some(_))` for a valid `static
    /// const` table, `Ok(None)` if not a module global variable, or `Err` with
    /// its refusal reason and 1-based clang line.
    pub(crate) fn lookup(&self, name: &str) -> Result<Option<&ConstGlobal>, (usize, String)> {
        match self.entries.get(name) {
            Some(Entry::Valid(cg)) => Ok(Some(cg)),
            Some(Entry::Refused(line, why)) => Err((*line, format!("clang C: {why}"))),
            None => Ok(None),
        }
    }

    /// Validate every module global referenced by `body_rows`, returning a map
    /// from 1-based clang line number to normalized LLVM global definition text.
    pub(crate) fn used_in_body(
        &self,
        body_rows: &[(usize, String)],
    ) -> Result<HashMap<usize, String>, (usize, String)> {
        let mut replacements = HashMap::new();
        for (_, text) in body_rows {
            for name in global_refs(text) {
                if let Some(cg) = self.lookup(&name)? {
                    replacements.insert(cg.line, cg.normalized.clone());
                }
            }
        }
        Ok(replacements)
    }
}

#[cfg(test)]
mod tests {
    use super::ConstTable;

    #[test]
    fn normalizes_i8_i16_i32_and_zeroinitializer_tables_in_little_endian() {
        let ir = "\
@SBOX = internal unnamed_addr constant [4 x i8] c\"c\\22\\\\\\fe\", align 1
@LUT8 = internal unnamed_addr constant [3 x i8] [i8 92, i8 34, i8 -1], align 1
@LUT16 = internal unnamed_addr constant [2 x i16] [i16 4660, i16 -32768], align 2
@LUT32 = private unnamed_addr constant [2 x i32] [i32 305419896, i32 -301047508], align 4
@ZEROS = internal constant [2 x i32] zeroinitializer, align 4
";
        let t = ConstTable::parse(ir).expect("parses");
        let sbox = t.lookup("SBOX").unwrap().unwrap();
        assert_eq!((sbox.bytes, sbox.elem_bytes), (4, 1));
        assert_eq!(
            sbox.normalized,
            "@SBOX = private unnamed_addr constant [4 x i8] c\"c\\22\\\\\\FE\", align 1"
        );
        let lut8 = t.lookup("LUT8").unwrap().unwrap();
        assert_eq!(
            lut8.normalized,
            "@LUT8 = private unnamed_addr constant [3 x i8] c\"\\\\\\22\\FF\", align 1"
        );
        let lut16 = t.lookup("LUT16").unwrap().unwrap();
        assert_eq!((lut16.bytes, lut16.elem_bytes), (4, 2));
        // 4660 = 0x1234 -> 0x34 ('4'), 0x12 (\12); -32768 = 0x8000 -> 0x00, 0x80.
        assert_eq!(
            lut16.normalized,
            "@LUT16 = private unnamed_addr constant [4 x i8] c\"4\\12\\00\\80\", align 2"
        );
        let lut32 = t.lookup("LUT32").unwrap().unwrap();
        assert_eq!((lut32.bytes, lut32.elem_bytes), (8, 4));
        // 0x12345678 -> 78('x') 56('V') 34('4') 12(\12)
        // -301047508 = 0xEE0E612C -> 2C(',') 61('a') 0E(\0E) EE(\EE)
        assert_eq!(
            lut32.normalized,
            "@LUT32 = private unnamed_addr constant [8 x i8] c\"xV4\\12,a\\0E\\EE\", align 4"
        );
        let zeros = t.lookup("ZEROS").unwrap().unwrap();
        assert_eq!((zeros.bytes, zeros.elem_bytes), (8, 4));
        assert_eq!(
            zeros.normalized,
            "@ZEROS = private unnamed_addr constant [8 x i8] c\"\\00\\00\\00\\00\\00\\00\\00\\00\", align 4"
        );
    }

    #[test]
    fn refuses_mutable_external_float_pointer_misaligned_and_malformed_globals() {
        let ir = "\
@MUT = internal unnamed_addr global [4 x i32] [i32 1, i32 2, i32 3, i32 4], align 4
@EXT = dso_local local_unnamed_addr constant [4 x i8] c\"abcd\", align 1
@WEAK = weak constant [4 x i8] c\"abcd\", align 1
@FLT = internal unnamed_addr constant [2 x float] [float 1.000000e+00, float 2.000000e+00], align 4
@PTR = internal unnamed_addr constant [2 x ptr] [ptr @MUT, ptr @MUT], align 4
@BADLEN = internal unnamed_addr constant [4 x i8] c\"ab\", align 1
@MISALIGN = internal unnamed_addr constant [2 x i32] [i32 1, i32 2], align 2
@OVERFLOW = internal unnamed_addr constant [2 x i8] [i8 1, i8 256], align 1
@UNDEF = internal unnamed_addr constant [2 x i32] [i32 1, i32 undef], align 4
@TOOBIG = internal unnamed_addr constant [70000 x i8] zeroinitializer, align 1
@SCALAR = internal unnamed_addr constant i32 7, align 4
@GOOD = internal unnamed_addr constant [4 x i8] c\"abcd\", align 1
";
        let t = ConstTable::parse(ir).expect("lazy parse succeeds despite bad neighbors");
        assert!(t.lookup("GOOD").unwrap().is_some());
        for (name, want) in [
            ("MUT", "mutable global"),
            ("EXT", "external or non-internal linkage"),
            ("WEAK", "external or non-internal linkage"),
            ("FLT", "floating-point element type"),
            ("PTR", "pointer element type"),
            ("BADLEN", "malformed string initializer"),
            ("MISALIGN", "misaligned constant global"),
            ("OVERFLOW", "invalid `i8` literal"),
            ("UNDEF", "invalid `i32` literal"),
            ("TOOBIG", "exceeds 65536 bytes"),
            ("SCALAR", "non-array constant global"),
        ] {
            let (_, err) = t.lookup(name).unwrap_err();
            assert!(err.contains(want), "@{name}: `{err}` lacks `{want}`");
        }
    }
}
