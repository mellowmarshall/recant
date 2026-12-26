//! Parsing and scanning for typed local `alloca` arrays (#507, #462).

use crate::local::MAX_COPY;
use crate::local_region::Kind;
use crate::parse::parts;
use crate::target::Target;
use std::collections::{HashMap, HashSet};

/// Maximum element count of a dynamically-indexed local array.
pub(crate) const MAX_ARRAY_ELEMS: u32 = 64;

/// Parsed layout of an `alloca [N x iW], align A` instruction.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct AllocaLayout {
    pub(crate) align: u64,
    pub(crate) elem_bits: u32,
    pub(crate) total_bytes: u32,
}

/// Element specification for a local array managed by [`crate::local_array`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct ArraySpec {
    pub(crate) elem_bits: u32,
    pub(crate) elem_bytes: u32,
    pub(crate) len: u32,
    pub(crate) kind: Kind,
}

impl ArraySpec {
    pub(crate) fn ty(self) -> &'static str {
        match self.elem_bits {
            8 => "i8",
            16 => "i16",
            32 => "i32",
            64 => "i64",
            _ => "",
        }
    }
}

/// Parsed base type of a `getelementptr` instruction.
#[derive(Clone, Copy, Debug)]
pub(crate) enum GepTy {
    Scalar(u32),
    Array { count: u32, elem_bytes: u32 },
}

fn int_bits(ty: &str) -> Option<u32> {
    match ty.trim() {
        "i8" => Some(8),
        "i16" => Some(16),
        "i32" => Some(32),
        "i64" => Some(64),
        _ => None,
    }
}

fn kind_of(bits: u32) -> Option<Kind> {
    match bits {
        8 => Some(Kind::Cell),
        16 => Some(Kind::Half),
        32 => Some(Kind::Word),
        64 => Some(Kind::Wide),
        _ => None,
    }
}

/// Parse `alloca [N x iW], align A` operands into an [`AllocaLayout`].
pub(crate) fn parse_alloca(ps: &[&str]) -> Option<AllocaLayout> {
    if ps.len() != 2 {
        return None;
    }
    let align = ps[1].strip_prefix("align ")?.trim().parse::<u64>().ok()?;
    if !align.is_power_of_two() || align > (1 << 32) {
        return None;
    }
    let inner = ps[0].trim().strip_prefix('[')?.strip_suffix(']')?;
    let (n_str, ty_str) = inner.split_once(" x ")?;
    let count = n_str.trim().parse::<u32>().ok()?;
    let elem_bits = int_bits(ty_str)?;
    let total_bytes = count.checked_mul(elem_bits / 8)?;
    (count > 0 && total_bytes <= MAX_COPY).then_some(AllocaLayout {
        align,
        elem_bits,
        total_bytes,
    })
}

/// Parse the base type of a `getelementptr` instruction.
pub(crate) fn parse_gep_ty(ty: &str) -> Option<GepTy> {
    let ty = ty.trim();
    if let Some(bits) = int_bits(ty) {
        return Some(GepTy::Scalar(bits / 8));
    }
    let inner = ty.strip_prefix('[')?.strip_suffix(']')?;
    let (n_str, elem_str) = inner.split_once(" x ")?;
    let count = n_str.trim().parse::<u32>().ok().filter(|&n| n > 0)?;
    let elem_bits = int_bits(elem_str)?;
    Some(GepTy::Array {
        count,
        elem_bytes: elem_bits / 8,
    })
}

/// Strip optional `inbounds` and `nuw` flags from `ps[0]`.
pub(crate) fn gep_flags(head: &str) -> (bool, bool, &str) {
    let (inbounds, rest) = match head.strip_prefix("inbounds ") {
        Some(r) => (true, r),
        None => (false, head),
    };
    let (nuw, ty) = match rest.strip_prefix("nuw ") {
        Some(r) => (true, r),
        None => (false, rest),
    };
    (inbounds, nuw, ty)
}

/// Compute the constant byte offset of a 1-index or 2-index `getelementptr`.
pub(crate) fn const_gep_offset(
    ps: &[&str],
    target: Target,
    off: u32,
    total_bytes: u32,
) -> Option<u32> {
    let (inbounds, nuw, ty_str) = gep_flags(ps.first()?);
    let ty = parse_gep_ty(ty_str)?;
    let end = if inbounds {
        i64::from(total_bytes)
    } else {
        i64::from(u32::MAX)
    };
    match ps.len() {
        3 => {
            let stride = match ty {
                GepTy::Scalar(b) => i64::from(b),
                GepTy::Array { count, elem_bytes } => {
                    i64::from(count).checked_mul(i64::from(elem_bytes))?
                }
            };
            let k = target.after_index(ps[2])?.trim().parse::<i64>().ok()?;
            if nuw && k < 0 {
                return None;
            }
            let at = i64::from(off).checked_add(stride.checked_mul(k)?)?;
            (0..=end).contains(&at).then_some(at as u32)
        }
        4 => {
            let GepTy::Array { count, elem_bytes } = ty else {
                return None;
            };
            let k0 = target.after_index(ps[2])?.trim().parse::<i64>().ok()?;
            let k1 = target.after_index(ps[3])?.trim().parse::<i64>().ok()?;
            if nuw && (k0 < 0 || k1 < 0) {
                return None;
            }
            if inbounds && (k0 != 0 || k1 < 0 || k1 > i64::from(count)) {
                return None;
            }
            let d0 = i64::from(count)
                .checked_mul(i64::from(elem_bytes))?
                .checked_mul(k0)?;
            let d1 = i64::from(elem_bytes).checked_mul(k1)?;
            let at = i64::from(off).checked_add(d0)?.checked_add(d1)?;
            (0..=end).contains(&at).then_some(at as u32)
        }
        _ => None,
    }
}

fn split_line(raw: &str) -> (&str, Option<(String, &str)>) {
    let text = crate::line::text(raw).unwrap_or_default().trim();
    (text, crate::line::assignment(text))
}

/// rustc initializes a four-byte zero array with a single aligned word.
/// Only the exact, whole-object zero store can stand in for a fill.
pub(crate) fn zero_word(ps: &[&str], root: &str) -> bool {
    matches!(ps, ["i32 0", dst, "align 4"] if dst.strip_prefix("ptr %") == Some(root))
}

/// Scan `body` for local arrays (outside `cell_arrays`) needing typed or
/// dynamically-indexed lowering.
pub(crate) fn scan(
    body: &[(usize, String)],
    cell_arrays: &HashSet<String>,
) -> Result<HashMap<String, ArraySpec>, (usize, String)> {
    let mut allocas = std::collections::BTreeMap::new();
    let mut root: HashMap<String, String> = HashMap::new();
    let mut has_dyn: HashSet<String> = HashSet::new();
    let mut has_memcpy: HashSet<String> = HashSet::new();
    let mut widths: HashMap<String, HashSet<u32>> = HashMap::new();
    for (line, raw) in body {
        let (_, Some((v, rhs))) = split_line(raw) else {
            continue;
        };
        let (op, rest) = rhs.split_once(' ').unwrap_or((rhs, ""));
        let ps = parts(rest);
        if op == "alloca" {
            if !cell_arrays.contains(&v)
                && let Some(layout) = parse_alloca(&ps)
            {
                allocas.insert(v.clone(), (*line, layout));
                root.insert(v.clone(), v);
            }
        } else if op == "getelementptr" {
            let base = ps.get(1).and_then(|b| crate::line::operand(b));
            let Some(r) = base
                .filter(|(s, _)| *s == '%')
                .and_then(|(_, b)| root.get(&b).cloned())
            else {
                continue;
            };
            let is_dyn = ps.get(2).is_some_and(|i| i.contains('%'))
                || ps.get(3).is_some_and(|i| i.contains('%'));
            if is_dyn {
                has_dyn.insert(r.clone());
            }
            root.insert(v, r);
        }
    }
    for (_, raw) in body {
        let (text, def) = split_line(raw);
        if text.contains("@llvm.memcpy.") {
            for (sigil, n) in crate::line::names(text).unwrap_or_default() {
                if sigil == '%'
                    && let Some(r) = root.get(&n)
                {
                    has_memcpy.insert(r.clone());
                }
            }
        } else if let Some((_, rhs)) = def
            && let Some(rest) = rhs.strip_prefix("load ")
        {
            let ps = parts(rest);
            if let Some(b) = ps.first().and_then(|t| int_bits(t))
                && let Some(('%', p)) = ps.get(1).and_then(|t| crate::line::operand(t))
                && let Some(r) = root.get(&p)
            {
                widths.entry(r.clone()).or_default().insert(b);
            }
        } else if let Some(rest) = text.strip_prefix("store ") {
            let ps = parts(rest);
            let ty = ps.first().and_then(|t| t.split_whitespace().next());
            if let Some(b) = ty.and_then(int_bits)
                && let Some(('%', p)) = ps.get(1).and_then(|t| crate::line::operand(t))
                && let Some(r) = root.get(&p)
                && !(allocas[r].1.total_bytes == 4 && allocas[r].1.align >= 4 && zero_word(&ps, r))
            {
                widths.entry(r.clone()).or_default().insert(b);
            }
        }
    }
    let mut out = HashMap::new();
    for (name, (line, layout)) in allocas {
        if has_memcpy.contains(&name) {
            continue;
        }
        let ws = widths.get(&name);
        let dynamic = has_dyn.contains(&name);
        let mismatched = ws.is_some_and(|widths| {
            (dynamic && widths.len() > 1)
                || (layout.elem_bits != 8 && widths.iter().any(|&w| w != layout.elem_bits))
        });
        if mismatched {
            return Err((
                line,
                format!("a local array `%{name}` with incompatible access widths"),
            ));
        }
        let needs_typed = dynamic || ws.is_some_and(|s| s.contains(&8) || s.contains(&16));
        if !needs_typed {
            continue;
        }
        let elem_bits = match ws.map(|s| s.len()) {
            Some(1) => *ws
                .and_then(|s| s.iter().next())
                .unwrap_or(&layout.elem_bits),
            None => layout.elem_bits,
            _ => continue,
        };
        let elem_bytes = elem_bits / 8;
        if elem_bytes == 0 || !layout.total_bytes.is_multiple_of(elem_bytes) {
            continue;
        }
        let len = layout.total_bytes / elem_bytes;
        if len == 0 || (has_dyn.contains(&name) && len > MAX_ARRAY_ELEMS) {
            continue;
        }
        if let Some(kind) = kind_of(elem_bits) {
            out.insert(
                name,
                ArraySpec {
                    elem_bits,
                    elem_bytes,
                    len,
                    kind,
                },
            );
        }
    }
    Ok(out)
}
