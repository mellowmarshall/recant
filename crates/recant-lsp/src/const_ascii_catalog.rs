use crate::const_builtins_catalog::{Kind, Method};

pub(crate) const ASCII: [Method; 14] = [
    (
        "is_ascii",
        "fn is_ascii(self) -> bool",
        "True when a `u8`, or every byte of a `[u8; N]` or byte string, is at most `0x7f`.",
        Kind::Ascii,
    ),
    (
        "to_ascii_uppercase",
        "fn to_ascii_uppercase(self) -> Self",
        "ASCII letters `a..=z` mapped to `A..=Z` in a `u8`, `[u8; N]` or byte string; other bytes are unchanged.",
        Kind::Ascii,
    ),
    (
        "to_ascii_lowercase",
        "fn to_ascii_lowercase(self) -> Self",
        "ASCII letters `A..=Z` mapped to `a..=z` in a `u8`, `[u8; N]` or byte string; other bytes are unchanged.",
        Kind::Ascii,
    ),
    (
        "eq_ignore_ascii_case",
        "fn eq_ignore_ascii_case(self, other: Self) -> bool",
        "Equality of two `u8` values or two byte sequences that ignores ASCII letter case; different lengths give `false`.",
        Kind::Ascii,
    ),
    (
        "is_ascii_digit",
        "fn is_ascii_digit(self) -> bool",
        "True when a `u8`, or every byte of a `[u8; N]` or byte string, is a decimal digit `0..=9`.",
        Kind::Ascii,
    ),
    (
        "is_ascii_alphabetic",
        "fn is_ascii_alphabetic(self) -> bool",
        "True when a `u8`, or every byte of a `[u8; N]` or byte string, is a letter `A..=Z` or `a..=z`.",
        Kind::Ascii,
    ),
    (
        "is_ascii_alphanumeric",
        "fn is_ascii_alphanumeric(self) -> bool",
        "True when a `u8`, or every byte of a `[u8; N]` or byte string, is a letter or a decimal digit.",
        Kind::Ascii,
    ),
    (
        "is_ascii_hexdigit",
        "fn is_ascii_hexdigit(self) -> bool",
        "True when a `u8`, or every byte of a `[u8; N]` or byte string, is a hexadecimal digit `0..=9`, `A..=F` or `a..=f`.",
        Kind::Ascii,
    ),
    (
        "is_ascii_uppercase",
        "fn is_ascii_uppercase(self) -> bool",
        "True when a `u8`, or every byte of a `[u8; N]` or byte string, is an uppercase letter `A..=Z`.",
        Kind::Ascii,
    ),
    (
        "is_ascii_lowercase",
        "fn is_ascii_lowercase(self) -> bool",
        "True when a `u8`, or every byte of a `[u8; N]` or byte string, is a lowercase letter `a..=z`.",
        Kind::Ascii,
    ),
    (
        "is_ascii_whitespace",
        "fn is_ascii_whitespace(self) -> bool",
        "True when a `u8`, or every byte of a `[u8; N]` or byte string, is a space, tab, line feed, form feed or carriage return; the vertical tab `0x0B` is not whitespace.",
        Kind::Ascii,
    ),
    (
        "is_ascii_control",
        "fn is_ascii_control(self) -> bool",
        "True when a `u8`, or every byte of a `[u8; N]` or byte string, is a control character `0x00..=0x1F` or `0x7F`.",
        Kind::Ascii,
    ),
    (
        "is_ascii_graphic",
        "fn is_ascii_graphic(self) -> bool",
        "True when a `u8`, or every byte of a `[u8; N]` or byte string, is a visible character `0x21..=0x7E`; the space is not graphic.",
        Kind::Ascii,
    ),
    (
        "is_ascii_punctuation",
        "fn is_ascii_punctuation(self) -> bool",
        "True when a `u8`, or every byte of a `[u8; N]` or byte string, is a graphic character that is not a letter or a digit.",
        Kind::Ascii,
    ),
];
