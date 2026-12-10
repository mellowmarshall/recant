#![doc = "Inversion of if let chains through the compiled stdio server."]
#[path = "../src/json.rs"]
mod json;
#[allow(dead_code)]
#[path = "ide/support.rs"]
mod support;
use json::{Json, object, string};
use support::*;

const URI: &str = "file:///invert-if-let/main.rc";
const INVERT: &str = "Invert reversible statement";
const INVERT_MANY: &str = "Invert selected reversible statements";
const WRAP: &str = "Wrap in with auto-uncompute block";

const BUSY: &str = "if let Mode::Busy = md { g += 1 }";
const CHAIN: &str = "if let Mode::Busy = md { g += 1 } else if let Mode::Add(w) = md { g += w; h += 1 } else { h -= 2 }";
const CHAIN_INVERTED: &str = "if let Mode::Busy = md { g -= 1 } else if let Mode::Add(w) = md { h -= 1; g -= w } else { h += 2 }";

fn source(body: &str) -> String {
    format!(
        "edition \"2027\"\n\nenum Mode {{ Idle, Busy, Add(u32), Pair {{ a: u32, b: u32 }} }}\ng: u32\nh: u32\narr: [u32; 4]\nmd: Mode\nk: u32\n\nfn helper(a: &mut u32, b: &u32) {{ a += b }}\n\nfn main() {{\n  {body}\n}}\n"
    )
}

fn open(c: &mut Client, text: &str) {
    c.open(URI, text);
    c.result("textDocument/documentSymbol", doc(URI));
    assert_eq!(c.diagnostics.get(URI), Some(&Json::Array(vec![])), "{text}");
}

fn actions(c: &mut Client, text: &str, range: (usize, usize), only: Option<&[&str]>) -> Json {
    let mut params = doc(URI);
    put(
        &mut params,
        "range",
        object([
            ("start", position(text, range.0)),
            ("end", position(text, range.1)),
        ]),
    );
    let mut context = object([("diagnostics", Json::Array(vec![]))]);
    if let Some(only) = only {
        put(
            &mut context,
            "only",
            Json::Array(only.iter().map(|kind| string(*kind)).collect()),
        );
    }
    put(&mut params, "context", context);
    c.result("textDocument/codeAction", params)
}

fn pick(actions: &Json, title: &str) -> Option<Json> {
    actions
        .array()
        .unwrap()
        .iter()
        .find(|action| field(action, "title").str() == Some(title))
        .cloned()
}

fn cursor(text: &str, needle: &str) -> (usize, usize) {
    let at = text.find(needle).unwrap() + 1;
    (at, at)
}

fn selection(text: &str, needle: &str) -> (usize, usize) {
    let at = text.find(needle).unwrap();
    (at, at + needle.len())
}

fn step(c: &mut Client, text: &str, range: (usize, usize), title: &str) -> String {
    open(c, text);
    let offered = actions(c, text, range, None);
    let action = pick(&offered, title).unwrap_or_else(|| panic!("{title}: {text}: {offered:?}"));
    assert_eq!(field(&action, "kind").str(), Some("refactor.rewrite"));
    let next = apply(text, field(field(field(&action, "edit"), "changes"), URI));
    assert_ne!(next, text);
    recant_syntax::parse_checked(&next).unwrap();
    open(c, &next);
    next
}

fn refused(c: &mut Client, text: &str, range: (usize, usize), only: Option<&[&str]>, title: &str) {
    let offered = actions(c, text, range, only);
    assert!(
        pick(&offered, title).is_none(),
        "{title}: {text}: {offered:?}"
    );
}

fn inverts(c: &mut Client, from: &str, to: &str) {
    let (text, want) = (source(from), source(to));
    assert_eq!(step(c, &text, cursor(&text, from), INVERT), want, "{from}");
    assert_eq!(
        step(c, &text, selection(&text, from), INVERT),
        want,
        "{from}"
    );
    assert_eq!(step(c, &want, cursor(&want, to), INVERT), text, "{to}");
    assert_eq!(step(c, &want, selection(&want, to), INVERT), text, "{to}");
}

fn part(c: &mut Client, whole: &str, from: &str, to: &str) {
    let text = source(whole);
    let want = text.replacen(from, to, 1);
    assert_eq!(step(c, &text, cursor(&text, from), INVERT), want, "{from}");
    assert_eq!(
        step(c, &text, selection(&text, from), INVERT),
        want,
        "{from}"
    );
    assert_eq!(step(c, &want, cursor(&want, to), INVERT), text, "{to}");
    assert_eq!(step(c, &want, selection(&want, to), INVERT), text, "{to}");
}

#[test]
fn single_branch_if_let_inverts_and_roundtrips_over_stdio() {
    let mut c = Client::start();
    c.initialize();
    for (from, to) in [
        (BUSY, "if let Mode::Busy = md { g -= 1 }"),
        (
            "if let Mode::Idle = md { g += h; g rotl= 3; cant helper(&mut g, &h) }",
            "if let Mode::Idle = md { recant helper(&mut g, &h); g rotr= 3; g -= h }",
        ),
        (
            "if let Mode::Add(w) = md { g += w }",
            "if let Mode::Add(w) = md { g -= w }",
        ),
        (
            "if let Mode::Add(w) = md {\n    g += w\n    h rotr= 5\n    cant helper(&mut g, &w)\n  }",
            "if let Mode::Add(w) = md {\n    recant helper(&mut g, &w)\n    h rotl= 5\n    g -= w\n  }",
        ),
        (
            "if let Mode::Pair { a, b } = md { g += a }",
            "if let Mode::Pair { a, b } = md { g -= a }",
        ),
        (
            "if let Mode::Pair { a, b } = md { g += a; h -= b; g ^= 1 }",
            "if let Mode::Pair { a, b } = md { g ^= 1; h += b; g -= a }",
        ),
    ] {
        inverts(&mut c, from, to);
    }
    c.close();
}

#[test]
fn if_let_else_inverts_both_branches_and_roundtrips_over_stdio() {
    let mut c = Client::start();
    c.initialize();
    for (from, to) in [
        (
            "if let Mode::Busy = md { g += 1 } else { g -= 2; h += 1 }",
            "if let Mode::Busy = md { g -= 1 } else { h -= 1; g += 2 }",
        ),
        (
            "if let Mode::Add(w) = md {\n    g += w\n    h += 1\n  } else {\n    g rotl= 2\n    h -= 3\n  }",
            "if let Mode::Add(w) = md {\n    h -= 1\n    g -= w\n  } else {\n    h += 3\n    g rotr= 2\n  }",
        ),
        (
            "if let Mode::Busy = md {} else { g += 1; h += 2 }",
            "if let Mode::Busy = md {} else { h -= 2; g -= 1 }",
        ),
        (
            "if let Mode::Busy = md { g += 1; h += 2 } else {}",
            "if let Mode::Busy = md { h -= 2; g -= 1 } else {}",
        ),
    ] {
        inverts(&mut c, from, to);
    }
    c.close();
}

#[test]
fn if_let_chains_invert_every_branch_and_roundtrip_over_stdio() {
    let mut c = Client::start();
    c.initialize();
    inverts(&mut c, CHAIN, CHAIN_INVERTED);
    inverts(
        &mut c,
        "if let Mode::Busy = md {\n    g += 1\n  } else if let Mode::Pair { a, b } = md {\n    g += a\n    h += b\n  } else if let Mode::Add(w) = md {\n    g -= w\n  } else {\n    h -= 2\n  }",
        "if let Mode::Busy = md {\n    g -= 1\n  } else if let Mode::Pair { a, b } = md {\n    h -= b\n    g -= a\n  } else if let Mode::Add(w) = md {\n    g += w\n  } else {\n    h += 2\n  }",
    );
    part(
        &mut c,
        CHAIN,
        "if let Mode::Add(w) = md { g += w; h += 1 } else { h -= 2 }",
        "if let Mode::Add(w) = md { h -= 1; g -= w } else { h += 2 }",
    );
    let text = source(CHAIN);
    let head = text.find(CHAIN).unwrap();
    for offset in [
        head,
        head + CHAIN.find("= md").unwrap(),
        head + CHAIN.find("else if").unwrap() + 2,
    ] {
        assert_eq!(
            step(&mut c, &text, (offset, offset), INVERT),
            source(CHAIN_INVERTED)
        );
    }
    c.close();
}

#[test]
fn mixed_if_and_if_let_chains_invert_and_roundtrip_over_stdio() {
    let mut c = Client::start();
    c.initialize();
    for (from, to) in [
        (
            "if let Mode::Busy = md { g += 1 } else if h == 0 { g += 2; arr[0] += 1 } else { g -= 3 }",
            "if let Mode::Busy = md { g -= 1 } else if h == 0 { arr[0] -= 1; g -= 2 } else { g += 3 }",
        ),
        (
            "if h == 0 { g += 1 } else if let Mode::Busy = md { g += 2; arr[0] += 1 } else { g -= 3 }",
            "if h == 0 { g -= 1 } else if let Mode::Busy = md { arr[0] -= 1; g -= 2 } else { g += 3 }",
        ),
        (
            "if h == 0 { g += 1 } else if let Mode::Add(w) = md { g += w; arr[0] += 1 } else { g -= 3 } fi g == 1",
            "if g == 1 { g -= 1 } else if let Mode::Add(w) = md { arr[0] -= 1; g -= w } else { g += 3 } fi h == 0",
        ),
        (
            "if h == 0 { g += 1 } else if let Mode::Busy = md { g += 2 } else if h == 1 { g += 3 } else { g -= 4 }",
            "if h == 0 { g -= 1 } else if let Mode::Busy = md { g -= 2 } else if h == 1 { g -= 3 } else { g += 4 }",
        ),
    ] {
        inverts(&mut c, from, to);
    }
    part(
        &mut c,
        "if h == 0 { g += 1 } else if let Mode::Busy = md { g += 2 } else { g -= 3 } fi g == 1",
        "if let Mode::Busy = md { g += 2 } else { g -= 3 }",
        "if let Mode::Busy = md { g -= 2 } else { g += 3 }",
    );
    c.close();
}

#[test]
fn nested_if_let_inverts_with_and_inside_its_enclosing_statement_over_stdio() {
    let mut c = Client::start();
    c.initialize();
    for (from, to, inner, inverse) in [
        (
            "for i in 0..4 { if let Mode::Busy = md { arr[i] += 1 } }",
            "for i in (0..4).rev() { if let Mode::Busy = md { arr[i] -= 1 } }",
            "if let Mode::Busy = md { arr[i] += 1 }",
            "if let Mode::Busy = md { arr[i] -= 1 }",
        ),
        (
            "local t: u32 = 1 { if let Mode::Busy = md { g += t } else { h += t } } delocal t = 1",
            "local t: u32 = 1 { if let Mode::Busy = md { g -= t } else { h -= t } } delocal t = 1",
            "if let Mode::Busy = md { g += t } else { h += t }",
            "if let Mode::Busy = md { g -= t } else { h -= t }",
        ),
        (
            "with { let w: u32 = h } { if let Mode::Add(n) = md { g += w; g += n } }",
            "with { let w: u32 = h } { if let Mode::Add(n) = md { g -= n; g -= w } }",
            "if let Mode::Add(n) = md { g += w; g += n }",
            "if let Mode::Add(n) = md { g -= n; g -= w }",
        ),
        (
            "from g == 0 { if let Mode::Busy = md { g += 1 } } loop { h += 1 } until g == 4",
            "from g == 4 { if let Mode::Busy = md { g -= 1 } } loop { h -= 1 } until g == 0",
            BUSY,
            "if let Mode::Busy = md { g -= 1 }",
        ),
        (
            "match h { 0 => { if let Mode::Busy = md { g += 1 } }, _ => { g -= 1 } }",
            "match h { 0 => { if let Mode::Busy = md { g -= 1 } }, _ => { g += 1 } }",
            BUSY,
            "if let Mode::Busy = md { g -= 1 }",
        ),
        (
            "if let Mode::Add(n) = md {\n    for i in 0..4 { arr[i] += n }\n    match h { 0 => { g += 1 }, _ => { g -= n } }\n  }",
            "if let Mode::Add(n) = md {\n    match h { 0 => { g -= 1 }, _ => { g += n } }\n    for i in (0..4).rev() { arr[i] -= n }\n  }",
            "for i in 0..4 { arr[i] += n }",
            "for i in (0..4).rev() { arr[i] -= n }",
        ),
    ] {
        inverts(&mut c, from, to);
        part(&mut c, from, inner, inverse);
    }
    c.close();
}

#[test]
fn selections_holding_if_let_invert_in_reverse_order_and_roundtrip_over_stdio() {
    let mut c = Client::start();
    c.initialize();
    let from = "g += h\n  if let Mode::Busy = md { g += 1; h += 2 } else { g -= 3 }\n  if let Mode::Idle = md { g ^= 1 }\n  h rotl= 3";
    let to = "h rotr= 3\n  if let Mode::Idle = md { g ^= 1 }\n  if let Mode::Busy = md { h -= 2; g -= 1 } else { g += 3 }\n  g -= h";
    let (text, want) = (source(from), source(to));
    assert_eq!(
        step(&mut c, &text, selection(&text, from), INVERT_MANY),
        want
    );
    assert_eq!(step(&mut c, &want, selection(&want, to), INVERT_MANY), text);
    let from = "if let Mode::Idle = md { g ^= 1 }\n  if let Mode::Add(w) = md { g ^= w } else {}";
    let to = "if let Mode::Add(w) = md { g ^= w } else {}\n  if let Mode::Idle = md { g ^= 1 }";
    let (text, want) = (source(from), source(to));
    assert_eq!(
        step(&mut c, &text, selection(&text, from), INVERT_MANY),
        want
    );
    assert_eq!(step(&mut c, &want, selection(&want, to), INVERT_MANY), text);
    let from = "g += w; if let Mode::Busy = md { h += w }; h ^= 1";
    let to = "h ^= 1; if let Mode::Busy = md { h -= w }; g -= w";
    let wrap = |body: &str| source(&format!("with {{ let w: u32 = arr[0] }} {{ {body} }}"));
    let (text, want) = (wrap(from), wrap(to));
    assert_eq!(
        step(&mut c, &text, selection(&text, from), INVERT_MANY),
        want
    );
    assert_eq!(step(&mut c, &want, selection(&want, to), INVERT_MANY), text);
    c.close();
}

#[test]
fn if_let_inversion_refuses_a_no_op_over_stdio() {
    let mut c = Client::start();
    c.initialize();
    for stmt in [
        "if let Mode::Busy = md { g ^= 1 }",
        "if let Mode::Busy = md {}",
        "if let Mode::Busy = md {} else {}",
        "if let Mode::Add(w) = md { g ^= w } else { g <=> h }",
        "if let Mode::Busy = md { g ^= 1 } else if let Mode::Idle = md {} else { h ^= 1 }",
    ] {
        let text = source(stmt);
        open(&mut c, &text);
        refused(&mut c, &text, cursor(&text, stmt), None, INVERT);
        refused(&mut c, &text, selection(&text, stmt), None, INVERT);
        refused(&mut c, &text, selection(&text, stmt), None, INVERT_MANY);
    }
    c.close();
}

#[test]
fn if_let_inversion_refuses_irreversible_branches_over_stdio() {
    let mut c = Client::start();
    c.initialize();
    for shape in [
        "if let Mode::Busy = md { arr[1] += 1; LOSSY }",
        "if let Mode::Busy = md { arr[1] += 1 } else { LOSSY }",
        "if let Mode::Busy = md { arr[1] += 1 } else if let Mode::Idle = md { LOSSY } else { arr[1] -= 1 }",
        "if let Mode::Busy = md { arr[1] += 1 } else if k == 0 { arr[1] += 2; LOSSY }",
        "if k == 0 { arr[1] += 1 } else if let Mode::Busy = md { LOSSY }",
    ] {
        for (lossy, clean) in [
            ("burn g", true),
            ("park h; wake h", true),
            ("park h", false),
            ("wake h", false),
        ] {
            let stmt = shape.replacen("LOSSY", lossy, 1);
            let both = format!("arr[0] += 1\n  {stmt}");
            let text = source(&both);
            if clean {
                open(&mut c, &text);
            } else {
                c.open(URI, &text);
                c.result("textDocument/documentSymbol", doc(URI));
            }
            refused(&mut c, &text, cursor(&text, &stmt), None, INVERT);
            refused(&mut c, &text, selection(&text, &stmt), None, INVERT);
            refused(&mut c, &text, selection(&text, &stmt), None, WRAP);
            refused(&mut c, &text, selection(&text, &both), None, INVERT_MANY);
            refused(&mut c, &text, selection(&text, &both), None, WRAP);
            let sound = text.replacen(lossy, "arr[3] += 1", 1);
            open(&mut c, &sound);
            let offered = actions(&mut c, &sound, cursor(&sound, "if "), None);
            assert!(pick(&offered, INVERT).is_some(), "{sound}: {offered:?}");
        }
    }
    c.close();
}

#[test]
fn if_let_inversion_refuses_a_let_binding_in_any_branch_over_stdio() {
    let mut c = Client::start();
    c.initialize();
    for shape in [
        "if let Mode::Busy = md { LET }",
        "if let Mode::Busy = md { g += 1 } else { LET }",
        "if let Mode::Busy = md { g += 1 } else if let Mode::Idle = md { LET } else { g -= 1 }",
    ] {
        let stmt = shape.replacen("LET", "with { let w: u32 = h } { g += w }", 1);
        let text = source(&stmt);
        open(&mut c, &text);
        refused(&mut c, &text, cursor(&text, "let w"), None, INVERT);
        refused(
            &mut c,
            &text,
            selection(&text, "let w: u32 = h"),
            None,
            INVERT,
        );
        let bare = shape.replacen("LET", "let w: u32 = h", 1);
        let both = format!("arr[0] += 1\n  {bare}");
        let text = source(&both);
        c.open(URI, &text);
        c.result("textDocument/documentSymbol", doc(URI));
        refused(&mut c, &text, cursor(&text, &bare), None, INVERT);
        refused(&mut c, &text, selection(&text, &bare), None, INVERT);
        refused(&mut c, &text, selection(&text, &both), None, INVERT_MANY);
    }
    c.close();
}

#[test]
fn if_let_inversion_honours_code_action_kind_filters_over_stdio() {
    let mut c = Client::start();
    c.initialize();
    let both = format!("{CHAIN}\n  {BUSY}");
    let text = source(&both);
    open(&mut c, &text);
    for only in [["quickfix"], ["refactor.extract"]] {
        refused(&mut c, &text, cursor(&text, CHAIN), Some(&only), INVERT);
        refused(&mut c, &text, selection(&text, CHAIN), Some(&only), INVERT);
        refused(
            &mut c,
            &text,
            selection(&text, &both),
            Some(&only),
            INVERT_MANY,
        );
        refused(&mut c, &text, selection(&text, &both), Some(&only), WRAP);
    }
    for only in [["refactor"], ["refactor.rewrite"]] {
        for (range, title) in [
            (cursor(&text, CHAIN), INVERT),
            (selection(&text, CHAIN), INVERT),
            (selection(&text, &both), INVERT_MANY),
        ] {
            let offered = actions(&mut c, &text, range, Some(&only));
            let action = pick(&offered, title).unwrap_or_else(|| panic!("{title}: {offered:?}"));
            assert_eq!(field(&action, "kind").str(), Some("refactor.rewrite"));
        }
    }
    c.close();
}
