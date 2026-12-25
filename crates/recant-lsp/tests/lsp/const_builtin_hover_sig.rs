#![doc = "Consolidated const-builtin hover and signature-help coverage across v6-v8, int math, and v14-v19."]

use crate::const_builtin_fixtures::{SOURCE_MATH, SOURCE_V6, SOURCE_V7, SOURCE_V8};
use crate::const_casts_pow_div_lsp::{URI as URI_V19, probed as probed_v19};
use crate::const_signed_ascii_lsp::{URI as URI_V14, probed as probed_v14};
use crate::const_widening_transpose_lsp::{URI as URI_V15, probed as probed_v15};
use crate::json::Json;
use crate::protocol::{Client, at, field};
use crate::queries::{hover_markdown, signature_help, started};

fn check_hover_table(c: &mut Client, uri: &str, source: &str, cases: &[(&str, &str, &str)]) {
    c.open(uri, source);
    for &(marker, label, text) in cases {
        let offset = source.find(marker).unwrap() + marker.len() - 1;
        let hover = c
            .result("textDocument/hover", at(uri, source, offset))
            .encode();
        assert!(hover.contains("built-in const method"), "{marker}: {hover}");
        assert!(hover.contains(label), "{marker}: {hover}");
        assert!(hover.contains(text), "{marker}: {hover}");
    }
}

fn check_sig_table(c: &mut Client, uri: &str, source: &str, cases: &[(&str, &str, usize, usize)]) {
    for &(marker, label, params, active) in cases {
        let offset = source.find(marker).unwrap() + marker.len();
        let help = c.result("textDocument/signatureHelp", at(uri, source, offset));
        let signature = &field(&help, "signatures").array().unwrap()[0];
        assert_eq!(field(signature, "label").str(), Some(label), "{marker}");
        assert_eq!(
            field(signature, "parameters").array().unwrap().len(),
            params,
            "{marker}"
        );
        assert_eq!(
            field(&help, "activeParameter").integer::<usize>(),
            Some(active),
            "{marker}"
        );
    }
}

fn check_probe_hover_sig(
    c: &mut Client,
    uri: &str,
    probed: fn(&str) -> String,
    cases: &[(&str, &str, &str, &str)],
) {
    for &(receiver, name, label, args) in cases {
        let call = format!("{receiver}.{name}({args})");
        let text = probed(&format!("  let probe = {call}\n"));
        recant_syntax::parse_checked(&text).unwrap_or_else(|e| panic!("{call}: {e:?}"));
        c.open(uri, &text);
        let method = text.find(&call).unwrap() + receiver.len() + 1;
        let note = hover_markdown(c, uri, &text, method).unwrap();
        assert!(note.contains("built-in const method"), "{note}");
        assert!(note.contains(&format!("fn {name}(self")), "{note}");
        assert!(note.contains(label.split_once("-> ").unwrap().1), "{note}");
        let (shown, active) = signature_help(c, uri, &text, method + name.len() + 1).unwrap();
        assert_eq!(shown, format!("fn {name}{label}"));
        assert_eq!(active, 0);
    }
}

#[test]
fn const_builtins_v6_to_v8_and_int_math_hover_and_signature_help() {
    let mut c = started();

    let v6_uri = "file:///const-builtins-v6/main.rc";
    check_hover_table(
        &mut c,
        v6_uri,
        SOURCE_V6,
        &[
            (
                "(x as u16).midpoint",
                "fn midpoint(self, rhs: Self) -> Self",
                "toward zero",
            ),
            (
                "is_multiple_of",
                "fn is_multiple_of(self, rhs: Self) -> bool",
                "multiple of 0",
            ),
            ("U.isqrt", "fn isqrt(self) -> Self", "square root"),
            (
                "U.isqrt().ilog",
                "fn ilog(self, base: Self) -> u32",
                "base below 2",
            ),
            ("U.ilog10", "fn ilog10(self) -> u32", "base-10"),
            (
                "x.leading_ones",
                "fn leading_ones(self) -> u32",
                "One bits above",
            ),
            (
                "y.trailing_ones",
                "fn trailing_ones(self) -> u32",
                "One bits below",
            ),
            (
                "A.repeat",
                "fn repeat::<K>(self) -> [T; N * K]",
                "outer axis",
            ),
            (
                "\"ab\".repeat",
                "fn repeat::<K>(self) -> [T; N * K]",
                "byte string",
            ),
        ],
    );
    for (marker, label) in [
        ("midpoint(", "fn midpoint(rhs: Self) -> Self"),
        ("is_multiple_of(", "fn is_multiple_of(rhs: Self) -> bool"),
        ("ilog(", "fn ilog(base: Self) -> u32"),
        ("A.repeat::<3>(", "fn repeat::<K>() -> [T; N * K]"),
    ] {
        let offset = SOURCE_V6.find(marker).unwrap() + marker.len();
        let help = c
            .result("textDocument/signatureHelp", at(v6_uri, SOURCE_V6, offset))
            .encode();
        assert!(help.contains(label), "{marker}: {help}");
    }
    assert_eq!(c.diagnostics[v6_uri], Json::Array(vec![]));

    let math_uri = "file:///const-int-math/main.rc";
    check_hover_table(
        &mut c,
        math_uri,
        SOURCE_MATH,
        &[
            (
                "x.wrapping_add",
                "fn wrapping_add(self, rhs: Self) -> Self",
                "Sum wrapped",
            ),
            (
                "y.saturating_mul",
                "fn saturating_mul(self, rhs: Self) -> Self",
                "clamped",
            ),
            (
                "div_ceil",
                "fn div_ceil(self, rhs: Self) -> Self",
                "rounded up",
            ),
            (
                "next_multiple_of",
                "fn next_multiple_of(self, rhs: Self) -> Self",
                "multiple",
            ),
            ("U.wrapping_neg", "fn wrapping_neg(self) -> Self", "MIN"),
            (
                "S.wrapping_sub",
                "fn wrapping_sub(self, rhs: Self) -> Self",
                "Difference",
            ),
        ],
    );
    for (marker, label) in [
        ("x.wrapping_add(", "fn wrapping_add(rhs: Self) -> Self"),
        ("y.saturating_mul(", "fn saturating_mul(rhs: Self) -> Self"),
        ("div_ceil(", "fn div_ceil(rhs: Self) -> Self"),
        (
            "next_multiple_of(",
            "fn next_multiple_of(rhs: Self) -> Self",
        ),
    ] {
        let offset = SOURCE_MATH.find(marker).unwrap() + marker.len();
        let help = c
            .result(
                "textDocument/signatureHelp",
                at(math_uri, SOURCE_MATH, offset),
            )
            .encode();
        assert!(help.contains(label), "{marker}: {help}");
    }
    assert_eq!(c.diagnostics[math_uri], Json::Array(vec![]));

    let v7_uri = "file:///const-builtins-v7/main.rc";
    check_hover_table(
        &mut c,
        v7_uri,
        SOURCE_V7,
        &[
            (
                "w.set",
                "fn set(self, index: u32, value: T) -> Self",
                "replaced by `value`",
            ),
            (
                "by.swap",
                "fn swap(self, i: u32, j: u32) -> Self",
                "exchanged",
            ),
            (
                "w.fill",
                "fn fill(self, value: T) -> Self",
                "every element set to `value`",
            ),
            ("by.is_ascii", "fn is_ascii(self) -> bool", "at most `0x7f`"),
            (
                "c.to_ascii_uppercase",
                "fn to_ascii_uppercase(self) -> Self",
                "mapped to `A..=Z`",
            ),
            (
                "by.to_ascii_lowercase",
                "fn to_ascii_lowercase(self) -> Self",
                "mapped to `a..=z`",
            ),
            (
                "c.eq_ignore_ascii_case",
                "fn eq_ignore_ascii_case(self, other: Self) -> bool",
                "different lengths give `false`",
            ),
            (
                "b\"hi\".set",
                "fn set(self, index: u32, value: T) -> Self",
                "byte string",
            ),
        ],
    );
    check_sig_table(
        &mut c,
        v7_uri,
        SOURCE_V7,
        &[
            ("w.set(", "fn set(index: u32, value: T) -> Self", 2, 0),
            ("w.set(0, ", "fn set(index: u32, value: T) -> Self", 2, 1),
            ("by.swap(", "fn swap(i: u32, j: u32) -> Self", 2, 0),
            ("by.swap(0, ", "fn swap(i: u32, j: u32) -> Self", 2, 1),
            ("w.fill(", "fn fill(value: T) -> Self", 1, 0),
            ("by.is_ascii(", "fn is_ascii() -> bool", 0, 0),
            (
                "c.to_ascii_uppercase(",
                "fn to_ascii_uppercase() -> Self",
                0,
                0,
            ),
            (
                "by.to_ascii_lowercase(",
                "fn to_ascii_lowercase() -> Self",
                0,
                0,
            ),
            (
                "c.eq_ignore_ascii_case(",
                "fn eq_ignore_ascii_case(other: Self) -> bool",
                1,
                0,
            ),
        ],
    );
    assert_eq!(c.diagnostics[v7_uri], Json::Array(vec![]));

    let v8_uri = "file:///const-builtins-v8/main.rc";
    check_hover_table(
        &mut c,
        v8_uri,
        SOURCE_V8,
        &[
            (
                "w.skip",
                "fn skip::<K>(self) -> [T; N - K]",
                "an array needs `K < N`",
            ),
            (
                "b\"hello\".skip",
                "fn skip::<K>(self) -> [T; N - K]",
                "a byte string needs `K <= N`",
            ),
            (
                "ps.split_at",
                "fn split_at::<K>(self) -> ([T; K], [T; N - K])",
                "an array needs `1 <= K < N`",
            ),
            (
                "c.is_ascii_digit",
                "fn is_ascii_digit(self) -> bool",
                "decimal digit `0..=9`",
            ),
            (
                "by.is_ascii_alphabetic",
                "fn is_ascii_alphabetic(self) -> bool",
                "a letter `A..=Z` or `a..=z`",
            ),
            (
                "b\"a1\".is_ascii_alphanumeric",
                "fn is_ascii_alphanumeric(self) -> bool",
                "a letter or a decimal digit",
            ),
            (
                "c.is_ascii_hexdigit",
                "fn is_ascii_hexdigit(self) -> bool",
                "`0..=9`, `A..=F` or `a..=f`",
            ),
            (
                "by.is_ascii_uppercase",
                "fn is_ascii_uppercase(self) -> bool",
                "an uppercase letter `A..=Z`",
            ),
            (
                "b\"hi\".is_ascii_lowercase",
                "fn is_ascii_lowercase(self) -> bool",
                "a lowercase letter `a..=z`",
            ),
            (
                "c.is_ascii_whitespace",
                "fn is_ascii_whitespace(self) -> bool",
                "the vertical tab `0x0B` is not whitespace",
            ),
        ],
    );
    check_sig_table(
        &mut c,
        v8_uri,
        SOURCE_V8,
        &[
            ("w.skip::<", "fn skip::<K: u32>(self) -> [T; N - K]", 1, 0),
            ("by.skip::<", "fn skip::<K: u32>(self) -> [T; N - K]", 1, 0),
            (
                "ps.split_at::<",
                "fn split_at::<K: u32>(self) -> ([T; K], [T; N - K])",
                1,
                0,
            ),
            (
                "b\"hello\".split_at::<",
                "fn split_at::<K: u32>(self) -> ([T; K], [T; N - K])",
                1,
                0,
            ),
            ("w.skip::<1>(", "fn skip::<K>() -> [T; N - K]", 0, 0),
            (
                "ps.split_at::<2>(",
                "fn split_at::<K>() -> ([T; K], [T; N - K])",
                0,
                0,
            ),
            ("c.is_ascii_digit(", "fn is_ascii_digit() -> bool", 0, 0),
            (
                "by.is_ascii_alphabetic(",
                "fn is_ascii_alphabetic() -> bool",
                0,
                0,
            ),
            (
                "b\"a1\".is_ascii_alphanumeric(",
                "fn is_ascii_alphanumeric() -> bool",
                0,
                0,
            ),
            (
                "c.is_ascii_hexdigit(",
                "fn is_ascii_hexdigit() -> bool",
                0,
                0,
            ),
            (
                "by.is_ascii_uppercase(",
                "fn is_ascii_uppercase() -> bool",
                0,
                0,
            ),
            (
                "b\"hi\".is_ascii_lowercase(",
                "fn is_ascii_lowercase() -> bool",
                0,
                0,
            ),
            (
                "c.is_ascii_whitespace(",
                "fn is_ascii_whitespace() -> bool",
                0,
                0,
            ),
        ],
    );
    assert_eq!(c.diagnostics[v8_uri], Json::Array(vec![]));
    c.close();
}

#[test]
fn const_builtins_v14_to_v19_hover_and_signature_help() {
    let mut c = started();
    check_probe_hover_sig(
        &mut c,
        URI_V14,
        probed_v14,
        &[
            ("a", "is_ascii_control", "() -> bool", ""),
            ("bs", "is_ascii_graphic", "() -> bool", ""),
            ("TEXT", "is_ascii_punctuation", "() -> bool", ""),
            ("s", "is_positive", "() -> bool", ""),
            ("L", "is_negative", "() -> bool", ""),
            ("s", "saturating_abs", "() -> Self", ""),
            ("L", "saturating_neg", "() -> Self", ""),
            ("s", "unsigned_abs", "() -> Unsigned", ""),
            ("s", "div_euclid", "(rhs: Self) -> Self", "s"),
            ("W", "rem_euclid", "(rhs: Self) -> Self", "W"),
            ("ws", "split_first", "() -> (T, [T; N - 1])", ""),
            ("ps", "split_last", "() -> ([T; N - 1], T)", ""),
        ],
    );
    check_probe_hover_sig(
        &mut c,
        URI_V15,
        probed_v15,
        &[
            ("a", "widening_mul", "(rhs: Self) -> (Self, Self)", "a"),
            (
                "q",
                "carrying_mul",
                "(rhs: Self, carry: Self) -> (Self, Self)",
                "q, q",
            ),
            ("s", "wrapping_abs", "() -> Self", ""),
            ("l", "overflowing_abs", "() -> (Self, bool)", ""),
            ("a", "wrapping_shl", "(n: u32) -> Self", "W"),
            ("T", "wrapping_shr", "(n: u32) -> Self", "W"),
            ("H", "overflowing_shl", "(n: u32) -> (Self, bool)", "W"),
            ("I", "overflowing_shr", "(n: u32) -> (Self, bool)", "W"),
            ("q", "unbounded_shl", "(n: u32) -> Self", "W"),
            ("l", "unbounded_shr", "(n: u32) -> Self", "W"),
            ("grid", "transpose", "() -> [[T; R]; C]", ""),
            ("pg", "transpose", "() -> [[T; R]; C]", ""),
        ],
    );
    let call = "q.carrying_mul(q, q)";
    let text = probed_v15(&format!("  let probe = {call}\n"));
    c.open(URI_V15, &text);
    let carry = text.find(call).unwrap() + call.len() - 1;
    let (shown, active) = signature_help(&mut c, URI_V15, &text, carry).unwrap();
    assert!(shown.contains("carry: Self"), "{shown}");
    assert_eq!(active, 1);

    check_probe_hover_sig(
        &mut c,
        URI_V19,
        probed_v19,
        &[
            ("a", "cast_signed", "() -> Signed", ""),
            ("q", "cast_signed", "() -> Signed", ""),
            ("s", "cast_unsigned", "() -> Unsigned", ""),
            ("T", "cast_unsigned", "() -> Unsigned", ""),
            ("a", "wrapping_pow", "(exp: u32) -> Self", "W"),
            ("l", "saturating_pow", "(exp: u32) -> Self", "W"),
            ("H", "overflowing_pow", "(exp: u32) -> (Self, bool)", "W"),
            ("I", "wrapping_div", "(rhs: Self) -> Self", "I"),
            ("q", "wrapping_rem", "(rhs: Self) -> Self", "q"),
            ("s", "wrapping_div_euclid", "(rhs: Self) -> Self", "s"),
            ("a", "wrapping_rem_euclid", "(rhs: Self) -> Self", "a"),
        ],
    );
    for call in [
        "s.cast_signed()",
        "T.cast_signed()",
        "a.cast_unsigned()",
        "W.cast_unsigned()",
        "WS.wrapping_div(1)",
        "P.0.saturating_pow(1)",
    ] {
        let text = probed_v19(&format!("  let probe = {call}\n"));
        assert!(recant_syntax::parse_checked(&text).is_err(), "{call}");
        c.open(URI_V19, &text);
        let method = text.find(call).unwrap() + call.find('.').unwrap() + 1;
        let method = method
            + call[call.find('.').unwrap() + 1..]
                .rfind('.')
                .map_or(0, |at| at + 1);
        assert_eq!(
            hover_markdown(&mut c, URI_V19, &text, method),
            None,
            "{call}"
        );
        let open = text.find(call).unwrap() + call.rfind('(').unwrap() + 1;
        assert_eq!(signature_help(&mut c, URI_V19, &text, open), None, "{call}");
    }
    c.close();
}
