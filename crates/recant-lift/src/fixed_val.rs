//! The values of `crate::fixed`'s walk (#1031) and the evaluation of its
//! control: LLVM's integer instructions on constants, with every flag the
//! constants violate refused by name (a poison value), and a constant as
//! LLVM writes it. recant-smt evaluates apart (`llvm_fixed_val`).

use std::collections::HashMap;

/// A value of the walk.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum Val {
    /// A constant of its width (bits above it 0).
    Int(u64, u32),
    /// A 128-bit constant (loaded from zero- or constant-filled local memory).
    Int128(u128),
    /// A value of the written text: its operand text and width.
    Data(String, u32),
    /// A pointer into array `k` of the walk, at a byte offset.
    Ptr(usize, i64),
    /// A pointer into constant global table `t` of the walk, at a byte offset.
    Table(usize, i64),
    /// `null`.
    Null,
    /// `undef` (#1025): a `select` arm the walk picked, refused where
    /// any line uses it.
    Undef,
}

/// The values by name.
pub(crate) type Env = HashMap<String, Val>;

/// The width of integer type `t` (`i1` to `i64`).
pub(crate) fn width(t: &str) -> Option<u32> {
    match t {
        "i1" => Some(1),
        "i8" => Some(8),
        "i16" => Some(16),
        "i32" => Some(32),
        "i64" => Some(64),
        _ => None,
    }
}

/// The bits of width `w`.
pub(crate) fn mask(w: u32) -> u64 {
    if w >= 64 { u64::MAX } else { (1u64 << w) - 1 }
}

/// `x` of `w` bits as a signed number.
fn signed(x: u64, w: u32) -> i128 {
    let v = i128::from(x);
    if w < 128 && x >> (w - 1) & 1 == 1 {
        v - (1i128 << w)
    } else {
        v
    }
}

/// LLVM's text of constant `v` of width `w`.
pub(crate) fn literal(v: u64, w: u32) -> String {
    match w {
        1 if v == 1 => "true".into(),
        1 => "false".into(),
        _ => signed(v, w).to_string(),
    }
}

/// Operand `o` (one token, a trailing `,` dropped) of width `w` (`None`:
/// a pointer) on `env`.
pub(crate) fn operand(o: &str, w: Option<u32>, env: &Env) -> Result<Val, String> {
    let o = o.trim().trim_end_matches(',');
    if let Some(n) = o.strip_prefix('%') {
        return env
            .get(n)
            .cloned()
            .ok_or_else(|| format!("`%{n}`, which no line the walk ran defines"));
    }
    match (o, w) {
        ("null", None) => Ok(Val::Null),
        ("undef", Some(_)) => Ok(Val::Undef),
        ("true", Some(1)) => Ok(Val::Int(1, 1)),
        ("false", Some(1)) => Ok(Val::Int(0, 1)),
        (_, Some(128)) => match o.parse::<i128>() {
            Ok(k) => Ok(Val::Int128(k as u128)),
            Err(_) => Err(format!("an operand `{o}` the walk does not read")),
        },
        (_, Some(w)) => match o.parse::<i128>() {
            Ok(k) => Ok(Val::Int((k as u64) & mask(w), w)),
            Err(_) => Err(format!("an operand `{o}` the walk does not read")),
        },
        _ => Err(format!("an operand `{o}` the walk does not read")),
    }
}

/// The text a value is written as in a line of the text: a constant's
/// literal or the value's operand; a pointer or `undef` is refused.
pub(crate) fn text(v: &Val) -> Result<String, String> {
    match v {
        Val::Int(k, w) => Ok(literal(*k, *w)),
        Val::Int128(k) => Ok((*k as i128).to_string()),
        Val::Data(t, _) => Ok(t.clone()),
        Val::Undef => Err(UNDEF.into()),
        Val::Ptr(..) | Val::Table(..) | Val::Null => {
            Err("a pointer as an operand of an integer instruction".into())
        }
    }
}

/// Why a use of `undef` is refused (#1025).
pub(crate) const UNDEF: &str = "a use of `undef` (a `select` arm the walk picked)";

/// The refusal of flag `f` that the constants violate.
fn poison(f: &str) -> String {
    format!("`{f}` that the constants violate (a poison value)")
}

/// `op` with `flags` on constants `a`, `b` of width `w`.
pub(crate) fn binary(op: &str, flags: &[&str], w: u32, a: u64, b: u64) -> Result<u64, String> {
    let (m, has) = (mask(w), |f: &str| flags.contains(&f));
    let (sa, sb) = (signed(a, w), signed(b, w));
    let (wide, exact): (u128, i128) = match op {
        "add" => (u128::from(a) + u128::from(b), sa + sb),
        "sub" => (u128::from(a).wrapping_sub(u128::from(b)), sa - sb),
        "mul" => (u128::from(a) * u128::from(b), sa * sb),
        "shl" | "lshr" | "ashr" if b >= u64::from(w) => {
            return Err(poison(&format!("{op} by {b}")));
        }
        "shl" => (u128::from(a) << b, sa << b),
        "lshr" => (u128::from(a >> b), 0),
        "ashr" => ((sa >> b) as u128, 0),
        "sdiv" => {
            if sb == 0 {
                return Err(poison("sdiv by 0"));
            }
            let min = -(1i128 << (w - 1));
            if sa == min && sb == -1 {
                return Err(poison("sdiv overflow"));
            }
            if has("exact") && sa % sb != 0 {
                return Err(poison("exact"));
            }
            return Ok(((sa / sb) as u64) & m);
        }
        "and" => (u128::from(a & b), 0),
        "or" => (u128::from(a | b), 0),
        "xor" => (u128::from(a ^ b), 0),
        _ => return Err(format!("a constant `{op}` the walk does not evaluate")),
    };
    let r = (wide as u64) & m;
    let unsigned = match op {
        "sub" => a >= b,
        _ => wide <= u128::from(m),
    };
    if has("nuw") && !unsigned {
        return Err(poison("nuw"));
    }
    if has("nsw") && signed(r, w) != exact {
        return Err(poison("nsw"));
    }
    if has("exact") && (a & mask(b as u32)) != 0 {
        return Err(poison("exact"));
    }
    if has("disjoint") && a & b != 0 {
        return Err(poison("disjoint"));
    }
    Ok(r)
}

/// `icmp [samesign] pred` on constants `a`, `b` of width `w`.
pub(crate) fn icmp(pred: &str, same: bool, w: u32, a: u64, b: u64) -> Result<bool, String> {
    if same && (a >> (w - 1)) != (b >> (w - 1)) {
        return Err(poison("samesign"));
    }
    let (sa, sb) = (signed(a, w), signed(b, w));
    Ok(match pred {
        "eq" => a == b,
        "ne" => a != b,
        "ult" => a < b,
        "ule" => a <= b,
        "ugt" => a > b,
        "uge" => a >= b,
        "slt" => sa < sb,
        "sle" => sa <= sb,
        "sgt" => sa > sb,
        "sge" => sa >= sb,
        _ => return Err(format!("`icmp {pred}`")),
    })
}

/// Cast `op` with `flags` of constant `a` from width `j` to `k`.
pub(crate) fn cast(op: &str, flags: &[&str], (j, k): (u32, u32), a: u64) -> Result<u64, String> {
    let has = |f: &str| flags.contains(&f);
    match op {
        "zext" if has("nneg") && a >> (j - 1) == 1 => Err(poison("nneg")),
        "zext" => Ok(a),
        "sext" => Ok((signed(a, j) as u64) & mask(k)),
        "trunc" if has("nuw") && a > mask(k) => Err(poison("nuw")),
        "trunc" if has("nsw") && signed(a, j) != signed(a & mask(k), k) => Err(poison("nsw")),
        "trunc" => Ok(a & mask(k)),
        _ => Err(format!("a constant `{op}` the walk does not evaluate")),
    }
}

/// The words of instruction text `rhs` (after `%v = `), each trailing `,`
/// kept.
pub(crate) fn words(rhs: &str) -> Vec<&str> {
    rhs.split_whitespace().collect()
}

/// The flags of `ws` from index `at` on that `allowed` names, and the
/// index after them.
pub(crate) fn flags<'a>(ws: &[&'a str], at: usize, allowed: &[&str]) -> (Vec<&'a str>, usize) {
    let mut i = at;
    let mut out = Vec::new();
    while i < ws.len() && allowed.contains(&ws[i]) {
        out.push(ws[i]);
        i += 1;
    }
    (out, i)
}

/// The integer opcodes the walk reads and the flags each takes.
pub(crate) const BINARY: [(&str, &[&str]); 10] = [
    ("add", &["nuw", "nsw"]),
    ("sub", &["nuw", "nsw"]),
    ("mul", &["nuw", "nsw"]),
    ("shl", &["nuw", "nsw"]),
    ("lshr", &["exact"]),
    ("ashr", &["exact"]),
    ("sdiv", &["exact"]),
    ("and", &[]),
    ("or", &["disjoint"]),
    ("xor", &[]),
];

/// The casts and their flags.
pub(crate) const CASTS: [(&str, &[&str]); 3] = [
    ("zext", &["nneg"]),
    ("sext", &[]),
    ("trunc", &["nuw", "nsw"]),
];

#[cfg(test)]
mod tests {
    use super::*;

    /// Flags the constants violate are refused; the rest evaluate.
    #[test]
    fn constants_and_poison() {
        assert_eq!(binary("add", &["nuw", "nsw"], 32, 172, 4), Ok(176));
        assert!(binary("add", &["nuw"], 8, 255, 1).is_err());
        assert!(binary("sub", &["nuw"], 32, 0, 1).is_err());
        assert!(binary("shl", &[], 8, 1, 8).is_err());
        assert_eq!(binary("shl", &[], 8, 0x80, 1), Ok(0));
        assert!(binary("or", &["disjoint"], 8, 1, 3).is_err());
        assert_eq!(icmp("slt", false, 8, 0x80, 0), Ok(true));
        assert!(icmp("ult", true, 32, 0xffff_ffff, 1).is_err());
        assert_eq!(cast("sext", &[], (8, 32), 0x80), Ok(0xffff_ff80));
        assert!(cast("trunc", &["nuw"], (32, 8), 256).is_err());
        assert_eq!(literal(0xff, 8), "-1");
        assert_eq!(literal(1, 1), "true");
    }
}
