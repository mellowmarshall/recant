//! Operand syntax of the assembler: registers, memory operands, numbers,
//! labels and `+`/`-` expressions, and the range of each field.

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
    s.strip_prefix(['r', 'R'])
        .filter(|n| !n.is_empty() && n.bytes().all(|b| b.is_ascii_digit()))
        .and_then(|n| n.parse::<u32>().ok())
        .and_then(Reg::new)
        .ok_or_else(|| format!("expected a register r0..r31, found `{s}`"))
}

/// A memory operand `[rN]`.
pub fn mem(s: &str) -> Result<Reg, String> {
    let s = s.trim();
    s.strip_prefix('[')
        .and_then(|t| t.strip_suffix(']'))
        .ok_or_else(|| format!("expected a memory operand [rN], found `{s}`"))
        .and_then(reg)
}

/// A number: decimal, `0x` hexadecimal or `0b` binary, optionally negative.
fn number(s: &str) -> Option<i64> {
    let (neg, t) = match s.strip_prefix('-') {
        Some(t) => (true, t),
        None => (false, s),
    };
    let t = t.replace('_', "");
    let v = if let Some(h) = t.strip_prefix("0x").or_else(|| t.strip_prefix("0X")) {
        i64::from_str_radix(h, 16).ok()?
    } else if let Some(b) = t.strip_prefix("0b").or_else(|| t.strip_prefix("0B")) {
        i64::from_str_radix(b, 2).ok()?
    } else if !t.is_empty() && t.bytes().all(|b| b.is_ascii_digit()) {
        t.parse::<i64>().ok()?
    } else {
        return None;
    };
    Some(if neg { -v } else { v })
}

/// An expression: terms (numbers or labels, a label standing for its
/// program index) joined by `+` and `-`. A leading `-` negates the first
/// term.
pub fn eval(s: &str, labels: &Labels) -> Result<i64, String> {
    let s = s.trim();
    if s.is_empty() {
        return Err("missing operand".into());
    }
    let mut total: i64 = 0;
    let mut sign: i64 = 1;
    let mut term = String::new();
    let flush = |term: &mut String, sign: i64, total: &mut i64| -> Result<(), String> {
        let t = term.trim();
        let v = number(t)
            .or_else(|| labels.get(t).map(|&i| i64::from(i)))
            .ok_or_else(|| {
                if is_ident(t) {
                    format!("unknown label `{t}`")
                } else {
                    format!("bad number or label `{t}` in `{s}`")
                }
            })?;
        *total = total
            .checked_add(sign * v)
            .ok_or_else(|| format!("`{s}` overflows"))?;
        term.clear();
        Ok(())
    };
    for (k, c) in s.char_indices() {
        if (c == '+' || c == '-') && k > 0 && !term.trim().is_empty() {
            flush(&mut term, sign, &mut total)?;
            sign = if c == '-' { -1 } else { 1 };
        } else {
            term.push(c);
        }
    }
    flush(&mut term, sign, &mut total)?;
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
