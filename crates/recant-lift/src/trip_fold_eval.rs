//! The evaluation of [`crate::trip_fold`]'s control on its constants:
//! LLVM's `add`, `sub`, `icmp` and `zext` on words of their width, with
//! the flags the constants violate refused (a poison control value), and
//! a constant as LLVM writes it.

use std::collections::HashMap;

/// An integer type's width (`iN`).
pub(crate) fn width(t: &str) -> Option<u32> {
    t.strip_prefix('i')?
        .parse()
        .ok()
        .filter(|w| (1..=64).contains(w))
}

/// Operand `o` of width `w` on the values `vals`.
pub(crate) fn value(o: &str, w: u32, vals: &HashMap<String, (u64, u32)>) -> Option<u64> {
    let o = o.trim();
    let mask = if w == 64 { u64::MAX } else { (1u64 << w) - 1 };
    match o {
        "true" => Some(1),
        "false" => Some(0),
        _ => match o.strip_prefix('%') {
            Some(n) => vals.get(n).map(|v| v.0),
            None => o.parse::<i128>().ok().map(|k| (k as u64) & mask),
        },
    }
}

/// `x` (of `w` bits) as a signed number.
fn sx(x: u64, w: u32) -> i128 {
    let top = 1i128 << (w - 1);
    let v = i128::from(x);
    if v >= top { v - 2 * top } else { v }
}

/// The value and width of control instruction `ins`, or the refusal.
pub(crate) fn evaluate(
    ins: &str,
    vals: &HashMap<String, (u64, u32)>,
) -> Result<(u64, u32), String> {
    let (_, rhs) = ins.trim().split_once(" = ").ok_or("not a value")?;
    let mut words: Vec<&str> = rhs.split_whitespace().collect();
    let op = words.remove(0);
    let flag = |f: &str, words: &mut Vec<&str>| {
        let had = words.first() == Some(&f);
        if had {
            words.remove(0);
        }
        had
    };
    let not_constant = || "an operand that is not a constant".to_string();
    let poison = |f: &str| {
        Err(format!(
            "`{f}` that the constants violate (a poison control value)"
        ))
    };
    match op {
        "add" | "sub" => {
            let nuw = flag("nuw", &mut words);
            let nsw = flag("nsw", &mut words);
            let rest = words.join(" ");
            let (t, ops) = rest.split_once(' ').ok_or("operands")?;
            let w = width(t).ok_or("a type")?;
            let (a, b) = ops.split_once(',').ok_or("two operands")?;
            let a = value(a, w, vals).ok_or_else(not_constant)?;
            let b = value(b, w, vals).ok_or_else(not_constant)?;
            let m = if w == 64 {
                u128::from(u64::MAX)
            } else {
                (1u128 << w) - 1
            };
            let (wide, signed) = if op == "add" {
                (u128::from(a) + u128::from(b), sx(a, w) + sx(b, w))
            } else {
                (
                    u128::from(a).wrapping_sub(u128::from(b)),
                    sx(a, w) - sx(b, w),
                )
            };
            let r = (wide & m) as u64;
            let unsigned_ok = if op == "add" { wide <= m } else { a >= b };
            if nuw && !unsigned_ok {
                return poison("nuw");
            }
            if nsw && sx(r, w) != signed {
                return poison("nsw");
            }
            Ok((r, w))
        }
        "icmp" => {
            let same = flag("samesign", &mut words);
            let pred = words.first().copied().ok_or("a predicate")?;
            let t = words.get(1).copied().ok_or("a type")?;
            let w = width(t).ok_or("a type")?;
            let ops = words[2..].join(" ");
            let (a, b) = ops.split_once(',').ok_or("two operands")?;
            let a = value(a, w, vals).ok_or_else(not_constant)?;
            let b = value(b, w, vals).ok_or_else(not_constant)?;
            if same && (a >> (w - 1)) != (b >> (w - 1)) {
                return poison("samesign");
            }
            let c = match pred {
                "eq" => a == b,
                "ne" => a != b,
                "ult" => a < b,
                "ule" => a <= b,
                "ugt" => a > b,
                "uge" => a >= b,
                "slt" => sx(a, w) < sx(b, w),
                "sle" => sx(a, w) <= sx(b, w),
                "sgt" => sx(a, w) > sx(b, w),
                "sge" => sx(a, w) >= sx(b, w),
                _ => return Err(format!("`icmp {pred}` in the control")),
            };
            Ok((u64::from(c), 1))
        }
        "zext" => {
            let nneg = flag("nneg", &mut words);
            let [t, a, "to", u] = words.as_slice() else {
                return Err("a `zext` of another shape".into());
            };
            let (from, to) = (width(t).ok_or("a type")?, width(u).ok_or("a type")?);
            let a = value(a, from, vals).ok_or_else(not_constant)?;
            if nneg && a >> (from - 1) == 1 {
                return poison("nneg");
            }
            Ok((a, to))
        }
        _ => Err(
            "a control instruction the fold does not evaluate (only `add`, `sub`, `icmp`, `zext`)"
                .into(),
        ),
    }
}

/// LLVM's text of constant `v` of width `w`.
pub(crate) fn literal(v: u64, w: u32) -> String {
    if w == 1 {
        return if v == 1 { "true" } else { "false" }.into();
    }
    sx(v, w).to_string()
}
