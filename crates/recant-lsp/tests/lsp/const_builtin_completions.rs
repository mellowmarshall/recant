#![doc = "Consolidated const-builtin receiver-completion coverage (int math, v6, v7, v8) over LSP stdio."]

use crate::const_builtin_fixtures::{
    DIVIDERS, PREDICATES, SOURCE_MATH, SOURCE_V6, SOURCE_V7, SOURCE_V8, TAIL_MATH, TAIL_V6,
    TAIL_V7, TAIL_V8, accepted_in, items_in, labels_in, v8_call,
};
use crate::protocol::Client;
use crate::queries::{has_all, lacks_all, started};

const INT_V6: [&str; 6] = [
    "leading_ones",
    "trailing_ones",
    "midpoint",
    "isqrt",
    "ilog10",
    "ilog",
];

const MATH_METHODS: [&str; 9] = [
    "wrapping_add",
    "wrapping_sub",
    "wrapping_mul",
    "wrapping_neg",
    "saturating_add",
    "saturating_sub",
    "saturating_mul",
    "div_ceil",
    "next_multiple_of",
];

const ASCII_V7: [&str; 4] = [
    "is_ascii",
    "to_ascii_uppercase",
    "to_ascii_lowercase",
    "eq_ignore_ascii_case",
];

const UPDATES_V7: [&str; 3] = ["set", "swap", "fill"];

fn v7_call(expr: &str, name: &str) -> String {
    match name {
        "set" => format!("{expr}.set(0, {expr}.first())"),
        "swap" => format!("{expr}.swap(0, 1)"),
        "fill" => format!("{expr}.fill({expr}.first())"),
        "eq_ignore_ascii_case" => format!("{expr}.eq_ignore_ascii_case({expr})"),
        _ => format!("{expr}.{name}()"),
    }
}

fn check_v6_and_math(c: &mut Client) {
    let uri = "file:///const-builtins-v6/main.rc";
    recant_syntax::parse_checked(SOURCE_V6).unwrap();
    for expr in [
        "x",
        "U",
        "x.midpoint(y)",
        "U.isqrt()",
        "x.leading_ones()",
        "U.ilog10()",
        "U.ilog(3)",
        "(x as u64).midpoint(1).isqrt()",
    ] {
        let got = labels_in(c, uri, SOURCE_V6, TAIL_V6, expr);
        assert!(has_all(&got, &INT_V6), "{expr}: {got:?}");
        assert!(has_all(&got, &["is_multiple_of"]), "{expr}: {got:?}");
        assert!(lacks_all(&got, &["repeat", "len"]), "{expr}: {got:?}");
    }
    for expr in ["S", "S.midpoint(2)", "S.isqrt()"] {
        let got = labels_in(c, uri, SOURCE_V6, TAIL_V6, expr);
        assert!(has_all(&got, &INT_V6), "{expr}: {got:?}");
        assert!(
            lacks_all(&got, &["is_multiple_of", "repeat"]),
            "{expr}: {got:?}"
        );
    }
    for expr in [
        "a",
        "A.repeat::<2>()",
        "b\"ab\"",
        "b\"ab\".repeat::<2>()",
        "G.repeat::<2>()",
    ] {
        let got = labels_in(c, uri, SOURCE_V6, TAIL_V6, expr);
        assert!(has_all(&got, &["repeat", "len", "take"]), "{expr}: {got:?}");
        assert!(lacks_all(&got, &INT_V6), "{expr}: {got:?}");
    }
    let got = labels_in(c, uri, SOURCE_V6, TAIL_V6, "(x as u32).is_multiple_of(4)");
    assert!(lacks_all(&got, &INT_V6), "{got:?}");

    let math_uri = "file:///const-int-math/main.rc";
    recant_syntax::parse_checked(SOURCE_MATH).unwrap();
    for expr in [
        "x",
        "U",
        "x.wrapping_add(1)",
        "(x as u32).div_ceil(4)",
        "x.div_ceil(4).next_multiple_of(8)",
        "U.wrapping_neg()",
        "x.saturating_sub(1).wrapping_mul(3)",
    ] {
        let got = labels_in(c, math_uri, SOURCE_MATH, TAIL_MATH, expr);
        assert!(has_all(&got, &MATH_METHODS), "{expr}: {got:?}");
        assert!(
            has_all(&got, &["to_le_bytes", "count_ones"]),
            "{expr}: {got:?}"
        );
        assert!(
            lacks_all(&got, &["len", "sort", "first"]),
            "{expr}: {got:?}"
        );
    }
    for expr in ["y", "S", "y.wrapping_add(1)", "S.saturating_mul(2)"] {
        let got = labels_in(c, math_uri, SOURCE_MATH, TAIL_MATH, expr);
        assert!(has_all(&got, &MATH_METHODS[..7]), "{expr}: {got:?}");
        assert!(has_all(&got, &["abs", "to_le_bytes"]), "{expr}: {got:?}");
        assert!(
            lacks_all(&got, &["div_ceil", "next_multiple_of", "len"]),
            "{expr}: {got:?}"
        );
    }
    for expr in ["a", "x.wrapping_add(1).to_le_bytes()"] {
        let got = labels_in(c, math_uri, SOURCE_MATH, TAIL_MATH, expr);
        assert!(has_all(&got, &["len", "sort"]), "{expr}: {got:?}");
        assert!(lacks_all(&got, &MATH_METHODS), "{expr}: {got:?}");
    }
    let partial: Vec<String> = items_in(c, math_uri, SOURCE_MATH, TAIL_MATH, "x.wrapping_n", "")
        .into_iter()
        .map(|(label, _)| label)
        .collect();
    assert_eq!(partial, vec!["wrapping_neg"]);
}

fn check_v7(c: &mut Client) {
    let uri = "file:///const-builtins-v7/main.rc";
    recant_syntax::parse_checked(SOURCE_V7).unwrap();
    for expr in [
        "c",
        "C",
        "(u as u8)",
        "by.first()",
        "BY.max()",
        "b\"hi\".last()",
        "c.to_ascii_uppercase()",
        "c.rotate_left(1)",
    ] {
        let got = labels_in(c, uri, SOURCE_V7, TAIL_V7, expr);
        assert!(has_all(&got, &ASCII_V7), "{expr}: {got:?}");
        assert!(has_all(&got, &["count_ones", "ilog2"]), "{expr}: {got:?}");
        assert!(lacks_all(&got, &UPDATES_V7), "{expr}: {got:?}");
        assert!(lacks_all(&got, &["len"]), "{expr}: {got:?}");
        for name in ASCII_V7 {
            assert!(
                accepted_in(c, uri, SOURCE_V7, TAIL_V7, &v7_call(expr, name)),
                "{expr}.{name}"
            );
        }
        for name in UPDATES_V7 {
            let bad = format!("{expr}.{name}(0, 0)");
            assert!(!accepted_in(c, uri, SOURCE_V7, TAIL_V7, &bad));
        }
    }
    for expr in [
        "u",
        "x",
        "s",
        "65",
        "U16",
        "(c as u32)",
        "(c as i8)",
        "(u as u16)",
        "c.is_ascii()",
        "c.count_ones()",
        "w.first()",
    ] {
        let got = labels_in(c, uri, SOURCE_V7, TAIL_V7, expr);
        assert!(lacks_all(&got, &ASCII_V7), "{expr}: {got:?}");
        assert!(lacks_all(&got, &UPDATES_V7), "{expr}: {got:?}");
        for name in ASCII_V7 {
            assert!(
                !accepted_in(c, uri, SOURCE_V7, TAIL_V7, &v7_call(expr, name)),
                "{expr}.{name}"
            );
        }
    }
    for expr in [
        "by",
        "BY",
        "b\"hi\"",
        "by.set(0, 1)",
        "by.swap(0, 1)",
        "BY.fill(0)",
        "by.to_ascii_uppercase()",
        "b\"hi\".to_ascii_lowercase()",
        "b\"hi\".fill(0)",
        "u.to_le_bytes()",
        "by.reverse()",
        "by.set(0, 1).swap(0, 1).to_ascii_lowercase()",
    ] {
        let got = labels_in(c, uri, SOURCE_V7, TAIL_V7, expr);
        assert!(has_all(&got, &ASCII_V7), "{expr}: {got:?}");
        assert!(has_all(&got, &UPDATES_V7), "{expr}: {got:?}");
        assert!(has_all(&got, &["len", "reverse"]), "{expr}: {got:?}");
        assert!(lacks_all(&got, &["count_ones"]), "{expr}: {got:?}");
        for name in ASCII_V7.into_iter().chain(UPDATES_V7) {
            assert!(
                accepted_in(c, uri, SOURCE_V7, TAIL_V7, &v7_call(expr, name)),
                "{expr}.{name}"
            );
        }
    }
    for expr in [
        "w",
        "W",
        "ps",
        "PS",
        "w.set(0, 1)",
        "ps.swap(0, 1)",
        "w.fill(1).reverse()",
        "[1, 2]",
        "by.chunks::<2>()",
    ] {
        let got = labels_in(c, uri, SOURCE_V7, TAIL_V7, expr);
        assert!(has_all(&got, &UPDATES_V7), "{expr}: {got:?}");
        assert!(has_all(&got, &["len", "reverse"]), "{expr}: {got:?}");
        assert!(lacks_all(&got, &ASCII_V7), "{expr}: {got:?}");
        for name in UPDATES_V7 {
            assert!(
                accepted_in(c, uri, SOURCE_V7, TAIL_V7, &v7_call(expr, name)),
                "{expr}.{name}"
            );
        }
        for name in ASCII_V7 {
            assert!(
                !accepted_in(c, uri, SOURCE_V7, TAIL_V7, &v7_call(expr, name)),
                "{expr}.{name}"
            );
        }
    }
}

fn check_v8(c: &mut Client) {
    let uri = "file:///const-builtins-v8/main.rc";
    recant_syntax::parse_checked(SOURCE_V8).unwrap();
    for expr in [
        "c",
        "C",
        "(u as u8)",
        "by.first()",
        "by.skip::<1>().first()",
        "BY.skip::<2>().last()",
        "b\"hi\".skip::<1>().first()",
        "c.to_ascii_uppercase()",
    ] {
        let got = labels_in(c, uri, SOURCE_V8, TAIL_V8, expr);
        assert!(has_all(&got, &PREDICATES), "{expr}: {got:?}");
        assert!(
            has_all(&got, &["count_ones", "is_ascii"]),
            "{expr}: {got:?}"
        );
        assert!(lacks_all(&got, &DIVIDERS), "{expr}: {got:?}");
        for name in PREDICATES {
            assert!(
                accepted_in(c, uri, SOURCE_V8, TAIL_V8, &v8_call(expr, name)),
                "{expr}.{name}"
            );
        }
        for name in DIVIDERS {
            assert!(
                !accepted_in(c, uri, SOURCE_V8, TAIL_V8, &v8_call(expr, name)),
                "{expr}.{name}"
            );
        }
    }
    for expr in [
        "u",
        "x",
        "s",
        "65",
        "U16",
        "b\"hi\"[0]",
        "(c as u32)",
        "(c as i8)",
        "u64::BITS",
        "c.is_ascii_digit()",
        "by.is_ascii_alphabetic()",
        "w.first()",
        "w.skip::<1>().first()",
    ] {
        let got = labels_in(c, uri, SOURCE_V8, TAIL_V8, expr);
        assert!(lacks_all(&got, &PREDICATES), "{expr}: {got:?}");
        assert!(lacks_all(&got, &DIVIDERS), "{expr}: {got:?}");
        for name in PREDICATES.into_iter().chain(DIVIDERS) {
            assert!(
                !accepted_in(c, uri, SOURCE_V8, TAIL_V8, &v8_call(expr, name)),
                "{expr}.{name}"
            );
        }
    }
    for expr in [
        "by",
        "BY",
        "b\"hi\"",
        "by.skip::<1>()",
        "BY.skip::<0>()",
        "b\"hello\".skip::<2>()",
        "by.skip::<1>().to_ascii_uppercase()",
        "by.skip::<1>().skip::<1>()",
        "by.split_at::<2>().0",
        "by.split_at::<2>().1",
        "b\"hello\".split_at::<2>().0",
        "b\"hello\".split_at::<2>().1",
        "by.reverse().skip::<1>()",
    ] {
        let got = labels_in(c, uri, SOURCE_V8, TAIL_V8, expr);
        assert!(has_all(&got, &PREDICATES), "{expr}: {got:?}");
        assert!(has_all(&got, &DIVIDERS), "{expr}: {got:?}");
        assert!(
            has_all(&got, &["len", "take", "is_ascii"]),
            "{expr}: {got:?}"
        );
        assert!(lacks_all(&got, &["count_ones"]), "{expr}: {got:?}");
        for name in PREDICATES.into_iter().chain(DIVIDERS) {
            assert!(
                accepted_in(c, uri, SOURCE_V8, TAIL_V8, &v8_call(expr, name)),
                "{expr}.{name}"
            );
        }
    }
    for expr in [
        "w",
        "W",
        "ps",
        "PS",
        "w.skip::<1>()",
        "ps.skip::<1>()",
        "w.split_at::<2>().0",
        "w.split_at::<2>().1",
        "[1, 2, 3]",
        "by.chunks::<2>()",
    ] {
        let got = labels_in(c, uri, SOURCE_V8, TAIL_V8, expr);
        assert!(has_all(&got, &DIVIDERS), "{expr}: {got:?}");
        assert!(has_all(&got, &["len", "take"]), "{expr}: {got:?}");
        assert!(lacks_all(&got, &PREDICATES), "{expr}: {got:?}");
        assert!(lacks_all(&got, &["is_ascii"]), "{expr}: {got:?}");
        for name in DIVIDERS {
            assert!(
                accepted_in(c, uri, SOURCE_V8, TAIL_V8, &v8_call(expr, name)),
                "{expr}.{name}"
            );
        }
        for name in PREDICATES {
            assert!(
                !accepted_in(c, uri, SOURCE_V8, TAIL_V8, &v8_call(expr, name)),
                "{expr}.{name}"
            );
        }
    }
    for expr in [
        "w.split_at::<2>()",
        "b\"hello\".split_at::<2>()",
        "ps.split_at::<1>()",
    ] {
        let got = labels_in(c, uri, SOURCE_V8, TAIL_V8, expr);
        assert!(lacks_all(&got, &PREDICATES), "{expr}: {got:?}");
        assert!(lacks_all(&got, &DIVIDERS), "{expr}: {got:?}");
        assert!(lacks_all(&got, &["len", "count_ones"]), "{expr}: {got:?}");
        for name in ["len", "skip", "is_ascii_digit"] {
            assert!(
                !accepted_in(c, uri, SOURCE_V8, TAIL_V8, &v8_call(expr, name)),
                "{expr}.{name}"
            );
        }
    }
    let got = labels_in(c, uri, SOURCE_V8, TAIL_V8, "halves");
    assert!(got.is_empty(), "halves: {got:?}");
    assert!(!accepted_in(c, uri, SOURCE_V8, TAIL_V8, "halves.len()"));
    for expr in ["halves.0", "pair.1"] {
        let got = labels_in(c, uri, SOURCE_V8, TAIL_V8, expr);
        assert!(has_all(&got, &["len", "skip"]), "{expr}: {got:?}");
        assert!(
            accepted_in(c, uri, SOURCE_V8, TAIL_V8, &format!("{expr}.len()")),
            "{expr}"
        );
    }
    for expr in ["(halves.0)", "(w.split_at::<1>()).1"] {
        let got = labels_in(c, uri, SOURCE_V8, TAIL_V8, expr);
        assert!(
            has_all(&got, &["len", "skip"]) || got.is_empty(),
            "{expr}: {got:?}"
        );
        assert!(
            accepted_in(c, uri, SOURCE_V8, TAIL_V8, &format!("{expr}.len()")),
            "{expr}"
        );
    }
    for expr in [
        "ps.skip::<1>().first()",
        "PS.skip::<2>().last()",
        "ps.skip::<1>()[0]",
    ] {
        let got = labels_in(c, uri, SOURCE_V8, TAIL_V8, expr);
        assert_eq!(got, vec!["x".to_owned(), "y".to_owned()], "{expr}");
        assert!(
            accepted_in(c, uri, SOURCE_V8, TAIL_V8, &format!("{expr}.x")),
            "{expr}"
        );
    }
}

#[test]
fn const_builtins_v6_to_v8_and_int_math_completions_match_compiler() {
    let mut c = started();
    check_v6_and_math(&mut c);
    check_v7(&mut c);
    check_v8(&mut c);
    c.close();
}
