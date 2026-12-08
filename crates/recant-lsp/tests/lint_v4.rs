#![doc = "Match guard, assert, double negation and zero shift cleanup actions over real LSP stdio."]
#[path = "../src/json.rs"]
mod json;
#[allow(dead_code)]
#[path = "ide/support.rs"]
mod support;

use json::{Json, number, object, string};
use support::*;

const URI: &str = "file:///lint-v4/main.rc";

fn clean(client: &mut Client) {
    client.result("textDocument/documentSymbol", doc(URI));
    assert_eq!(
        client.diagnostics.get(URI),
        Some(&Json::Array(vec![])),
        "{:?}",
        client.diagnostics
    );
}

fn actions(client: &mut Client, text: &str, only: Option<&[&str]>) -> Vec<Json> {
    let mut params = doc(URI);
    put(
        &mut params,
        "range",
        object([
            ("start", position(text, 0)),
            ("end", position(text, text.len())),
        ]),
    );
    let mut context = object([("diagnostics", Json::Array(vec![]))]);
    if let Some(only) = only {
        put(
            &mut context,
            "only",
            Json::Array(only.iter().map(|s| string(*s)).collect()),
        );
    }
    put(&mut params, "context", context);
    client
        .result("textDocument/codeAction", params)
        .array()
        .unwrap()
        .to_vec()
}

fn titled<'a>(found: &'a [Json], title: &str) -> Vec<&'a Json> {
    found
        .iter()
        .filter(|a| field(a, "title").str().is_some_and(|t| t.contains(title)))
        .collect()
}

fn apply_action(client: &mut Client, text: &str, action: &Json) -> String {
    assert_eq!(field(action, "kind").str(), Some("refactor.rewrite"));
    let next = apply(text, field(field(field(action, "edit"), "changes"), URI));
    assert_ne!(next, text);
    client.send(object([
        ("jsonrpc", string("2.0")),
        ("method", string("textDocument/didChange")),
        (
            "params",
            object([
                (
                    "textDocument",
                    object([("uri", string(URI)), ("version", number(2))]),
                ),
                (
                    "contentChanges",
                    Json::Array(vec![object([("text", string(&next))])]),
                ),
            ]),
        ),
    ]));
    clean(client);
    next
}

fn offered(client: &mut Client, text: &str, title: &str) -> Vec<Json> {
    client.open(URI, text);
    clean(client);
    titled(&actions(client, text, None), title)
        .into_iter()
        .cloned()
        .collect()
}

fn titles(client: &mut Client, text: &str) -> Vec<String> {
    client.open(URI, text);
    clean(client);
    actions(client, text, None)
        .iter()
        .filter_map(|a| field(a, "title").str().map(str::to_owned))
        .collect()
}

const MODERN: &str = "edition \"2027\"\nx: u32\ny: u32\n";

#[test]
fn lint_v4_quick_fixes_apply_cleanly() {
    let mut client = Client::start();
    client.initialize();
    for (text, title, kept) in [
        (
            format!(
                "{MODERN}fn main() {{ match y {{ 1 if 1 => {{ x += 1 }}, _ => {{ x += 2 }} }} }}\n"
            ),
            "Remove always-true guard (redundant-match-guard)",
            "match y { 1 => { x += 1 }",
        ),
        (
            format!(
                "{MODERN}const fn f(n: u32) -> u32 {{ match n {{ 1 if (true) => {{ n }}, _ => {{ 0 }} }} }}\nfn main() {{ x += f(1) }}\n"
            ),
            "Remove always-true guard (redundant-match-guard)",
            "match n { 1 => { n }",
        ),
        (
            format!("{MODERN}fn main() {{ x += 1; assert 1; x += 2 }}\n"),
            "Remove always-true assert (redundant-assert)",
            "{ x += 1; x += 2 }",
        ),
        (
            "x y\nprocedure main\n  assert (1)\n".to_owned(),
            "Remove always-true assert (redundant-assert)",
            "  skip\n",
        ),
        (
            format!("{MODERN}fn main() {{ x += ~~y }}\n"),
            "Remove double negation (double-negation)",
            "x += y }",
        ),
        (
            format!("{MODERN}fn main() {{ if !!(y == 1) {{ x += 1 }} }}\n"),
            "Remove double negation (double-negation)",
            "if (y == 1) {",
        ),
        (
            format!("{MODERN}fn main() {{ x += ~~~~y }}\n"),
            "Remove double negation (double-negation)",
            "x += y }",
        ),
        (
            "x y\nprocedure main\n  x ^= ~~!!y\n".to_owned(),
            "Remove double negation (double-negation)",
            "x ^= !!y\n",
        ),
        (
            "x y\nprocedure main\n  x ^= ~(~(!(!y)))\n".to_owned(),
            "Remove double negation (double-negation)",
            "x ^= !(!y)\n",
        ),
        (
            format!("{MODERN}fn main() {{ x += y << 0 << 2 }}\n"),
            "Remove shift by zero (zero-shift)",
            "x += y << 2 }",
        ),
        (
            format!("{MODERN}fn main() {{ x += y >> (0x0) }}\n"),
            "Remove shift by zero (zero-shift)",
            "x += y }",
        ),
    ] {
        for only in [None, Some(&["refactor.rewrite"][..])] {
            client.open(URI, &text);
            clean(&mut client);
            let found = actions(&mut client, &text, only);
            assert_eq!(titled(&found, title).len(), 1, "{text}: {found:?}");
        }
        let found = offered(&mut client, &text, title);
        let next = apply_action(&mut client, &text, &found[0]);
        assert!(next.contains(kept), "{next}");
        assert!(
            titled(&actions(&mut client, &next, None), title).is_empty(),
            "{next}"
        );
    }
    client.close();
}

#[test]
fn lint_v4_unsafe_candidates_are_not_offered() {
    let mut client = Client::start();
    client.initialize();
    for text in [
        format!(
            "{MODERN}fn main() {{ match y {{ 1 if 0 => {{ x += 1 }}, _ => {{ x += 2 }} }} }}\n"
        ),
        format!(
            "{MODERN}const fn f(n: u32) -> u32 {{ match n {{ 1 if false => {{ n }}, _ => {{ 0 }} }} }}\nfn main() {{ x += f(1) }}\n"
        ),
        "x y\nprocedure main\n  x += !!y\n".to_owned(),
        format!("{MODERN}fn main() {{ assert x == 0; x += 1 }}\n"),
        "edition \"2027\"\nconst assert true\nx: u32\nfn main() { x += 1 }\n".to_owned(),
        format!("{MODERN}fn main() {{ x += y << 1 }}\n"),
        format!("{MODERN}fn main() {{ x += y << // keep\n 0 }}\n"),
    ] {
        let found = titles(&mut client, &text);
        assert!(
            !found.iter().any(|t| t.contains("guard")
                || t.contains("assert")
                || t.contains("negation")
                || t.contains("zero-shift")),
            "{text}: {found:?}"
        );
    }
    client.close();
}
