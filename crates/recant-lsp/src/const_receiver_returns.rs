use crate::const_array_shape::{UNKNOWN, element, transposed};
use crate::const_let_methods::BYTES;
use crate::const_receiver::{Receiver, typed};

pub(crate) fn returns(name: &str, inner: &str) -> Option<String> {
    let kind = typed(inner)?;
    let sequence = kind.sequence();
    let same = || Some(inner.to_owned());
    let scalar = |ty: &&str| typed(ty).is_some_and(|kind| !kind.sequence());
    match name {
        _ if crate::const_pow_div_catalog::listed(name) => {
            crate::const_pow_div_catalog::returns(name, inner)
        }
        "len" | "count" | "count_ones" | "count_zeros" | "leading_zeros" | "trailing_zeros"
        | "ilog2" | "leading_ones" | "trailing_ones" | "ilog10" | "ilog" => Some("u32".into()),
        "to_le_bytes" | "to_be_bytes" | "abs_diff" if sequence => None,
        "to_le_bytes" | "to_be_bytes" => Some("[u8; _]".into()),
        "to_ascii_uppercase" | "to_ascii_lowercase" if kind.ascii() => same(),
        "set" | "swap" | "fill" if sequence => same(),
        "abs_diff" => Some(
            match inner {
                "i8" | "u8" => "u8",
                "i16" | "u16" => "u16",
                "i64" | "u64" => "u64",
                _ => "u32",
            }
            .into(),
        ),
        "rotate_left" | "rotate_right" | "min" | "max" if !sequence => same(),
        "sort" if sequence => element(inner)
            .filter(|item| *item == UNKNOWN || scalar(item))
            .and_then(|_| same()),
        "rotate_left" | "rotate_right" | "reverse" | "concat" | "slice" | "take" | "repeat"
        | "skip"
            if sequence =>
        {
            same()
        }
        "split_at" if sequence => Some(format!("({inner}, {inner})")),
        "split_first" if sequence => Some(format!("({}, {inner})", element(inner)?)),
        "split_last" if sequence => Some(format!("({inner}, {})", element(inner)?)),
        "unsigned_abs" if kind == Receiver::Signed => Some(inner.trim().replacen('i', "u", 1)),
        "saturating_abs" | "saturating_neg" if kind == Receiver::Signed => same(),
        "wrapping_abs" if kind == Receiver::Signed => same(),
        "overflowing_abs" if kind == Receiver::Signed => Some(format!("({inner}, bool)")),
        "wrapping_abs" | "overflowing_abs" => None,
        "transpose" if sequence => transposed(inner),
        "carrying_add" | "borrowing_sub" | "widening_mul" | "carrying_mul"
            if kind == Receiver::Signed =>
        {
            None
        }
        "widening_mul" | "carrying_mul" if !sequence => Some(format!("({inner}, {inner})")),
        "overflowing_add" | "overflowing_sub" | "overflowing_mul" | "overflowing_neg"
        | "carrying_add" | "borrowing_sub" | "overflowing_shl" | "overflowing_shr"
            if !sequence =>
        {
            Some(format!("({inner}, bool)"))
        }
        "chunks" | "windows" if sequence => Some(format!("[[{}; _]; _]", element(inner)?)),
        "flatten" if sequence => element(inner)
            .filter(|item| item.starts_with('['))
            .or(Some("[?; _]"))
            .map(str::to_owned),
        "enumerate" | "zip" if sequence => Some(format!("[{UNKNOWN}; _]")),
        "first" | "last" if sequence => element(inner).map(str::to_owned),
        "min" | "max" if sequence => element(inner).filter(scalar).map(str::to_owned),
        "sum" | "product" if sequence && inner != BYTES => {
            element(inner).filter(scalar).map(str::to_owned)
        }
        "clamp" | "pow" | "abs" | "signum" | "reverse_bits" | "swap_bytes"
        | "next_power_of_two" | "wrapping_add" | "wrapping_sub" | "wrapping_mul"
        | "wrapping_neg" | "saturating_add" | "saturating_sub" | "saturating_mul" | "div_ceil"
        | "next_multiple_of" | "midpoint" | "isqrt" | "div_euclid" | "rem_euclid"
        | "wrapping_shl" | "wrapping_shr" | "unbounded_shl" | "unbounded_shr"
            if !sequence =>
        {
            same()
        }
        _ => None,
    }
}
