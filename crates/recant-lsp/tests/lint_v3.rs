#![doc = "Self-swap, double-swap, unused const let and empty else cleanup actions over real LSP stdio."]
#[path = "../src/json.rs"]
mod json;
#[allow(dead_code)]
#[path = "ide/support.rs"]
mod support;

use json::{Json, number, object, string};
use support::*;

const URI: &str = "file:///lint-v3/main.rc";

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

const MODERN: &str = "edition \"2027\"\nstruct P { x: u32, y: u32 }\np: P\nx: u32\ny: u32\n";

#[test]
fn remove_cancelling_swap_pairs() {
    let mut client = Client::start();
    client.initialize();
    for text in [
        format!("{MODERN}fn main() {{ x <=> y; x <=> y }}\n"),
        format!("{MODERN}fn main() {{\n  x += 1\n  x <=> y\n  y <=> x\n}}\n"),
        format!("{MODERN}fn main() {{ p.x <=> y; y <=> p.x; x += 1 }}\n"),
        "x y\nprocedure main\n  x <=> y; y <=> x\n".to_owned(),
    ] {
        for only in [None, Some(&["refactor.rewrite"][..])] {
            client.open(URI, &text);
            clean(&mut client);
            let found = actions(&mut client, &text, only);
            assert_eq!(
                titled(&found, "Remove cancelling swap pair (double-swap)").len(),
                1,
                "{text}: {found:?}"
            );
        }
        let found = offered(&mut client, &text, "double-swap");
        let next = apply_action(&mut client, &text, &found[0]);
        assert!(!next.contains("<=>"), "{next}");
        assert!(titled(&actions(&mut client, &next, None), "double-swap").is_empty());
    }
    client.close();
}

#[test]
fn remove_empty_else_blocks() {
    let mut client = Client::start();
    client.initialize();
    for (text, kept) in [
        (
            format!("{MODERN}fn main() {{ if y != 0 {{ x += 1 }} else {{}} }}\n"),
            "if y != 0 { x += 1 } }",
        ),
        (
            "edition \"2027\"\nenum E { A, B }\ne: E\nx: u32\ny: u32\nfn main() { if let E::A = e { x += 1 } else if y == 2 { x += 2 } else {} }\n".to_owned(),
            "} else if y == 2 { x += 2 } }",
        ),
        (
            format!("{MODERN}const fn f(n: u32) -> u32 {{ let mut k = n; if n > 1 {{ k += 1 }} else {{}}; k }}\nfn main() {{ x += f(2) }}\n"),
            "if n > 1 { k += 1 }; k",
        ),
    ] {
        let found = offered(&mut client, &text, "Remove empty else block (empty-else)");
        assert_eq!(found.len(), 1, "{text}: {found:?}");
        let next = apply_action(&mut client, &text, &found[0]);
        assert!(next.contains(kept) && !next.contains("else {}"), "{next}");
        assert!(titled(&actions(&mut client, &next, None), "empty-else").is_empty());
    }
    client.close();
}

#[test]
fn advisory_and_unsafe_candidates_are_not_offered() {
    let mut client = Client::start();
    client.initialize();
    let arrays = "edition \"2027\"\na: [u32; 4]\ni: u32\nx: u32\ny: u32\n";
    for text in [
        format!("{arrays}fn main() {{ a[0] <=> a[0] }}\n"),
        format!("{arrays}fn main() {{ a[i] <=> a[i] }}\n"),
        format!("{arrays}fn main() {{ x <=> a[i]; a[i] <=> x }}\n"),
        format!("{arrays}fn main() {{ a[0] <=> a[1]; a[1] <=> a[0] }}\n"),
        format!("{arrays}fn main() {{ x <=> y; x += 1; y <=> x }}\n"),
        format!("{arrays}fn main() {{ if y != 0 {{ x += 1 }} else {{ // keep\n }} }}\n"),
        format!("{arrays}fn main() {{ if y != 0 {{ x += 1 }} // keep\n else {{}} }}\n"),
        format!("{arrays}fn main() {{ if y != 0 {{ x += 1 }} else {{ x += 2 }} }}\n"),
        format!(
            "{arrays}const fn f(n: u32) -> u32 {{ let k = 1; n }}\nfn main() {{ x += f(2) }}\n"
        ),
    ] {
        let found = titles(&mut client, &text);
        assert!(
            !found
                .iter()
                .any(|t| t.contains("swap") || t.contains("else") || t.contains("const-let")),
            "{text}: {found:?}"
        );
    }
    client.close();
}
