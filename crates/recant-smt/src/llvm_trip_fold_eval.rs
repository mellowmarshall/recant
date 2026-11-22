//! The evaluation of [`crate::llvm_trip_fold`]'s control on its
//! constants: LLVM's `add`, `sub`, `icmp` and `zext` on words of their
//! width, with the flags the constants violate refused (a poison control
//! value), and a constant as LLVM writes it.

use crate::llvm_ir::{Arg, Kind};

/// Constant `v` of width `w` as LLVM writes it.
pub(crate) fn constant(v: u64, w: u32) -> String {
    match w {
        1 => (v == 1).to_string(),
        64 => (v as i64).to_string(),
        _ if v >> (w - 1) == 1 => (v as i64 - (1i64 << w)).to_string(),
        _ => v.to_string(),
    }
}

/// `x` cut to `w` bits.
fn cut(x: u128, w: u32) -> u64 {
    (x & ((1u128 << w) - 1)) as u64
}

/// `x` of width `w` as a signed number.
fn signed(x: u64, w: u32) -> i128 {
    match x >> (w - 1) == 1 {
        true => i128::from(x) - (1i128 << w),
        false => i128::from(x),
    }
}

/// The value of control instruction `k` (width `w`) on `ops`, or why the
/// fold refuses it.
pub(crate) fn eval(k: &Kind, w: u32, ops: &dyn Fn(&Arg) -> Option<u64>) -> Result<u64, String> {
    let get = |a: &Arg| ops(a).ok_or("an operand that is not a constant".to_string());
    let poison = |what: &str| {
        Err(format!(
            "`{what}` that the constants violate (a poison control value)"
        ))
    };
    match k {
        Kind::Bin { op, flags, a, b } if op == "add" || op == "sub" => {
            let (x, y) = (get(a)?, get(b)?);
            let (u, s) = match op.as_str() {
                "add" => (u128::from(x) + u128::from(y), signed(x, w) + signed(y, w)),
                _ => (
                    u128::from(x).wrapping_sub(u128::from(y)),
                    signed(x, w) - signed(y, w),
                ),
            };
            let r = cut(u, w);
            for f in flags {
                let ok = match f.as_str() {
                    "nuw" if op == "add" => u >> w == 0,
                    "nuw" => x >= y,
                    "nsw" => signed(r, w) == s,
                    _ => return Err(format!("`{op} {f}` in the control")),
                };
                if !ok {
                    return poison(f);
                }
            }
            Ok(r)
        }
        Kind::Icmp {
            pred,
            samesign,
            w: aw,
            a,
            b,
        } => {
            let (x, y) = (get(a)?, get(b)?);
            if *samesign && (x >> (aw - 1)) != (y >> (aw - 1)) {
                return poison("samesign");
            }
            let (sx, sy) = (signed(x, *aw), signed(y, *aw));
            let c = match pred.as_str() {
                "eq" => x == y,
                "ne" => x != y,
                "ult" => x < y,
                "ule" => x <= y,
                "ugt" => x > y,
                "uge" => x >= y,
                "slt" => sx < sy,
                "sle" => sx <= sy,
                "sgt" => sx > sy,
                "sge" => sx >= sy,
                _ => return Err(format!("`icmp {pred}` in the control")),
            };
            Ok(u64::from(c))
        }
        Kind::Cast { op, flags, from, a } if op == "zext" => {
            let x = get(a)?;
            for f in flags {
                match f.as_str() {
                    "nneg" if x >> (from - 1) == 1 => return poison("nneg"),
                    "nneg" => {}
                    _ => return Err(format!("`zext {f}` in the control")),
                }
            }
            Ok(x)
        }
        _ => Err(
            "a control instruction the fold does not evaluate (only `add`, `sub`, `icmp`, `zext`)"
                .into(),
        ),
    }
}
