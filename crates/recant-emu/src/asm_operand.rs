//! Operand syntax of the assembler: registers, memory operands, numbers,
//! labels and `+`/`-` expressions with unary signs, and the range of each
//! field.

use std::collections::BTreeMap;

use crate::isa::Reg;

/// Label name to program index.
pub type Labels = BTreeMap<String, u32>;

/// An identifier: a letter or `_`, then letters, digits, `_` or `.`.
pub fn is_ident(s: &str) -> bool {
    let mut cs = s.chars();
    cs.next()
        .is_some_and(|c| c.is_ascii_alphabetic() || c == '_')
        && cs.all(|c| c.is_ascii_alphanumeric() || c == '_' || c == '.')
}

/// A register operand `r0`..`r31`.
pub fn reg(s: &str) -> Result<Reg, String> {
    let s = s.trim();
    reg_named(s).ok_or_else(|| format!("expected a register r0..r31, found `{s}`"))
}

/// The register `s` names exactly (`r0`..`r31`), if it names one.
pub fn reg_named(s: &str) -> Option<Reg> {
    s.strip_prefix(['r', 'R'])
        .filter(|n| !n.is_empty() && n.bytes().all(|b| b.is_ascii_digit()))
        .and_then(|n| n.parse::<u32>().ok())
        .and_then(Reg::new)
}

/// A memory operand `[rN]`.
pub fn mem(s: &str) -> Result<Reg, String> {
    let s = s.trim();
    s.strip_prefix('[')
        .and_then(|t| t.strip_suffix(']'))
        .ok_or_else(|| format!("expected a memory operand [rN], found `{s}`"))
        .and_then(reg)
}

fn parse_digits(t: &str) -> Option<i64> {
    if let Some(h) = t.strip_prefix("0x").or_else(|| t.strip_prefix("0X")) {
        i64::from_str_radix(h, 16).ok()
    } else if let Some(b) = t.strip_prefix("0b").or_else(|| t.strip_prefix("0B")) {
        i64::from_str_radix(b, 2).ok()
    } else if !t.is_empty() && t.bytes().all(|b| b.is_ascii_digit()) {
        t.parse::<i64>().ok()
    } else {
        None
    }
}

fn number(t: &str) -> Option<i64> {
    if !t.as_bytes().contains(&b'_') {
        return parse_digits(t);
    }
    let cleaned = t.replace('_', "");
    parse_digits(&cleaned)
}

#[doc = "Evaluate an assembler arithmetic expression over numbers and labels."]
pub fn eval(s: &str, labels: &Labels) -> Result<i64, String> {
    eval_with(s, &|name| labels.get(name).copied())
}

pub(crate) fn eval_with<F: Fn(&str) -> Option<u32>>(s: &str, lookup: &F) -> Result<i64, String> {
    let s = s.trim();
    if s.is_empty() {
        return Err("missing operand".into());
    }
    if !s.as_bytes().iter().any(|&b| b == b'+' || b == b'-') {
        return number(s)
            .or_else(|| lookup(s).map(i64::from))
            .ok_or_else(|| {
                if is_ident(s) {
                    format!("unknown label `{s}`")
                } else {
                    format!("bad number or label `{s}` in `{s}`")
                }
            });
    }
    let mut total: i64 = 0;
    let mut rest = s;
    while !rest.is_empty() {
        let mut sign: i64 = 1;
        loop {
            rest = rest.trim_start();
            if let Some(r) = rest.strip_prefix('-') {
                sign = -sign;
                rest = r;
            } else if let Some(r) = rest.strip_prefix('+') {
                rest = r;
            } else {
                break;
            }
        }
        let end = rest.find(['+', '-']).unwrap_or(rest.len());
        let atom = rest[..end].trim();
        if atom.is_empty() {
            return Err(format!("missing number or label in `{s}`"));
        }
        let v = number(atom)
            .or_else(|| lookup(atom).map(i64::from))
            .ok_or_else(|| {
                if is_ident(atom) {
                    format!("unknown label `{atom}`")
                } else {
                    format!("bad number or label `{atom}` in `{s}`")
                }
            })?;
        total = total
            .checked_add(sign * v)
            .ok_or_else(|| format!("`{s}` overflows"))?;
        rest = &rest[end..];
    }
    Ok(total)
}

/// `v` as the raw bits of a `bits`-wide field: it must lie in
/// `-2^(bits-1) ..= 2^bits - 1` (signed or unsigned spelling).
pub fn field(v: i64, bits: u32, what: &str) -> Result<u32, String> {
    let lo = -(1i64 << (bits - 1));
    let hi = (1i64 << bits) - 1;
    if v < lo || v > hi {
        return Err(format!("{what} {v} does not fit in {bits} bits"));
    }
    Ok((v as u64 & ((1u64 << bits) - 1)) as u32)
}

/// `v` as the raw bits of a signed `bits`-wide offset: it must lie in
/// `-2^(bits-1) ..= 2^(bits-1) - 1`.
pub fn signed_field(v: i64, bits: u32, what: &str) -> Result<u32, String> {
    let lim = 1i64 << (bits - 1);
    if v < -lim || v >= lim {
        return Err(format!(
            "{what} {v} is out of range: a {bits}-bit offset is {}..={}",
            -lim,
            lim - 1
        ));
    }
    Ok((v as u64 & ((1u64 << bits) - 1)) as u32)
}

/// A shift amount, 0..=31.
pub fn shamt(v: i64) -> Result<Reg, String> {
    u32::try_from(v)
        .ok()
        .and_then(Reg::new)
        .ok_or_else(|| format!("shift amount {v} is not in 0..=31"))
}

/// A count or size, at least 0.
pub fn count(v: i64, what: &str) -> Result<usize, String> {
    usize::try_from(v).map_err(|_| format!("{what} {v} is negative"))
}
