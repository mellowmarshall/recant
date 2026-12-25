#![doc = "Const `T::BITS`, repeat turbofish signature help, and `skip`/`split_at` boundary hints."]

use crate::const_builtin_fixtures::{
    DIVIDERS, PREDICATES, SOURCE_V6, SOURCE_V8, TAIL_V6, TAIL_V8, accepted_in, items_in, labels_in,
    probed_in, v8_call,
};
use crate::json::Json;
use crate::protocol::{Client, at, field};
use crate::queries::{has_all, lacks_all, started, type_hints};

const URI_V6: &str = "file:///const-builtins-v6/main.rc";
const URI_V8: &str = "file:///const-builtins-v8/main.rc";

const INTEGERS: [(&str, u32); 8] = [
    ("u8", 8),
    ("i8", 8),
    ("u16", 16),
    ("i16", 16),
    ("u32", 32),
    ("i32", 32),
    ("u64", 64),
    ("i64", 64),
];

fn probe_hint(c: &mut Client, statement: &str) -> Option<String> {
    let text = probed_in(SOURCE_V8, TAIL_V8, statement);
    c.open(URI_V8, &text);
    let at = text.find("probe").unwrap() + "probe".len();
    type_hints(c, URI_V8, &text)
        .into_iter()
        .find(|(hint, _)| *hint == at)
        .map(|(_, label)| label)
}

#[test]
fn turbofish_signature_help_shows_the_repeat_count() {
    let mut c = started();
    for (typed, active) in [("a.repeat::<", 0), ("b\"ab\".repeat::<", 0)] {
        let probe = format!("  let probe = {typed}");
        let text = SOURCE_V6.replacen(TAIL_V6, &format!("{probe}\n{TAIL_V6}"), 1);
        let offset = text.find(&probe).unwrap() + probe.len();
        c.open(URI_V6, &text);
        let help = c.result("textDocument/signatureHelp", at(URI_V6, &text, offset));
        let signature = &field(&help, "signatures").array().unwrap()[0];
        assert_eq!(
            field(signature, "label").str(),
            Some("fn repeat::<K: u32>(self) -> [T; N * K]"),
            "{typed}"
        );
        assert_eq!(
            field(signature, "parameters").array().unwrap().len(),
            1,
            "{typed}"
        );
        assert_eq!(
            field(&help, "activeParameter").integer::<usize>(),
            Some(active),
            "{typed}"
        );
    }
    c.close();
}

#[test]
fn bits_completes_hovers_and_is_a_u32_receiver() {
    recant_syntax::parse_checked(SOURCE_V8).unwrap();
    let mut c = started();
    for (ty, width) in INTEGERS {
        let found = items_in(&mut c, URI_V8, SOURCE_V8, TAIL_V8, ty, "::");
        let bits: Vec<_> = found.iter().filter(|(label, _)| label == "BITS").collect();
        assert_eq!(bits.len(), 1, "{ty}: {found:?}");
        assert_eq!(bits[0].1, "const BITS: u32", "{ty}");
        let limit = format!("const MAX: {ty}");
        assert!(found.iter().any(|(_, detail)| *detail == limit), "{ty}");
        let only = items_in(&mut c, URI_V8, SOURCE_V8, TAIL_V8, &format!("{ty}::B"), "");
        let names: Vec<_> = only.iter().map(|(label, _)| label.as_str()).collect();
        assert_eq!(names, ["BITS", "BYTES"], "{ty}");

        let expr = format!("{ty}::BITS");
        let got = labels_in(&mut c, URI_V8, SOURCE_V8, TAIL_V8, &expr);
        assert!(
            has_all(&got, &["count_ones", "ilog2", "is_power_of_two", "pow"]),
            "{expr}: {got:?}"
        );
        assert!(lacks_all(&got, &PREDICATES), "{expr}: {got:?}");
        assert!(lacks_all(&got, &DIVIDERS), "{expr}: {got:?}");
        assert!(
            lacks_all(&got, &["abs", "signum", "len", "is_ascii", "BITS"]),
            "{expr}: {got:?}"
        );
        for name in ["count_ones", "ilog2", "is_power_of_two", "trailing_zeros"] {
            assert!(
                accepted_in(&mut c, URI_V8, SOURCE_V8, TAIL_V8, &v8_call(&expr, name)),
                "{expr}.{name}"
            );
        }
        for name in ["abs", "signum", "len", "is_ascii_digit"] {
            assert!(
                !accepted_in(&mut c, URI_V8, SOURCE_V8, TAIL_V8, &v8_call(&expr, name)),
                "{expr}.{name}"
            );
        }

        let text = probed_in(SOURCE_V8, TAIL_V8, &expr);
        c.open(URI_V8, &text);
        let offset = text.find("  let probe = ").unwrap() + "  let probe = ".len() + ty.len() + 3;
        let hover = c.result("textDocument/hover", at(URI_V8, &text, offset));
        let note = field(field(&hover, "contents"), "value").str().unwrap();
        let code = format!("```recant\nconst BITS: u32 = {width}\n```");
        assert!(note.contains(&code), "{ty}: {note}");
        assert!(
            note.contains(&format!("Bit width of the integer type `{ty}`")),
            "{ty}: {note}"
        );
        assert_eq!(probe_hint(&mut c, &expr).as_deref(), Some(": u32"), "{ty}");
        let typed_probe = format!("{expr}\n  let typed: u32 = probe");
        assert!(
            accepted_in(&mut c, URI_V8, SOURCE_V8, TAIL_V8, &typed_probe),
            "{ty}"
        );
    }
    let boolean = items_in(&mut c, URI_V8, SOURCE_V8, TAIL_V8, "bool", "::");
    assert!(
        boolean.iter().all(|(label, _)| label != "BITS"),
        "{boolean:?}"
    );
    assert_eq!(probe_hint(&mut c, "bool::BITS"), None);
    for expr in ["bool::BITS", "u8::WIDTH"] {
        assert!(
            !accepted_in(&mut c, URI_V8, SOURCE_V8, TAIL_V8, expr),
            "{expr}"
        );
        let text = probed_in(SOURCE_V8, TAIL_V8, expr);
        c.open(URI_V8, &text);
        let offset = text.find("  let probe = ").unwrap() + "  let probe = ".len() + expr.len() - 1;
        assert_eq!(
            c.result("textDocument/hover", at(URI_V8, &text, offset)),
            Json::Null,
            "{expr}"
        );
    }
    c.close();
}

#[test]
fn hints_follow_the_compiler_on_every_split_point() {
    let mut c = started();
    for (statement, hint) in [
        ("w.skip::<0>()", Some(": [u16; 4]")),
        ("w.skip::<3>()", Some(": [u16; 1]")),
        ("ps.skip::<1>()", Some(": [Point; 2]")),
        ("w.split_at::<1>()", Some(": ([u16; 1], [u16; 3])")),
        ("w.split_at::<3>()", Some(": ([u16; 3], [u16; 1])")),
        ("by.split_at::<2>()", Some(": ([u8; 2], [u8; 2])")),
        ("w.skip::<1>().skip::<1>()", Some(": [u16; 2]")),
        (
            "w.skip::<1>().split_at::<1>()",
            Some(": ([u16; 1], [u16; 2])"),
        ),
        ("by.skip::<1>().is_ascii_digit()", Some(": bool")),
        ("b\"hello\".skip::<2>().is_ascii_lowercase()", None),
        ("b\"hello\"[0].count_ones()", Some(": u32")),
        ("b\"hello\".skip::<2>()", None),
        ("b\"hello\".skip::<5>()", None),
        ("b\"hello\".split_at::<0>()", None),
        ("b\"hello\".split_at::<5>()", None),
    ] {
        assert!(
            accepted_in(&mut c, URI_V8, SOURCE_V8, TAIL_V8, statement),
            "{statement}"
        );
        assert_eq!(
            probe_hint(&mut c, statement).as_deref(),
            hint,
            "{statement}"
        );
        if let Some(hint) = hint {
            let base = probed_in(SOURCE_V8, TAIL_V8, statement);
            let text = base.replacen("let probe", &format!("let probe{hint}"), 1);
            recant_syntax::parse_checked(&text).unwrap_or_else(|e| panic!("{statement}: {e:?}"));
        }
    }
    for statement in [
        "w.skip::<4>()",
        "w.skip::<5>()",
        "ps.skip::<3>()",
        "w.split_at::<0>()",
        "w.split_at::<4>()",
        "w.split_at::<9>()",
        "ps.split_at::<3>()",
        "b\"hello\".skip::<6>()",
        "b\"hello\".split_at::<6>()",
        "u.skip::<1>()",
        "c.split_at::<1>()",
        "w.skip()",
        "w.split_at::<1, 2>()",
    ] {
        assert!(
            !accepted_in(&mut c, URI_V8, SOURCE_V8, TAIL_V8, statement),
            "{statement}"
        );
        assert_eq!(probe_hint(&mut c, statement), None, "{statement}");
    }
    c.close();
}
