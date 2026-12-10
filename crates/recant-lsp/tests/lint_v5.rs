#![doc = "Empty with, identity operation and boolean comparison cleanup actions over real LSP stdio."]
#[path = "../src/json.rs"]
mod json;
#[allow(dead_code)]
#[path = "ide/support.rs"]
mod support;

use json::{Json, number, object, string};
use support::*;

const URI: &str = "file:///lint-v5/main.rc";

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
const EMPTY_WITH: &str = "Remove empty with setup (empty-with)";
const IDENTITY: &str = "Remove identity operation (identity-op)";
const BOOL_CMP: &str = "Remove boolean literal comparison (redundant-bool-cmp)";

#[test]
fn lint_v5_quick_fixes_apply_cleanly() {
    let mut client = Client::start();
    client.initialize();
    for (text, title, kept) in [
        (
            format!("{MODERN}fn main() {{ with {{}} do {{ x += y }} }}\n"),
            EMPTY_WITH,
            "fn main() { x += y }",
        ),
        (
            format!("{MODERN}fn main() {{ x += 1; with {{ }} do {{ x += 2; x += 3 }}; x += 4 }}\n"),
            EMPTY_WITH,
            "{ x += 1; x += 2; x += 3; x += 4 }",
        ),
        (
            format!(
                "{MODERN}fn main() {{\n  with {{}} do {{\n    x += 1\n    // keep\n    x += y\n  }}\n}}\n"
            ),
            EMPTY_WITH,
            "{\n  x += 1\n  // keep\n  x += y\n}",
        ),
        (
            format!("{MODERN}fn main() {{ x += 1; with {{}} do {{}}; x += 2 }}\n"),
            EMPTY_WITH,
            "{ x += 1; x += 2 }",
        ),
        (
            format!("{MODERN}fn main() {{ x += y + 0 }}\n"),
            IDENTITY,
            "x += y }",
        ),
        (
            format!("{MODERN}fn main() {{ x += 1 * (y - 1) }}\n"),
            IDENTITY,
            "x += (y - 1) }",
        ),
        (
            format!("{MODERN}fn main() {{ x += y - (0x0) + y }}\n"),
            IDENTITY,
            "x += y + y }",
        ),
        (
            "x y\nprocedure main\n  x += y / 1 * y\n".to_owned(),
            IDENTITY,
            "x += y * y\n",
        ),
        (
            format!("{MODERN}const fn f(n: u32) -> u32 {{ 0 ^ n }}\nfn main() {{ x += f(1) }}\n"),
            IDENTITY,
            "-> u32 { n }",
        ),
        (
            format!(
                "{MODERN}const fn f(n: u32) -> u32 {{ let b = n > 1; if b == true {{ 1 }} else {{ 0 }} }}\nfn main() {{ x += f(1) }}\n"
            ),
            BOOL_CMP,
            "if b { 1 }",
        ),
        (
            format!(
                "{MODERN}const fn f(n: u32) -> u32 {{ if false == (n > 1 && n < 9) {{ 1 }} else {{ 0 }} }}\nfn main() {{ x += f(1) }}\n"
            ),
            BOOL_CMP,
            "if !(n > 1 && n < 9) { 1 }",
        ),
        (
            format!(
                "{MODERN}const fn f(n: u32) -> u32 {{ let b = n > 1; if b != true {{ 1 }} else {{ 0 }} }}\nfn main() {{ x += f(1) }}\n"
            ),
            BOOL_CMP,
            "if !b { 1 }",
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
fn lint_v5_unsafe_candidates_are_not_offered() {
    let mut client = Client::start();
    client.initialize();
    for text in [
        format!("{MODERN}fn main() {{ if y == y {{ x += 1 }} }}\n"),
        format!("{MODERN}fn main() {{ if y < y {{ x += 1 }} }}\n"),
        format!(
            "{MODERN}const fn f(n: u32) -> u32 {{ if n != n {{ 1 }} else {{ 0 }} }}\nfn main() {{ x += f(1) }}\n"
        ),
        format!("{MODERN}fn main() {{ with {{ // why\n }} do {{ x += 1 }} }}\n"),
        format!("{MODERN}fn main() {{ with {{}} do {{ // why\n }} }}\n"),
        format!("{MODERN}fn main() {{ with {{ let t: u32 = y }} do {{ x += t }} }}\n"),
        format!("{MODERN}fn main() {{ x += y + // keep\n 0 }}\n"),
        format!("{MODERN}fn main() {{ x += 0 - y }}\n"),
        format!("{MODERN}fn main() {{ x += 1 / (y + 1) }}\n"),
        format!("{MODERN}fn main() {{ x += y * 0 }}\n"),
        format!("{MODERN}fn main() {{ x += y & 0 }}\n"),
        format!(
            "{MODERN}const fn f(n: u32) -> u32 {{ let b = n > 1; if b == // keep\n true {{ 1 }} else {{ 0 }} }}\nfn main() {{ x += f(1) }}\n"
        ),
        format!(
            "{MODERN}const fn f(n: u32) -> u32 {{ if true == true {{ n }} else {{ 0 }} }}\nfn main() {{ x += f(1) }}\n"
        ),
        "edition \"2027\"\ntrue: u32\nx: u32\ny: u32\nfn main() { if x == true { y += 1 } }\n"
            .to_owned(),
        format!("{MODERN}fn main()\n  requires y + 0 == y\n{{ x += y }}\n"),
    ] {
        let found = titles(&mut client, &text);
        assert!(
            !found.iter().any(|t| t.contains("empty-with")
                || t.contains("identity-op")
                || t.contains("redundant-bool-cmp")
                || t.contains("self-comparison")),
            "{text}: {found:?}"
        );
    }
    client.close();
}
