#![doc = "Consolidated const-builtin inlay-hint soundness and invalid-receiver coverage across v6-v8, int math, and v14-v19."]

use crate::const_builtin_fixtures::{
    PREDICATES, SOURCE_MATH, SOURCE_V6, SOURCE_V7, SOURCE_V8, TAIL_V7, TAIL_V8, accepted_in,
    probed_in, v8_call,
};
use crate::const_casts_pow_div_lsp::{
    URI as URI_V19, evaluated as evaluated_v19, probed as probed_v19,
};
use crate::const_signed_ascii_lsp::{
    URI as URI_V14, evaluated as evaluated_v14, probed as probed_v14,
};
use crate::const_widening_transpose_lsp::{
    URI as URI_V15, evaluated as evaluated_v15, probed as probed_v15,
};
use crate::json::Json;
use crate::protocol::Client;
use crate::queries::{assert_hinted, started, type_hints};

fn probe_hint_v8(c: &mut Client, uri: &str, statement: &str) -> Option<String> {
    let text = probed_in(SOURCE_V8, TAIL_V8, statement);
    c.open(uri, &text);
    let at = text.find("probe").unwrap() + "probe".len();
    type_hints(c, uri, &text)
        .into_iter()
        .find(|(hint, _)| *hint == at)
        .map(|(_, label)| label)
}

fn check_compiled_hints(c: &mut Client, uri: &str, source: &str, expected: &[(&str, &str)]) {
    assert_hinted(c, uri, source, expected);
    let got = type_hints(c, uri, source);
    let mut annotated = source.to_owned();
    for (at, label) in got.iter().rev() {
        annotated.insert_str(*at, label);
    }
    c.open(uri, &annotated);
    assert!(type_hints(c, uri, &annotated).is_empty(), "{annotated}");
    assert_eq!(c.diagnostics[uri], Json::Array(vec![]), "{annotated}");
}

#[test]
fn const_builtins_v6_to_v8_and_int_math_inlay_hints() {
    let mut c = started();

    let v6_uri = "file:///const-builtins-v6/main.rc";
    c.open(v6_uri, SOURCE_V6);
    let v6_hints: Vec<(&str, String)> = type_hints(&mut c, v6_uri, SOURCE_V6)
        .into_iter()
        .map(|(at, label)| (SOURCE_V6[..at].rsplit(' ').next().unwrap(), label))
        .collect();
    for (name, label) in [
        ("b", ": [u8; 2]"),
        ("r", ": [u8; 6]"),
        ("q", ": [[u8; 2]; 4]"),
    ] {
        assert!(
            v6_hints.iter().any(|(n, l)| *n == name && l == label),
            "{name}: {v6_hints:?}"
        );
    }

    let math_uri = "file:///const-int-math/main.rc";
    c.open(math_uri, SOURCE_MATH);
    let math_hints: Vec<(&str, String)> = type_hints(&mut c, math_uri, SOURCE_MATH)
        .into_iter()
        .map(|(at, label)| (SOURCE_MATH[..at].rsplit(' ').next().unwrap(), label))
        .collect();
    for (name, label) in [("le", ": [u8; 2]"), ("be", ": [u8; 4]")] {
        assert!(
            math_hints.iter().any(|(n, l)| *n == name && l == label),
            "{name}: {math_hints:?}"
        );
    }

    let v7_uri = "file:///const-builtins-v7/main.rc";
    check_compiled_hints(
        &mut c,
        v7_uri,
        SOURCE_V7,
        &[
            ("put", ": [u16; 4]"),
            ("turn", ": [u8; 4]"),
            ("flat", ": [u16; 4]"),
            ("moved", ": [Point; 2]"),
            ("spot", ": [Point; 2]"),
            ("plain", ": bool"),
            ("same", ": bool"),
            ("up", ": u8"),
            ("low", ": [u8; 4]"),
            ("n", ": u32"),
            ("eq", ": bool"),
            ("chain", ": [u8; 4]"),
            ("seed", ": [u32; 2]"),
            ("pair", ": [u32; 2]"),
        ],
    );
    for statement in [
        "u.is_ascii()",
        "x.is_ascii()",
        "s.to_ascii_uppercase()",
        "U16.to_ascii_lowercase()",
        "u.eq_ignore_ascii_case(u)",
        "w.is_ascii()",
        "w.to_ascii_uppercase()",
        "ps.to_ascii_lowercase()",
        "w.eq_ignore_ascii_case(w)",
        "65.is_ascii()",
        "u.set(0, 1)",
        "c.swap(0, 1)",
        "x.fill(1)",
    ] {
        let text = probed_in(SOURCE_V7, TAIL_V7, statement);
        assert!(recant_syntax::parse_checked(&text).is_err(), "{statement}");
        c.open(v7_uri, &text);
        let got = type_hints(&mut c, v7_uri, &text);
        let at = text.find("probe").unwrap() + "probe".len();
        assert!(
            got.iter().all(|(hint, _)| *hint != at),
            "{statement}: {got:?}"
        );
    }

    let v8_uri = "file:///const-builtins-v8/main.rc";
    check_compiled_hints(
        &mut c,
        v8_uri,
        SOURCE_V8,
        &[
            ("bits", ": u32"),
            ("low", ": u32"),
            ("rest", ": [u16; 3]"),
            ("all", ": [u8; 4]"),
            ("tail", ": [Point; 1]"),
            ("halves", ": ([u16; 1], [u16; 3])"),
            ("pair", ": ([Point; 2], [Point; 1])"),
            ("digit", ": bool"),
            ("alpha", ": bool"),
            ("alnum", ": bool"),
            ("hex", ": bool"),
            ("upper", ": bool"),
            ("lower", ": bool"),
            ("space", ": bool"),
            ("parts", ": ([u8; 2], [u8; 3])"),
            ("chain", ": [u8; 3]"),
            ("seed", ": [u32; 2]"),
        ],
    );
    for name in PREDICATES {
        for receiver in ["c", "C", "by", "BY", "b\"hi\"", "by.first()", "(u as u8)"] {
            let statement = v8_call(receiver, name);
            assert!(
                accepted_in(&mut c, v8_uri, SOURCE_V8, TAIL_V8, &statement),
                "{statement}"
            );
            let hint = probe_hint_v8(&mut c, v8_uri, &statement);
            assert_eq!(hint.as_deref(), Some(": bool"), "{statement}");
        }
        for receiver in [
            "u",
            "x",
            "s",
            "U16",
            "65",
            "b\"hi\"[0]",
            "w",
            "ps",
            "u64::BITS",
            "(c as i8)",
        ] {
            let statement = v8_call(receiver, name);
            assert!(
                !accepted_in(&mut c, v8_uri, SOURCE_V8, TAIL_V8, &statement),
                "{statement}"
            );
            assert_eq!(
                probe_hint_v8(&mut c, v8_uri, &statement),
                None,
                "{statement}"
            );
        }
    }
    c.close();
}

#[test]
fn const_builtins_v14_to_v19_inlay_hints() {
    let mut c = started();

    evaluated_v14(
        &mut c,
        &[
            ("let small = (-1 as i8).unsigned_abs()", ": u8"),
            ("let size = s.unsigned_abs()", ": u16"),
            ("let huge = L.unsigned_abs()", ": u64"),
            ("let floor = i32::MIN.unsigned_abs()", ": u32"),
            ("let above = s.is_positive()", ": bool"),
            ("let below = L.is_negative()", ": bool"),
            ("let near = s.saturating_abs()", ": i16"),
            ("let far = L.saturating_neg()", ": i64"),
            ("let quotient = (-7 as i32).div_euclid(4)", ": i32"),
            ("let rest = a.rem_euclid(3)", ": u8"),
            ("let wide = W.div_euclid(W)", ": u64"),
            ("let bits = s.unsigned_abs().count_ones()", ": u32"),
            ("let control = a.is_ascii_control()", ": bool"),
            ("let graphic = bs.is_ascii_graphic()", ": bool"),
            ("let marks = b\"!?\".is_ascii_punctuation()", ": bool"),
            ("let older = TEXT.is_ascii()", ": bool"),
            ("let named = TEXT.is_ascii_punctuation()", ": bool"),
            ("let front = ws.split_first()", ": (u32, [u32; 2])"),
            ("let back = ws.split_last()", ": ([u32; 2], u32)"),
            ("let rows = grid.split_first()", ": ([u8; 2], [[u8; 2]; 2])"),
            ("let cells = grid.split_last()", ": ([[u8; 2]; 2], [u8; 2])"),
            ("let points = ps.split_first()", ""),
            ("let point = ps.split_first().0", ": Point"),
            ("let after = ps.split_first().1", ": [Point; 2]"),
            ("let others = ps.split_last()", ""),
            ("let flats = FS.split_first()", ": (Flat, [Flat; 2])"),
            ("let plain = FS.split_last()", ": ([Flat; 2], Flat)"),
            ("let modes = MS.split_first()", ": (Mode, [Mode; 1])"),
            ("let mode = MS.split_first().0", ": Mode"),
            ("let layers = GS.split_last()", ""),
            ("let layer = GS.split_last().0", ": [[Flat; 1]; 1]"),
            ("let before = ps.split_last().0", ": [Point; 2]"),
            ("let close = ps.split_last().1", ": Point"),
            ("let row = grid.split_first().0", ": [u8; 2]"),
            ("let below2 = grid.split_first().1", ": [[u8; 2]; 2]"),
            ("let head = ws.split_first().0", ": u32"),
            ("let tail = ws.split_first().1", ": [u32; 2]"),
            ("let lead = bs.split_last().0", ": [u8; 2]"),
            ("let last = bs.split_last().1", ": u8"),
            (
                "let short = ws.split_first().1.split_last()",
                ": ([u32; 1], u32)",
            ),
            ("let half = front.1", ": [u32; 2]"),
            ("let item = back.1", ": u32"),
            ("let bytes = TEXT.split_first()", ": (u8, [u8; 2])"),
        ],
    );
    for statement in [
        "let bad = one.split_first()",
        "let bad = one.split_last()",
        "let bad = ws.split_first().1.split_last().0.split_first()",
        "let bad = b\"\".split_first()",
        "let bad = b\"\".split_last()",
        "let bad = a.split_first()",
        "let bad = a.is_positive()",
        "let bad = W.unsigned_abs()",
        "let bad = a.saturating_neg()",
        "let bad = 7.unsigned_abs()",
        "let bad = flag.div_euclid(flag)",
        "let bad = a.rem_euclid(s)",
        "let bad = s.is_ascii_graphic()",
        "let bad = ws.is_ascii_control()",
    ] {
        let text = probed_v14(&format!("  {statement}\n"));
        assert!(recant_syntax::parse_checked(&text).is_err(), "{statement}");
        c.open(URI_V14, &text);
        assert!(type_hints(&mut c, URI_V14, &text).is_empty(), "{statement}");
    }

    evaluated_v15(
        &mut c,
        &[
            ("let wide = a.widening_mul(3)", ": (u8, u8)"),
            ("let word = W.widening_mul(W)", ": (u32, u32)"),
            ("let full = q.carrying_mul(q, q)", ": (u64, u64)"),
            (
                "let top = u64::MAX.carrying_mul(u64::MAX, u64::MAX)",
                ": (u64, u64)",
            ),
            ("let low = H.widening_mul(2).0", ": u16"),
            ("let high = H.carrying_mul(2, 1).1", ": u16"),
            ("let part = wide.1", ": u8"),
            ("let bits = q.widening_mul(q).1.count_ones()", ": u32"),
            ("let plain = 7.widening_mul(3)", ""),
            ("let size = s.wrapping_abs()", ": i16"),
            ("let floor = i64::MIN.wrapping_abs()", ": i64"),
            ("let pair = T.overflowing_abs()", ": (i8, bool)"),
            ("let value = pair.0", ": i8"),
            ("let wrapped = pair.1", ": bool"),
            ("let edge = i32::MIN.overflowing_abs()", ": (i32, bool)"),
            ("let up = a.wrapping_shl(9)", ": u8"),
            ("let down = l.wrapping_shr(W)", ": i64"),
            ("let spill = I.overflowing_shl(40)", ": (i32, bool)"),
            ("let drop = q.overflowing_shr(64)", ": (u64, bool)"),
            ("let lost = spill.1", ": bool"),
            ("let kept = H.overflowing_shr(W).0", ": u16"),
            ("let gone = a.unbounded_shl(8)", ": u8"),
            ("let sign = s.unbounded_shr(u32::MAX)", ": i16"),
            ("let literal = 1.wrapping_shl(4)", ": u32"),
            (
                "let chain = T.wrapping_abs().wrapping_shl(1).unbounded_shr(W)",
                ": i8",
            ),
            ("let turned = grid.transpose()", ": [[u8; 3]; 2]"),
            ("let again = grid.transpose().transpose()", ": [[u8; 2]; 3]"),
            ("let column = grid.transpose().first()", ": [u8; 3]"),
            ("let byte = grid.transpose()[1][2]", ": u8"),
            ("let points = pg.transpose()", ": [[Point; 3]; 2]"),
            ("let point = pg.transpose().first().first()", ": Point"),
            ("let cubes = cube.transpose()", ": [[[u16; 2]; 4]; 3]"),
            ("let modes = MS.transpose()", ": [[Mode; 2]; 2]"),
            ("let pairs = PAIRS.transpose()", ": [[(u8, bool); 1]; 2]"),
            ("let longs = WIDE.transpose()", ": [[u64; 3]; 1]"),
            ("let thin = [[1, 2, 3]].transpose()", ": [[u32; 1]; 3]"),
            ("let moved = turned.transpose()", ": [[u8; 2]; 3]"),
        ],
    );
    for statement in [
        "let bad = WS.transpose()",
        "let bad = grid[0].transpose()",
        "let bad = b\"ab\".transpose()",
        "let bad = TEXT.transpose()",
        "let bad = a.transpose()",
        "let bad = grid.transpose(1)",
        "let bad = s.widening_mul(s)",
        "let bad = a.widening_mul(H)",
        "let bad = a.carrying_mul(a, flag)",
        "let bad = a.carrying_mul(a)",
        "let bad = a.widening_mul(a, a)",
        "let bad = flag.widening_mul(flag)",
        "let bad = a.wrapping_abs()",
        "let bad = 7.overflowing_abs()",
        "let bad = s.wrapping_abs(1)",
        "let bad = flag.wrapping_shl(1)",
        "let bad = a.wrapping_shl(s)",
        "let bad = a.overflowing_shr(a)",
        "let bad = a.unbounded_shl(flag)",
        "let bad = WS.wrapping_shr(1)",
    ] {
        let text = probed_v15(&format!("  {statement}\n"));
        assert!(recant_syntax::parse_checked(&text).is_err(), "{statement}");
        c.open(URI_V15, &text);
        assert!(type_hints(&mut c, URI_V15, &text).is_empty(), "{statement}");
    }

    evaluated_v19(
        &mut c,
        &[
            ("let low = a.cast_signed()", ": i8"),
            ("let mid = H.cast_signed()", ": i16"),
            ("let word = W.cast_signed()", ": i32"),
            ("let wide = q.cast_signed()", ": i64"),
            ("let top = u64::MAX.cast_signed()", ": i64"),
            ("let byte = T.cast_unsigned()", ": u8"),
            ("let short = s.cast_unsigned()", ": u16"),
            ("let full = I.cast_unsigned()", ": u32"),
            ("let long = l.cast_unsigned()", ": u64"),
            ("let floor = i8::MIN.cast_unsigned()", ": u8"),
            ("let back = a.cast_signed().cast_unsigned()", ": u8"),
            ("let size = a.cast_signed().unsigned_abs()", ": u8"),
            ("let sign = q.cast_signed().is_negative()", ": bool"),
            ("let cell = grid[0][1].cast_signed()", ": i8"),
            ("let half = pair.1.cast_unsigned()", ": u8"),
            ("let cube = a.wrapping_pow(3)", ": u8"),
            ("let cap = l.saturating_pow(W)", ": i64"),
            ("let both = H.overflowing_pow(40)", ": (u16, bool)"),
            ("let kept = both.0", ": u16"),
            ("let lost = both.1", ": bool"),
            ("let raised = I.overflowing_pow(2).0", ": i32"),
            ("let flagged = q.overflowing_pow(64).1", ": bool"),
            ("let quotient = s.wrapping_div(-1)", ": i16"),
            ("let rest = q.wrapping_rem(q)", ": u64"),
            ("let floored = T.wrapping_div_euclid(4)", ": i8"),
            ("let modulo = I.wrapping_rem_euclid(I)", ": i32"),
            ("let limit = i8::MIN.wrapping_div(-1)", ": i8"),
            ("let field = pair.0.wrapping_pow(3)", ": u16"),
            (
                "let chain = u8::MAX.cast_signed().wrapping_div(-1).cast_unsigned()",
                ": u8",
            ),
            (
                "let turned = s.overflowing_pow(8).0.cast_unsigned()",
                ": u16",
            ),
            (
                "let whole = i8::MIN.wrapping_div(-1).unsigned_abs()",
                ": u8",
            ),
            (
                "let bits = a.wrapping_pow(2).cast_signed().count_ones()",
                ": u32",
            ),
        ],
    );
    for statement in [
        "let bad = s.cast_signed()",
        "let bad = a.cast_unsigned()",
        "let bad = 7.cast_signed()",
        "let bad = 7.cast_unsigned()",
        "let bad = flag.cast_signed()",
        "let bad = WS.cast_signed()",
        "let bad = a.cast_signed(1)",
        "let bad = 7.wrapping_pow(2)",
        "let bad = 7.wrapping_div(2)",
        "let bad = flag.wrapping_pow(1)",
        "let bad = a.wrapping_pow(a)",
        "let bad = a.saturating_pow(flag)",
        "let bad = a.overflowing_pow()",
        "let bad = a.wrapping_div(H)",
        "let bad = s.wrapping_rem(a)",
        "let bad = a.wrapping_div_euclid(flag)",
        "let bad = a.wrapping_rem_euclid(a, a)",
        "let bad = WS.wrapping_div(1)",
        "let bad = P.0.wrapping_pow(1)",
    ] {
        let text = probed_v19(&format!("  {statement}\n"));
        assert!(recant_syntax::parse_checked(&text).is_err(), "{statement}");
        c.open(URI_V19, &text);
        assert!(type_hints(&mut c, URI_V19, &text).is_empty(), "{statement}");
    }
    c.close();
}
