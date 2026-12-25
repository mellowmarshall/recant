#![doc = "Struct-returning const fn hints, scalar limit receivers, split halves, and sort checks."]

use crate::json::{Json, object};
use crate::nested_struct_receivers::{
    ASCII, INTEGERS, NONE, OTHER, POINT, SEQUENCE, URI, accepted, byte_array, byte_like, checked,
    completions, has, labels, members, probed, sequence, signed, unsigned,
};
use crate::protocol::*;

fn hints(c: &mut Client, text: &str) -> Vec<(usize, String)> {
    let mut params = doc(URI);
    put(
        &mut params,
        "range",
        object([
            ("start", position(text, 0)),
            ("end", position(text, text.len())),
        ]),
    );
    c.result("textDocument/inlayHint", params)
        .array()
        .unwrap()
        .iter()
        .map(|hint| {
            (
                byte(text, field(hint, "position")),
                field(hint, "label").str().unwrap().to_owned(),
            )
        })
        .filter(|(_, label)| label.starts_with(": "))
        .collect()
}

fn evaluated(c: &mut Client, lets: &[(&str, &str)]) {
    let body: String = lets
        .iter()
        .map(|(statement, _)| format!("  {statement}\n"))
        .collect();
    let source = probed(&body);
    recant_syntax::parse_checked(&source).unwrap_or_else(|e| panic!("{e:?}\n{source}"));
    c.open(URI, &source);
    let got = hints(c, &source);
    assert_eq!(c.diagnostics[URI], Json::Array(vec![]), "{source}");
    let named: Vec<(&str, &str)> = got
        .iter()
        .map(|(at, label)| (source[..*at].rsplit(' ').next().unwrap(), label.as_str()))
        .collect();
    let expected: Vec<(&str, &str)> = lets
        .iter()
        .filter(|(_, hint)| !hint.is_empty())
        .map(|(statement, hint)| (statement.split(' ').nth(1).unwrap(), *hint))
        .collect();
    assert_eq!(named, expected, "{source}");
    let mut annotated = source.clone();
    for (at, label) in got.iter().rev() {
        annotated.insert_str(*at, label);
    }
    recant_syntax::parse_checked(&annotated).unwrap_or_else(|e| panic!("{e:?}\n{annotated}"));
    c.open(URI, &annotated);
    assert!(hints(c, &annotated).is_empty(), "{annotated}");
    assert_eq!(c.diagnostics[URI], Json::Array(vec![]), "{annotated}");
    for (at, label) in &got {
        let mut single = source.clone();
        single.insert_str(*at, label);
        recant_syntax::parse_checked(&single).unwrap_or_else(|e| panic!("{e:?}\n{single}"));
        c.open(URI, &single);
        hints(c, &single);
        assert_eq!(c.diagnostics[URI], Json::Array(vec![]), "{label}: {single}");
    }
}

fn silent(c: &mut Client, statement: &str) -> bool {
    let text = probed(&format!("  {statement}\n"));
    c.open(URI, &text);
    hints(c, &text).is_empty()
}

#[test]
fn struct_returning_const_fns_hint_their_exact_type() {
    let mut c = Client::start();
    c.initialize();
    evaluated(
        &mut c,
        &[
            ("let direct = p.first()", ": Other"),
            ("let element = ps.first()", ": Point"),
            ("let chained = ps.first().first()", ": Other"),
            ("let indexed = ps[0].first()", ": Other"),
            ("let row = gg.first()", ": [Point; 2]"),
            ("let cell = gg.first().first()", ": Point"),
            ("let mixed = gg[0].first()", ": Point"),
            ("let deep = gg.first().first().first()", ": Other"),
            ("let plane = ggg.first()", ": [[Point; 2]; 2]"),
            ("let corner = ggg.first().first().first()", ": Point"),
            ("let far = ggg.first().first().first().first()", ": Other"),
            ("let free = make()", ": Other"),
            ("let method = p.mk()", ": Other"),
            ("let field = make().z", ": u32"),
            ("let list = make_pts()", ": [Point; 2]"),
            ("let scalar = count()", ": u32"),
            ("let tuple = pair()", ": (u8, u16)"),
            ("let raw = bytes()", ": [u8; 2]"),
            ("let fixed = PS.first().first()", ": Other"),
        ],
    );
    c.close();
}

fn invoke(expr: &str, label: &str, detail: &str) -> String {
    let (head, rest) = detail.split_once('(').unwrap();
    let args: Vec<&str> = rest
        .split_once(')')
        .unwrap()
        .0
        .split(", ")
        .skip(1)
        .map(|param| match param.split_once(": ").unwrap().1 {
            "u32" => "1",
            "bool" => "true",
            _ => expr,
        })
        .collect();
    let generics = if head.contains("::<") { "::<1>" } else { "" };
    format!("{expr}.{label}{generics}({})", args.join(", "))
}

#[test]
fn scalar_limits_are_receivers_of_their_owner_type() {
    let mut c = Client::start();
    c.initialize();
    for ty in INTEGERS {
        let typed = labels(&mut c, "", &format!("(3 as {ty})"));
        for limit in ["MIN", "MAX"] {
            let got = labels(&mut c, "", &format!("{ty}::{limit}"));
            assert_eq!(got, typed, "{ty}::{limit}");
            let kind = match ty {
                "u8" => byte_like(&got),
                _ if ty.starts_with('u') => unsigned(&got),
                _ => signed(&got),
            };
            assert!(kind, "{ty}::{limit}: {got:?}");
        }
        let bits = labels(&mut c, "", &format!("{ty}::BITS"));
        assert!(unsigned(&bits), "{ty}::BITS: {bits:?}");
    }
    for expr in [
        "bool::MIN",
        "bool::MAX",
        "bool::BITS",
        "Point::MAX",
        "p.MAX",
    ] {
        assert_eq!(labels(&mut c, "", expr), NONE, "{expr}");
    }
    let mut compiled = 0;
    for expr in ["u8::MAX", "i8::MAX", "u32::MAX", "u64::BITS", "i64::MAX"] {
        let offered = completions(&mut c, "", expr);
        assert!(offered.len() > 20, "{expr}: {offered:?}");
        for (label, detail) in offered {
            let call = invoke(expr, &label, &detail);
            match checked(&mut c, &format!("  let probe = {call}\n")) {
                Ok(()) => compiled += 1,
                Err(error) => assert!(error.contains("overflow"), "{call}: {error}"),
            }
        }
    }
    assert!(compiled > 150, "{compiled}");
    for call in [
        "u8::MAX.is_ascii()",
        "u8::MIN.is_ascii_digit()",
        "i8::MAX.count_ones()",
        "i64::MAX.signum()",
        "u32::MAX.ilog2()",
        "u16::MAX.ilog10()",
    ] {
        assert!(accepted(&mut c, "", call), "{call}");
    }
    assert!(!accepted(&mut c, "", "bool::MAX.count_ones()"));
    evaluated(
        &mut c,
        &[
            ("let ones = u8::MAX.count_ones()", ": u32"),
            ("let size = i8::MAX.abs()", ": i8"),
            ("let low = u16::MIN.max(3)", ": u16"),
        ],
    );
    c.close();
}

#[test]
fn split_halves_chain_into_struct_members() {
    let mut c = Client::start();
    c.initialize();
    for expr in ["ps.split_at::<1>().0", "ps.split_at::<1>().1"] {
        sequence(&mut c, "", expr);
    }
    for expr in ["by.split_at::<2>().0", "by.split_at::<1>().1"] {
        let got = labels(&mut c, "", expr);
        assert!(byte_array(&got), "{expr}: {got:?}");
        assert!(
            accepted(&mut c, "", &format!("{expr}.is_ascii()")),
            "{expr}"
        );
    }
    for expr in [
        "ps.split_at::<1>().0.first()",
        "ps.split_at::<1>().1.last()",
        "ps.split_at::<1>().0[0]",
        "ps.reverse().split_at::<1>().1[0]",
        "gg.split_at::<1>().0.first().last()",
    ] {
        members(&mut c, "", expr, &POINT, "z");
    }
    members(
        &mut c,
        "",
        "ps.split_at::<1>().0.first().first()",
        &OTHER,
        "x",
    );
    for expr in [
        "ps.split_at::<1>().first()",
        "ps.split_at::<1>().2.first()",
        "ps.split_at::<1>().0.first()[0]",
    ] {
        assert_eq!(labels(&mut c, "", expr), NONE, "{expr}");
        assert!(!accepted(&mut c, "", &format!("{expr}.x")), "{expr}");
    }
    evaluated(
        &mut c,
        &[
            ("let a = ps.split_at::<1>().0", ": [Point; 1]"),
            ("let b = by.split_at::<2>().1", ": [u8; 2]"),
            ("let c = ps.split_at::<1>().1", ": [Point; 1]"),
            ("let d = by.split_at::<1>().1", ": [u8; 3]"),
            ("let e = by.split_at::<3>().0", ": [u8; 3]"),
            ("let f = ps.split_at::<1>().0.first()", ": Point"),
            ("let g = ps.split_at::<1>().1.last().first()", ": Other"),
            ("let h = gg.split_at::<1>().0", ": [[Point; 2]; 1]"),
            ("let named = ps.split_at::<K>().0", ""),
        ],
    );
    for statement in [
        "let probe = ps.split_at::<0>().0",
        "let probe = ps.split_at::<2>().0",
        "let probe = ps.split_at::<2>().1",
        "let probe = by.split_at::<4>().0",
        "let probe = ps.split_at::<1>().2",
    ] {
        assert!(silent(&mut c, statement), "{statement}");
        assert!(
            checked(&mut c, &format!("  {statement}\n")).is_err(),
            "{statement}"
        );
    }
    c.close();
}

#[test]
fn unannotated_sequences_and_sort_follow_the_compiler() {
    let mut c = Client::start();
    c.initialize();
    for lets in [
        "  let v = ps\n",
        "  let v = wr.pts\n",
        "  let v = make_pts()\n",
        "  let v = [p, p]\n",
        "  let v = gg[0]\n",
        "  let v = gg.first()\n",
        "  let v = ps.reverse()\n",
        "  let v = ps.split_at::<1>().0\n",
        "  let u = ps\n  let v = u\n",
    ] {
        sequence(&mut c, lets, "v");
        members(&mut c, lets, "v.first()", &POINT, "z");
        members(&mut c, lets, "v[0]", &POINT, "z");
        members(&mut c, lets, "v.first().first()", &OTHER, "x");
        assert_eq!(labels(&mut c, lets, "v[0][0]"), NONE, "{lets}");
    }
    let nested = "  let v = [[p, p], [p, p]]\n";
    sequence(&mut c, nested, "v");
    sequence(&mut c, nested, "v.first()");
    members(&mut c, nested, "v[1].last()", &POINT, "z");
    let plain = "  let v = p\n";
    members(&mut c, plain, "v", &POINT, "z");
    assert_eq!(labels(&mut c, plain, "v[0]"), NONE);
    let length = "  let v = ps.len()\n";
    let got = labels(&mut c, length, "v");
    assert!(unsigned(&got), "{got:?}");
    evaluated(
        &mut c,
        &[
            ("let v = ps", ": [Point; 2]"),
            ("let head = v.first()", ": Point"),
            ("let other = v.first().first()", ": Other"),
            ("let w = wr.pts", ": [Point; 2]"),
            ("let tail = w.last()", ": Point"),
            ("let made = make_pts()", ": [Point; 2]"),
            ("let item = made[1]", ": Point"),
            ("let lit = [p, p]", ": [Point; 2]"),
            ("let twin = lit.first().first()", ": Other"),
            ("let row = gg.first()", ": [Point; 2]"),
            ("let cell = row.last()", ": Point"),
        ],
    );
    for expr in [
        "ps.sort()",
        "gg.sort()",
        "ps.sort().first()",
        "ps.reverse().sort()",
    ] {
        assert_eq!(labels(&mut c, "", expr), NONE, "{expr}");
        assert!(!accepted(&mut c, "", expr), "{expr}");
        assert!(silent(&mut c, &format!("let probe = {expr}")), "{expr}");
    }
    assert!(!accepted(&mut c, "", "[true, false].sort()"));
    assert!(silent(&mut c, "let probe = [true, false].sort()"));
    for expr in ["b\"cab\".sort()", "by.sort()", "by.reverse().sort()"] {
        let got = labels(&mut c, "", expr);
        assert!(has(&got, &SEQUENCE) && has(&got, &ASCII), "{expr}: {got:?}");
        assert!(accepted(&mut c, "", expr), "{expr}");
        assert!(accepted(&mut c, "", &format!("{expr}.first()")), "{expr}");
    }
    let got = labels(&mut c, "", "[3, 1, 2].sort()");
    assert!(has(&got, &SEQUENCE), "{got:?}");
    assert!(accepted(&mut c, "", "[3, 1, 2].sort()"));
    evaluated(&mut c, &[("let sorted = by.sort()", ": [u8; 4]")]);
    c.close();
}
