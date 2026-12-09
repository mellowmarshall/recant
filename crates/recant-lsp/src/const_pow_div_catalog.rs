use crate::const_builtins_catalog::{Kind, Method};
use crate::const_let_methods::{UNTYPED, merge, signed, typed};

pub(crate) const POW_DIV: [Method; 9] = [
    (
        "cast_signed",
        "fn cast_signed(self) -> Signed",
        "The same bits as the signed type of the same width (`u8` gives `i8`); `255` becomes `-1`.",
        Kind::Unsigned,
    ),
    (
        "cast_unsigned",
        "fn cast_unsigned(self) -> Unsigned",
        "The same bits as the unsigned type of the same width (`i8` gives `u8`); `-1` becomes `MAX`.",
        Kind::Signed,
    ),
    (
        "wrapping_pow",
        "fn wrapping_pow(self, exp: u32) -> Self",
        "`self` raised to `exp`, wrapped at the receiver width; `0.wrapping_pow(0)` is `1`.",
        Kind::Int,
    ),
    (
        "saturating_pow",
        "fn saturating_pow(self, exp: u32) -> Self",
        "`self` raised to `exp`, clamped to `MIN..=MAX`; a negative base clamps to `MAX` for an even `exp` and to `MIN` for an odd `exp`.",
        Kind::Int,
    ),
    (
        "overflowing_pow",
        "fn overflowing_pow(self, exp: u32) -> (Self, bool)",
        "The tuple of `wrapping_pow(exp)` and a flag that is `true` when the exact power does not fit.",
        Kind::Int,
    ),
    (
        "wrapping_div",
        "fn wrapping_div(self, rhs: Self) -> Self",
        "Quotient rounded toward zero; `MIN.wrapping_div(-1)` wraps to `MIN`, and a zero divisor is an error.",
        Kind::Int,
    ),
    (
        "wrapping_rem",
        "fn wrapping_rem(self, rhs: Self) -> Self",
        "Remainder with the sign of `self`; `MIN.wrapping_rem(-1)` is `0`, and a zero divisor is an error.",
        Kind::Int,
    ),
    (
        "wrapping_div_euclid",
        "fn wrapping_div_euclid(self, rhs: Self) -> Self",
        "Euclidean quotient; `MIN.wrapping_div_euclid(-1)` wraps to `MIN`, and a zero divisor is an error.",
        Kind::Int,
    ),
    (
        "wrapping_rem_euclid",
        "fn wrapping_rem_euclid(self, rhs: Self) -> Self",
        "Euclidean remainder in `0..rhs.abs()`; `MIN.wrapping_rem_euclid(-1)` is `0`, and a zero divisor is an error.",
        Kind::Int,
    ),
];

pub(crate) fn listed(method: &str) -> bool {
    POW_DIV.iter().any(|(name, ..)| *name == method)
}

pub(crate) fn returns(method: &str, receiver: &str) -> Option<String> {
    let receiver = receiver.trim();
    if !typed(receiver) {
        return None;
    }
    match method {
        "cast_signed" => (!signed(receiver)).then(|| receiver.replacen('u', "i", 1)),
        "cast_unsigned" => signed(receiver).then(|| receiver.replacen('i', "u", 1)),
        "overflowing_pow" => Some(format!("({receiver}, bool)")),
        _ => listed(method).then(|| receiver.to_owned()),
    }
}

pub(crate) fn called(method: &str, receiver: &str, args: &[Option<String>]) -> Option<String> {
    let fits = match (method, args) {
        ("cast_signed" | "cast_unsigned", _) => args.is_empty(),
        (_, [Some(exp)]) if method.ends_with("pow") => exp == "u32" || exp == UNTYPED,
        (_, [Some(rhs)]) => merge([Some(receiver.to_owned()), Some(rhs.clone())]).is_some(),
        _ => false,
    };
    returns(method, receiver).filter(|_| fits)
}
