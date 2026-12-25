#![doc = "Match payload binding hover, definition, completion, and missing-arm quick fixes."]

use crate::json::Json;
use crate::match_quickfix_imports::{
    ARMS, HEAD, LIB, LIB_URI, URI, VALID, WILDCARD, arms, fixed, line, offered, open, silent, start,
};
use crate::protocol::*;

#[test]
fn payload_bindings_hover_and_define() {
    let text = format!("{HEAD}{VALID}");
    let mut c = start();
    assert_eq!(open(&mut c, &text), Json::Array(vec![]));
    let inner = (URI, line(HEAD, "struct Outer"));
    let a = (URI, line(HEAD, "struct Inner"));
    let lib_inner = (LIB_URI, line(LIB, "struct Outer"));
    let lib_a = (LIB_URI, line(LIB, "struct Inner"));
    let here = |needle: &str| (URI, line(&text, needle));
    for (needle, shift, says, target) in [
        (
            "Deep::Wrap(o) if",
            11,
            "variable · Outer",
            here("Deep::Wrap(o)"),
        ),
        (
            "if o.inner.a == 1",
            3,
            "variable · Outer",
            here("Deep::Wrap(o)"),
        ),
        ("if o.inner.a == 1", 5, "field · Inner", inner),
        ("if o.inner.a == 1", 11, "field · u32", a),
        ("out += o.inner.a", 9, "field · Inner", inner),
        ("out += o.inner.a", 15, "field · u32", a),
        (
            "out += g.inner.a",
            7,
            "variable · Outer",
            here("Deep::Wrap(g)"),
        ),
        (
            "p.inner.a += 1",
            0,
            "variable · Outer",
            here("Deep::Wrap(p)"),
        ),
        ("p.inner.a += 1", 2, "field · Inner", inner),
        ("p.inner.a += 1", 8, "field · u32", a),
        ("match p.mode", 8, "field · Mode", inner),
        (
            "Deep::Wrap(q)",
            11,
            "variable · Outer",
            here("Deep::Wrap(q)"),
        ),
        ("q.inner.a += 1", 2, "field · Inner", inner),
        ("q.inner.a += 1", 8, "field · u32", a),
        (
            "r.inner.a += 1",
            0,
            "variable · Outer",
            here("Deep::Wrap(r)"),
        ),
        ("r.inner.a += 1", 8, "field · u32", a),
        ("match r.mode", 8, "field · Mode", inner),
        (
            "Box { inner }",
            6,
            "variable · Inner",
            here("Box { inner }"),
        ),
        ("inner.a += 1 }, Boxed", 6, "field · u32", a),
        (
            "lib::Deep::Wrap(s)",
            16,
            "variable · lib::Outer",
            here("lib::Deep::Wrap(s)"),
        ),
        ("s.inner.a += 1", 2, "field · lib::Inner", lib_inner),
        ("s.inner.a += 1", 8, "field · u32", lib_a),
        ("match s.mode", 8, "field · lib::Mode", lib_inner),
        ("Tagged::On(v)", 11, "variable · u32", here("Tagged::On(v)")),
        ("out += v }", 7, "variable · u32", here("Tagged::On(v)")),
        ("out += vv", 7, "variable · u32", here("Tagged::On(vv)")),
        ("out += w;", 7, "variable · u32", here("Wide { w, h }")),
        ("out += h", 7, "variable · u32", here("Wide { w, h }")),
        ("k.a += n", 0, "variable · Inner", here("Pair::Two(n, k)")),
        ("k.a += n", 2, "field · u32", a),
        ("k.a += n", 7, "variable · u32", here("Pair::Two(n, k)")),
        (
            "nonce += 1",
            0,
            "variable · u32",
            here("Open { key, nonce }"),
        ),
        (
            "Open { key, nonce }",
            7,
            "variable · u32",
            here("Open { key, nonce }"),
        ),
    ] {
        let offset = text.find(needle).unwrap() + shift;
        let hover = c
            .result("textDocument/hover", at(URI, &text, offset))
            .encode();
        assert!(hover.contains(says), "{needle}+{shift}: {hover}");
        let definition = c
            .result("textDocument/definition", at(URI, &text, offset))
            .encode();
        let (uri, line) = target;
        assert!(
            definition.contains(&format!("\"line\":{line}}}}},\"uri\":\"{uri}\"")),
            "{needle}+{shift}: {definition}"
        );
    }
    c.close();
}

#[test]
fn payload_bindings_complete_fields_while_typing() {
    let text = format!("{HEAD}{VALID}");
    let mut c = start();
    for (written, typed, labels) in [
        ("out += o.inner.a", "out += o. ", ["inner", "mode"]),
        ("out += o.inner.a", "out += o.inner. ", ["a", "mode"]),
        ("if o.inner.a == 1", "if o. == 1", ["inner", "mode"]),
        ("out += g.inner.a", "out += g.inner. ", ["a", "mode"]),
        ("p.inner.a += 1", "p. ", ["inner", "mode"]),
        ("q.inner.a += 1", "q. ", ["inner", "mode"]),
        ("r.inner.a += 1", "r.inner. ", ["a", "mode"]),
        ("inner.a += 1 }, Boxed", "inner. }, Boxed", ["a", "mode"]),
        ("s.inner.a += 1", "s. ", ["inner", "mode"]),
        ("s.inner.a += 1", "s.inner. ", ["a", "mode"]),
        ("k.a += n", "k. ", ["a", "mode"]),
    ] {
        let broken = text.replacen(written, typed, 1);
        assert_ne!(open(&mut c, &broken), Json::Array(vec![]), "{typed}");
        let offset = broken.find(typed).unwrap() + typed.find(". ").unwrap() + 1;
        let items = c
            .result("textDocument/completion", at(URI, &broken, offset))
            .encode();
        for label in labels {
            assert!(
                items.contains(&format!("\"label\":\"{label}\"")),
                "{typed}: {items}"
            );
        }
        assert!(!items.contains("\"label\":\"out\""), "{typed}: {items}");
    }
    c.close();
}

#[test]
fn payload_bindings_offer_missing_arms() {
    let mut c = start();
    for (body, arm) in [
        (
            "match d { Deep::Wrap(o) => { match o.mode { Mode::A => {} } }, Deep::None => {} }",
            "Mode::B => {}",
        ),
        (
            "match d { Deep::Wrap(o) => { match o.inner.mode { Mode::B => {} } }, Deep::None => {} }",
            "Mode::A => {}",
        ),
        (
            "match ds[i] { Deep::Wrap(o) => { match o.mode { Mode::A => {} } }, Deep::None => {} }",
            "Mode::B => {}",
        ),
        (
            "if let Deep::Wrap(o) = d { match o.mode { Mode::A => {} } }",
            "Mode::B => {}",
        ),
        (
            "if let Deep::Wrap(o) = ds[i] { match o.mode { Mode::A => {} } }",
            "Mode::B => {}",
        ),
        (
            "match bx { Boxed::Box { inner } => { match inner.mode { Mode::A => {} } }, Boxed::None => {} }",
            "Mode::B => {}",
        ),
        (
            "match pr { Pair::Two(n, k) => { match k.mode { Mode::A => {} } }, Pair::None => {} }",
            "Mode::B => {}",
        ),
        (
            "match ld { lib::Deep::Wrap(o) => { match o.mode { lib::Mode::A => {} } }, lib::Deep::None => {} }",
            "lib::Mode::B => {}",
        ),
        (
            "if let lib::Deep::Wrap(o) = ld { match o.inner.mode { lib::Mode::A => {} } }",
            "lib::Mode::B => {}",
        ),
        (
            "match d { Deep::Wrap(o) => { with { let e: Mode = o.mode } do { match e { Mode::A => {} } } }, Deep::None => {} }",
            "Mode::B => {}",
        ),
    ] {
        arms(&mut c, HEAD, body, arm);
    }
    c.close();
}

#[test]
fn established_quickfixes_and_silent_cases_hold() {
    let mut c = start();
    let legacy = "enum State { Idle, Val(u32), Pair { u32 a, u32 b } }\nenum State s\nu32 x\n";
    fixed(
        &mut c,
        &format!("{legacy}procedure main match s {{ State::Idle => {{ skip }} }}\n"),
        ARMS,
        ",\nState::Val(_0) => { skip },\nState::Pair { a, b } => { skip }\n",
    );
    let bound = format!(
        "{legacy}procedure main match s {{ State::Val(v) => {{ x += v }}, State::Pair {{ a, b }} => {{ x += a }}, State::Idle => {{ skip }} }}\n"
    );
    assert_eq!(open(&mut c, &bound), Json::Array(vec![]));
    for needle in ["x += v", "x += a"] {
        let hover = c
            .result(
                "textDocument/hover",
                at(URI, &bound, bound.find(needle).unwrap() + 5),
            )
            .encode();
        assert!(hover.contains("variable · u32"), "{needle}: {hover}");
    }
    fixed(
        &mut c,
        &format!("{HEAD}fn main() {{ match i {{ 0 => {{}} }} }}\n"),
        WILDCARD,
        ",\n_ => {}\n",
    );
    fixed(
        &mut c,
        &format!(
            "{HEAD}fn main() {{ match d {{ Deep::Wrap(o) => {{ match o.inner.a {{ 0 => {{}} }} }}, Deep::None => {{}} }} }}\n"
        ),
        WILDCARD,
        ",\n_ => {}\n",
    );
    let constant = format!(
        "{HEAD}const fn code(md: Mode) -> u32 {{ match md {{ Mode::A => 1 }} }}\nfn main() {{ out += code(Mode::A) }}\n"
    );
    assert_ne!(open(&mut c, &constant), Json::Array(vec![]));
    let offered_actions = offered(&mut c, &constant);
    let action = offered_actions
        .array()
        .unwrap()
        .iter()
        .find(|action| field(action, "title").str() == Some(ARMS))
        .unwrap_or_else(|| panic!("{offered_actions:?}"));
    let next = apply(
        &constant,
        field(field(field(action, "edit"), "changes"), URI),
    );
    assert!(next.contains("Mode::B => "), "{next}");
    assert_eq!(open(&mut c, &next), Json::Array(vec![]), "{next}");
    for (body, title) in [
        ("match i { 0 => {} }", ARMS),
        ("match t { Tagged::Off => {}, _ => {} }", ARMS),
        ("match t { Tagged::Off => {}, _ => {} }", WILDCARD),
        ("match ls.inner { lib::Mode::A => {} }", ARMS),
        ("match ls.mode { lib::Mode::A => {} }", WILDCARD),
        (
            "match d { Deep::Wrap(o) => { match o.inner { Mode::A => {} } }, Deep::None => {} }",
            ARMS,
        ),
        (
            "match t { Tagged::On(v) => { match v { 0 => {} } }, Tagged::Off => {} }",
            ARMS,
        ),
    ] {
        silent(&mut c, HEAD, body, title);
    }
    let unnameable = "edition \"2027\"\nimport \"mida.rc\" as mid\nmc: mid::MCfg\n";
    c.open(
        "file:///match-quickfix-payloads/mida.rc",
        "edition \"2027\"\nimport \"lib.rc\" as leaf\nstruct MCfg { cfg: leaf::LCfg }\n",
    );
    silent(&mut c, unnameable, "match mc.cfg.mode { }", ARMS);
    c.close();
}
