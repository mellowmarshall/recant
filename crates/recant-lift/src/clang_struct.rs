//! Module-level LLVM struct type parsing and RV32IM ABI layout computation for
//! the clang front (`crate::clang`, #4, #51, #53).
//!
//! Parses `%struct.Name = type { ... }` declarations under the RV32IM data
//! layout (`e-m:e-p:32:32-i64:64-n32-S128`), computing exact field byte
//! offsets, ABI alignment, and padded struct sizes strictly for supported
//! integer (`i8`, `i16`, `i32`, `i64`), fixed-length array (`[N x T]`, `N > 0`),
//! and acyclic nested `%struct.*` members.
//!
//! Resolution is lazy per referenced type so an unrelated unsupported struct
//! declaration (such as a packed or float-bearing struct used by a neighboring
//! refused function in the same module) does not block lifting a valid struct
//! neighbor, while any function referencing an unsupported struct fails closed
//! by name.

use std::collections::{HashMap, HashSet};

/// Upper bound on nested struct/array type recursion depth.
const MAX_TYPE_DEPTH: usize = 32;

/// A resolved RV32IM struct/array member type.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum MemberTy {
    Int {
        bytes: u32,
    },
    Array {
        elem: Box<MemberTy>,
        len: u32,
        size: u32,
        align: u32,
    },
    Struct(StructLayout),
}

impl MemberTy {
    pub(crate) fn size(&self) -> u32 {
        match self {
            MemberTy::Int { bytes } => *bytes,
            MemberTy::Array { size, .. } => *size,
            MemberTy::Struct(s) => s.size,
        }
    }

    pub(crate) fn align(&self) -> u32 {
        match self {
            MemberTy::Int { bytes } => *bytes,
            MemberTy::Array { align, .. } => *align,
            MemberTy::Struct(s) => s.align,
        }
    }
}

/// One field of a resolved RV32IM struct layout.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct StructField {
    pub(crate) offset: u32,
    pub(crate) ty: MemberTy,
}

/// Exact RV32IM ABI layout of a `%struct.*` type.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct StructLayout {
    pub(crate) size: u32,
    pub(crate) align: u32,
    pub(crate) fields: Vec<StructField>,
}

/// Parsed module-level LLVM `%name = type ...` declarations with cached lazy
/// RV32IM layout resolution.
#[derive(Debug, Default)]
pub(crate) struct StructTable {
    raw: HashMap<String, String>,
    decl_lines: HashSet<usize>,
    cache: HashMap<String, Result<StructLayout, String>>,
}

/// Is `name` a valid unquoted LLVM named type (`%ident`)?
fn is_type_name(name: &str) -> bool {
    let Some(rest) = name.strip_prefix('%') else {
        return false;
    };
    !rest.is_empty()
        && rest
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b"._$-".contains(&b))
}

/// Is `rhs` a single balanced module-level `type` body (`opaque`, `{ ... }`, or
/// `<{ ... }>`) with no trailing second entity or string quotes on the line?
fn is_single_type_rhs(rhs: &str) -> bool {
    if rhs == "opaque" {
        return true;
    }
    let (open, close) = if rhs.starts_with("<{") && rhs.ends_with("}>") {
        (2, 2)
    } else if rhs.starts_with('{') && rhs.ends_with('}') {
        (1, 1)
    } else {
        return false;
    };
    if rhs.len() < open + close || rhs.contains('=') || rhs.contains('"') {
        return false;
    }
    let mut stack = Vec::new();
    let bytes = rhs.as_bytes();
    for (i, &b) in bytes.iter().enumerate() {
        match b {
            b'{' => stack.push(b'}'),
            b'[' => stack.push(b']'),
            b'<' => stack.push(b'>'),
            b'(' => stack.push(b')'),
            b'}' | b']' | b'>' | b')' => {
                if stack.pop() != Some(b) {
                    return false;
                }
                if stack.is_empty() && i + 1 != bytes.len() {
                    return false;
                }
            }
            _ => {}
        }
    }
    stack.is_empty()
}

fn align_up(offset: u32, align: u32) -> Option<u32> {
    let mask = align.checked_sub(1)?;
    offset.checked_add(mask).map(|v| v & !mask)
}

fn parse_pos_nat(s: &str) -> Option<u32> {
    if s.is_empty() || s.starts_with('0') || !s.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    s.parse::<u32>().ok().filter(|&n| n > 0)
}

impl StructTable {
    /// Scan module-level `%name = type ...` lines outside function bodies.
    pub(crate) fn parse(ir: &str) -> Result<Self, (usize, String)> {
        let mut table = StructTable::default();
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
            if l.starts_with(' ')
                || l.ends_with(' ')
                || l.contains('/')
                || !l.bytes().all(|b| (b' '..=b'~').contains(&b))
            {
                continue;
            }
            let text = crate::gate_text::uncommented(l).trim_end();
            let Some((name, rhs)) = text.split_once(" = type ") else {
                continue;
            };
            let rhs = rhs.trim();
            if !is_type_name(name) || !is_single_type_rhs(rhs) {
                continue;
            }
            let line_no = k + 1;
            if table
                .raw
                .insert(name.to_string(), rhs.to_string())
                .is_some()
            {
                return Err((
                    line_no,
                    format!("clang C: duplicate struct type definition `{name}`"),
                ));
            }
            table.decl_lines.insert(line_no);
        }
        Ok(table)
    }

    /// Was 1-based clang line `line` a recognized module-level `%name = type`
    /// declaration to omit from the strict gate's module text?
    pub(crate) fn is_decl_line(&self, line: usize) -> bool {
        self.decl_lines.contains(&line)
    }

    /// Resolve an LLVM type `ty` (integer, `[N x T]`, or `%struct.*`) under
    /// RV32IM ABI alignment.
    pub(crate) fn resolve_type(&mut self, ty: &str) -> Result<MemberTy, String> {
        let mut visiting = HashSet::new();
        self.resolve_type_inner(ty.trim(), 0, &mut visiting)
    }

    fn resolve_type_inner(
        &mut self,
        ty: &str,
        depth: usize,
        visiting: &mut HashSet<String>,
    ) -> Result<MemberTy, String> {
        if depth > MAX_TYPE_DEPTH {
            return Err(format!(
                "struct type nesting depth exceeds {MAX_TYPE_DEPTH}"
            ));
        }
        match ty {
            "i8" => Ok(MemberTy::Int { bytes: 1 }),
            "i16" => Ok(MemberTy::Int { bytes: 2 }),
            "i32" => Ok(MemberTy::Int { bytes: 4 }),
            "i64" => Ok(MemberTy::Int { bytes: 8 }),
            "float" | "double" | "half" | "bfloat" | "fp128" | "x86_fp80" | "ppc_fp128" => {
                Err(format!("floating-point struct member type `{ty}`"))
            }
            "ptr" => Err("pointer struct member type `ptr`".into()),
            _ if ty.starts_with('[') && ty.ends_with(']') => {
                let inner = &ty[1..ty.len() - 1];
                let Some((count, elem_raw)) = inner.split_once(" x ") else {
                    return Err(format!("malformed array type `{ty}`"));
                };
                let Some(len) = parse_pos_nat(count.trim()) else {
                    return Err(format!("invalid array length in `{ty}`"));
                };
                let elem = self.resolve_type_inner(elem_raw.trim(), depth + 1, visiting)?;
                let size = len
                    .checked_mul(elem.size())
                    .filter(|&s| s <= i32::MAX as u32)
                    .ok_or_else(|| format!("array type `{ty}` size overflow"))?;
                let align = elem.align();
                Ok(MemberTy::Array {
                    elem: Box::new(elem),
                    len,
                    size,
                    align,
                })
            }
            _ if ty.starts_with("%struct.") && is_type_name(ty) => self
                .resolve_struct(ty, depth + 1, visiting)
                .map(MemberTy::Struct),
            _ if ty.starts_with("<{") => Err(format!("packed struct type `{ty}`")),
            _ if ty.starts_with('%') => Err(format!("unsupported named type `{ty}`")),
            _ => Err(format!("unsupported struct member type `{ty}`")),
        }
    }

    fn resolve_struct(
        &mut self,
        name: &str,
        depth: usize,
        visiting: &mut HashSet<String>,
    ) -> Result<StructLayout, String> {
        if depth > MAX_TYPE_DEPTH {
            return Err(format!(
                "struct type nesting depth exceeds {MAX_TYPE_DEPTH}"
            ));
        }
        if let Some(cached) = self.cache.get(name) {
            return cached.clone();
        }
        if !visiting.insert(name.to_string()) {
            return Err(format!("cyclic struct `{name}`"));
        }
        let res = self.compute_struct(name, depth, visiting);
        visiting.remove(name);
        self.cache.insert(name.to_string(), res.clone());
        res
    }

    fn compute_struct(
        &mut self,
        name: &str,
        depth: usize,
        visiting: &mut HashSet<String>,
    ) -> Result<StructLayout, String> {
        let Some(rhs) = self.raw.get(name).cloned() else {
            return Err(format!("unknown struct `{name}`"));
        };
        if rhs == "opaque" {
            return Err(format!("opaque struct `{name}`"));
        }
        if rhs.starts_with("<{") && rhs.ends_with("}>") {
            return Err(format!("packed struct `{name}`"));
        }
        let Some(inner) = rhs.strip_prefix('{').and_then(|s| s.strip_suffix('}')) else {
            return Err(format!("unsupported struct body for `{name}`"));
        };
        let inner = inner.trim();
        if inner.is_empty() {
            return Err(format!("empty struct `{name}`"));
        }
        let mut offset = 0u32;
        let mut max_align = 1u32;
        let mut fields = Vec::new();
        for part in crate::parse::parts(inner) {
            if part.is_empty() {
                return Err(format!("empty field in struct `{name}`"));
            }
            let ty = self.resolve_type_inner(part, depth + 1, visiting)?;
            let fa = ty.align();
            let fs = ty.size();
            offset = align_up(offset, fa)
                .ok_or_else(|| format!("struct `{name}` field offset overflow"))?;
            fields.push(StructField { offset, ty });
            offset = offset
                .checked_add(fs)
                .ok_or_else(|| format!("struct `{name}` size overflow"))?;
            max_align = max_align.max(fa);
        }
        let size = align_up(offset, max_align)
            .filter(|&s| s <= i32::MAX as u32)
            .ok_or_else(|| format!("struct `{name}` size overflow"))?;
        Ok(StructLayout {
            size,
            align: max_align,
            fields,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::{MemberTy, StructTable};

    #[test]
    fn rv32im_abi_layout_matches_alignment_and_nested_structs() {
        let ir = "\
%struct.mixed = type { i8, i16, i32, i64 }
%struct.pad = type { i32, i8 }
%struct.outer = type { i8, %struct.inner, [2 x %struct.pad] }
%struct.inner = type { [4 x i16], i32 }
";
        let mut t = StructTable::parse(ir).expect("parses");
        for line in 1..=4 {
            assert!(t.is_decl_line(line));
        }
        let MemberTy::Struct(mixed) = t.resolve_type("%struct.mixed").expect("mixed") else {
            panic!("expected struct");
        };
        assert_eq!((mixed.size, mixed.align), (16, 8));
        assert_eq!(
            mixed.fields.iter().map(|f| f.offset).collect::<Vec<_>>(),
            vec![0, 2, 4, 8]
        );
        let MemberTy::Struct(pad) = t.resolve_type("%struct.pad").expect("pad") else {
            panic!("expected struct");
        };
        assert_eq!((pad.size, pad.align), (8, 4));
        let MemberTy::Struct(outer) = t.resolve_type("%struct.outer").expect("outer") else {
            panic!("expected struct");
        };
        assert_eq!((outer.size, outer.align), (32, 4));
        assert_eq!(
            outer.fields.iter().map(|f| f.offset).collect::<Vec<_>>(),
            vec![0, 4, 16]
        );
    }

    #[test]
    fn unsupported_struct_shapes_fail_closed_by_name() {
        let ir = "\
%struct.packed = type <{ i8, i32 }>
%struct.flt = type { float, i32 }
%struct.dbl = type { double }
%struct.ptr_s = type { ptr, i32 }
%struct.empty = type {}
%struct.op = type opaque
%struct.cyc_a = type { %struct.cyc_b }
%struct.cyc_b = type { %struct.cyc_a }
%struct.zero_arr = type { [0 x i32] }
%struct.weird_int = type { i24 }
%union.u = type { i32 }
%struct.good = type { i32, i32 }
";
        let mut t = StructTable::parse(ir).expect("module with mixed good/bad structs parses");
        assert!(t.resolve_type("%struct.good").is_ok());
        for (name, want) in [
            ("%struct.packed", "packed struct"),
            ("%struct.flt", "floating-point"),
            ("%struct.dbl", "floating-point"),
            ("%struct.ptr_s", "pointer"),
            ("%struct.empty", "empty struct"),
            ("%struct.op", "opaque struct"),
            ("%struct.cyc_a", "cyclic struct"),
            ("%struct.zero_arr", "invalid array length"),
            ("%struct.weird_int", "unsupported struct member"),
            ("%struct.missing", "unknown struct"),
            ("%union.u", "unsupported named type"),
        ] {
            let err = t.resolve_type(name).unwrap_err();
            assert!(err.contains(want), "{name}: `{err}` lacks `{want}`");
        }
    }

    #[test]
    fn duplicate_struct_definitions_are_refused() {
        let ir = "%struct.a = type { i32 }\n%struct.a = type { i32, i32 }\n";
        let err = StructTable::parse(ir).unwrap_err();
        assert_eq!(err.0, 2);
        assert!(err.1.contains("duplicate"), "{}", err.1);
    }
}
