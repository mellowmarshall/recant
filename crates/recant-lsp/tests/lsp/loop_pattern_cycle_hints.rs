#![doc = "Scalar limits, logical negation, loop patterns, and cyclic constant hint checks."]

use crate::json::Json;
use crate::protocol::*;
use crate::tuple_field_hints::{
    SOURCE, TAIL, URI, checked, has, hints, hover, labels, lacks, probed, sound, wrong,
};

#[test]
fn scalar_limits_keep_their_owner_type() {
    let mut c = Client::start();
    c.initialize();
    checked(
        &mut c,
        &[
            ("let (aa, bb) = (u8::MAX, 1 as u16)", &["aa: u8", "bb: u16"]),
            ("let (aa, bb) = (i8::MIN, u64::MAX)", &["aa: i8", "bb: u64"]),
            (
                "let (aa, bb) = (i16::BITS, u64::BYTES)",
                &["aa: u32", "bb: u32"],
            ),
            (
                "let (aa, bb) = ((u8::MAX), (i64::MIN))",
                &["aa: u8", "bb: i64"],
            ),
            (
                "let (aa, bb) = (u8::MAX - 1, u8::MAX as u16)",
                &["aa: u8", "bb: u16"],
            ),
            (
                "let (aa, bb) = (u8::MAX.count_ones(), i8::MIN.unsigned_abs())",
                &["aa: u32", "bb: u8"],
            ),
            (
                "let (aa, bb) = (u8::MAX == 3, [u16::MAX, 1])",
                &["aa: bool"],
            ),
            (
                "let am = u8::MAX; let ab = i16::BITS",
                &["am: u8", "ab: u32"],
            ),
            ("let lim = (i8::MIN, u16::MAX)", &["lim: (i8, u16)"]),
            (
                "let (aa, bb) = (u8::MAX, 1 as u16); let bits = aa.count_ones()",
                &["aa: u8", "bb: u16", "bits: u32"],
            ),
            (
                "let (sl, bb) = (i8::MIN, 1 as u16); let size = sl.unsigned_abs()",
                &["sl: i8", "bb: u16", "size: u8"],
            ),
        ],
    );
    let lets = "  let (aa, sl, wide) = (u8::MAX, i8::MIN, u64::BITS)\n";
    for (name, ty, present, absent) in [
        ("aa", "u8", "is_ascii_digit", "unsigned_abs"),
        ("sl", "i8", "unsigned_abs", "is_ascii_digit"),
        ("wide", "u32", "count_ones", "unsigned_abs"),
    ] {
        let got = labels(&mut c, lets, name);
        assert!(has(&got, &[present, "count_ones"]), "{name}: {got:?}");
        assert!(lacks(&got, &[absent]), "{name}: {got:?}");
        assert!(
            sound(&format!("{lets}  let chk = {name}.{present}()\n")),
            "{name}"
        );
        assert!(
            !sound(&format!("{lets}  let chk = {name}.{absent}()\n")),
            "{name}"
        );
        let note = hover(&mut c, lets, name);
        assert!(note.contains(&format!("· {ty}")), "{name}: {note}");
    }
    assert!(!sound("  let neg = -u8::MAX\n"));
    c.close();
}

#[test]
fn logical_negation_is_bool_and_complement_keeps_its_integer() {
    let mut c = Client::start();
    c.initialize();
    checked(
        &mut c,
        &[
            ("let s2 = !(1 < 2)", &["s2: bool"]),
            ("let (r, s) = (1 < 2, !(1 < 2))", &["r: bool", "s: bool"]),
            ("let b = !flag", &["b: bool"]),
            ("let b2 = !(one == one && one < one)", &["b2: bool"]),
            ("let b3 = !!flag", &["b3: bool"]),
            ("let b4 = !0", &["b4: bool"]),
            ("let s3 = !flag && flag", &["s3: bool"]),
            ("let s4 = !(1 < 2) == flag", &["s4: bool"]),
            ("let s5 = (!flag)", &["s5: bool"]),
            ("let x = one < one; let y = !x", &["x: bool", "y: bool"]),
            ("let (r, s) = ((!flag), !!flag)", &["r: bool", "s: bool"]),
            ("let (r, s) = (!NOTX, N)", &["r: bool", "s: u32"]),
            ("let (r, s) = (!flag as u8, flag)", &["r: u8", "s: bool"]),
            ("let t = (1 < 2, !flag)", &["t: (bool, bool)"]),
            ("let arr = [!flag, flag]", &["arr: [bool; 2]"]),
            ("let b7 = ~one", &["b7: u32"]),
            ("let (r, s) = (~one, !flag)", &["r: u32", "s: bool"]),
            (
                "let (tt, tu) = (~one, ~(1 as i16))",
                &["tt: u32", "tu: i16"],
            ),
            (
                "let (tw, tz) = (~~one, ~(1 as u64))",
                &["tw: u32", "tz: u64"],
            ),
            ("let (r, s) = (-1, !(flag))", &["s: bool"]),
            ("let (r, s) = (1 << 2, small << 1)", &["r: u32", "s: u8"]),
        ],
    );
    let cast_lets = concat!(
        "  let c1 = !flag as u8\n",
        "  let c2 = !flag as u8 as u16\n",
        "  let c3 = !(one == one) as u32\n",
        "  let (tt, tu) = (~one, ~(1 as i16))\n",
    );
    for name in ["c1", "c2", "c3", "tt"] {
        let got = labels(&mut c, cast_lets, name);
        assert!(
            got.iter().any(|l| l == "count_ones") && got.iter().any(|l| l == "wrapping_add"),
            "{name}: {got:?}"
        );
        assert!(sound(&format!(
            "{cast_lets}  let chk = {name}.count_ones()\n"
        )));
    }
    let tu_got = labels(&mut c, cast_lets, "tu");
    assert!(tu_got.iter().any(|l| l == "unsigned_abs"), "tu: {tu_got:?}");
    assert!(hover(&mut c, cast_lets, "tu").contains("· i16"));
    assert!(sound(&format!(
        "{cast_lets}  let chk = tu.unsigned_abs()\n"
    )));
    for (name, value) in [("nx", "NOTX"), ("nw", "NOTW")] {
        let text = probed(&format!("  let {name} = {value}\n"));
        c.open(URI, &text);
        let got = hints(&mut c, &text);
        assert_eq!(got.len(), 1, "{value}");
        assert_eq!(got[0].1, ": bool", "{value}");
        assert!(sound(&format!("  let {name}: bool = {value}\n")), "{value}");
    }
    for invalid in ["!one", "!small", "!(one)", "~small", "~flag"] {
        assert!(!sound(&format!("  let chk = {invalid}\n")), "{invalid}");
    }
    let lets = "  let (r, s) = (1 < 2, !(1 < 2))\n  let b = !flag\n";
    for name in ["r", "s"] {
        let note = hover(&mut c, lets, name);
        assert!(note.contains("· bool"), "{name}: {note}");
    }
    for name in ["r", "s", "b"] {
        let got = labels(&mut c, lets, name);
        assert!(
            lacks(&got, &["count_ones", "swap_bytes"]),
            "{name}: {got:?}"
        );
        assert!(!sound(&format!("{lets}  let chk = {name}.count_ones()\n")));
    }
    c.close();
}

#[test]
fn loop_patterns_follow_the_same_element_types() {
    let mut c = Client::start();
    c.initialize();
    for (head, name, label) in [
        ("for (fa, fb) in [(u8::MAX, !flag)]", "fa", Some(": u8")),
        ("for (fa, fb) in [(u8::MAX, !flag)]", "fb", Some(": bool")),
        ("for (fa, fb) in [(i8::MIN, 1 < 2)]", "fa", Some(": i8")),
        (
            "for (fa, fb) in [([1 as u8, 2 as u8], 3 as u8)]",
            "fb",
            Some(": u8"),
        ),
        (
            "for (fa, fb) in [([1 as u8, 2 as u8], 3 as u8)]",
            "fa",
            None,
        ),
        (
            "for fa in [[1 as u8, 2 as u8], [3 as u8, 4 as u8]]",
            "fa",
            None,
        ),
        (
            "for [fa, fb] in [[1 as u8, 2 as u8], [3 as u8, 4 as u8]]",
            "fa",
            Some(": u8"),
        ),
        ("for fa in [u8::MAX, 1]", "fa", Some(": u8")),
        ("for fa in [!flag, flag]", "fa", Some(": bool")),
    ] {
        let body = |inner: &str| format!("  {head} {{\n{inner}  }}\n");
        let text = probed(&body(&format!("    let seen = {name}\n")));
        recant_syntax::parse_checked(&text).unwrap_or_else(|e| panic!("{e:?}\n{head}"));
        c.open(URI, &text);
        let got = hints(&mut c, &text);
        assert_eq!(c.diagnostics[URI], Json::Array(vec![]), "{head}");
        let seen = got
            .iter()
            .find(|(at, _)| text[..*at].ends_with("seen"))
            .map(|(_, label)| label.as_str());
        assert_eq!(seen, label, "{head}: {name}");
        let bound = got
            .iter()
            .find(|(at, _)| !text[..*at].ends_with("seen") && text[..*at].ends_with(name))
            .map(|(_, label)| label.as_str());
        assert_eq!(bound, label, "{head}: {name}: {got:?}");
        assert!(
            got.iter().all(|(at, hint)| {
                let prefix = &text[..*at];
                if prefix.ends_with("seen") || prefix.ends_with(name) {
                    Some(hint.as_str()) == label
                } else {
                    matches!(hint.as_str(), ": u8" | ": i8" | ": bool")
                }
            }),
            "{head}: {got:?}"
        );
        match label {
            Some(label) => {
                assert!(
                    sound(&body(&format!("    let chk{label} = {name}\n"))),
                    "{head}"
                );
                let other = wrong(label);
                assert!(
                    !sound(&body(&format!("    let chk{other} = {name}\n"))),
                    "{head}"
                );
            }
            None => assert!(
                !sound(&body(&format!("    let chk: u8 = {name}\n"))),
                "{head}"
            ),
        }
    }
    c.close();
}

#[test]
fn cyclic_constants_and_incomplete_edits_never_hint_a_guess() {
    let mut c = Client::start();
    c.initialize();
    let cyclic = SOURCE.replacen(
        "const N = 2\n",
        "const N = 2\nconst CA = (CB.0, !CB.1)\nconst CB = (CA.0, !CA.1)\nconst CC = !CC\n",
        1,
    );
    let lets = "  let a = CA.0\n  let b = CB.1\n  let (x, y) = CA\n  let w = CC\n  let (p, q) = (CC, CA.1)\n";
    let text = cyclic.replacen(TAIL, &format!("{lets}{TAIL}"), 1);
    assert!(recant_syntax::parse_checked(&text).is_err());
    c.open(URI, &text);
    let got = hints(&mut c, &text);
    let named: Vec<String> = got
        .iter()
        .map(|(at, label)| format!("{}{label}", text[..*at].rsplit([' ', '(']).next().unwrap()))
        .collect();
    assert_eq!(named, ["w: bool", "p: bool"]);
    for cut in [
        "  let (ar, br) = ([1 as u8, 2 as u8], 3 as u8",
        "  let (ar, br) = ([1 as u8, 2 as u8",
        "  let (ar, br) = (",
        "  let (ar, br) = ([",
        "  let (aa, bb) = (u8::, 1)",
        "  let (aa, bb) = (u8::MAX,",
        "  let (r, s) = (1 < 2, !(",
        "  let p0 = P.",
        "  let n = NEST.0.",
        "  let [a, b] = (1 as u8, 2 as u8)",
        "  let (a, b) = [1 as u8, 2 as u8]",
    ] {
        let text = probed(&format!("{cut}\n"));
        assert!(recant_syntax::parse_checked(&text).is_err(), "{cut}");
        c.open(URI, &text);
        let got = hints(&mut c, &text);
        assert!(got.is_empty(), "{cut}: {got:?}");
        let offset = text.find(cut).unwrap() + cut.len();
        c.result("textDocument/completion", at(URI, &text, offset));
        c.result("textDocument/hover", at(URI, &text, offset - 1));
    }
    c.close();
}
