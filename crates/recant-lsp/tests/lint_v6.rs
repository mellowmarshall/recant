#![doc = "Idempotent operation, boolean logic and no-op const assignment cleanup actions over real LSP stdio."]
#[path = "../src/json.rs"]
mod json;
#[allow(dead_code)]
#[path = "ide/support.rs"]
mod support;

use json::{Json, number, object, string};
use support::*;

const URI: &str = "file:///lint-v6/main.rc";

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

fn titles(client: &mut Client, text: &str) -> Vec<String> {
    client.open(URI, text);
    clean(client);
    actions(client, text, None)
        .iter()
        .filter_map(|a| field(a, "title").str().map(str::to_owned))
        .collect()
}

const MODERN: &str = "edition \"2027\"\nx: u32\ny: u32\n";
const IDEMPOTENT: &str = "Remove idempotent operation (idempotent-op)";
const LOGIC: &str = "Simplify boolean logic (redundant-bool-logic)";
const ASSIGN: &str = "Remove no-op const assignment (noop-const-assign)";

fn constant(body: &str) -> String {
    format!("{MODERN}const fn f(n: u32) -> u32 {{ {body} }}\nfn main() {{ x += f(1) }}\n")
}

#[test]
fn lint_v6_quick_fixes_apply_cleanly() {
    let mut client = Client::start();
    client.initialize();
    for (text, title, kept) in [
        (
            format!("{MODERN}fn main() {{ x += y & y }}\n"),
            IDEMPOTENT,
            "{ x += y }",
        ),
        (
            format!("{MODERN}fn main() {{ x += (y) | y }}\n"),
            IDEMPOTENT,
            "{ x += (y) }",
        ),
        (
            format!("{MODERN}fn main() {{ x += 5 & y & y }}\n"),
            IDEMPOTENT,
            "{ x += 5 & y }",
        ),
        (
            "x y\nprocedure main\n  x += y | y\n".to_owned(),
            IDEMPOTENT,
            "  x += y\n",
        ),
        (constant("n & n"), IDEMPOTENT, "-> u32 { n }"),
        (
            format!("{MODERN}fn main() {{ if (y < 10) && 1 {{ x += 1 }} }}\n"),
            LOGIC,
            "if (y < 10) { x += 1 }",
        ),
        (
            format!("{MODERN}fn main() {{ if 0 || (y == 3) {{ x += 1 }} }}\n"),
            LOGIC,
            "if (y == 3) { x += 1 }",
        ),
        (
            constant("let a = n > 1; if false || (!a) { 1 } else { 0 }"),
            LOGIC,
            "if (!a) { 1 }",
        ),
        (
            constant("let a = n > 1; let b = n < 9; if a && true && b { 1 } else { 0 }"),
            LOGIC,
            "if a && b { 1 }",
        ),
        (
            constant("let mut a = n; a += 0; a"),
            ASSIGN,
            "{ let mut a = n; a }",
        ),
        (
            format!(
                "{MODERN}const fn f(n: u32) -> u32 {{\n  let mut a = n\n  a = a // keep\n  a += 1\n  a\n}}\nfn main() {{ x += f(1) }}\n"
            ),
            ASSIGN,
            "{\n  let mut a = n\n  // keep\n  a += 1\n",
        ),
    ] {
        for only in [None, Some(&["refactor.rewrite"][..])] {
            client.open(URI, &text);
            clean(&mut client);
            let found = actions(&mut client, &text, only);
            assert_eq!(titled(&found, title).len(), 1, "{text}: {found:?}");
        }
        client.open(URI, &text);
        clean(&mut client);
        let found = actions(&mut client, &text, None);
        let next = apply_action(&mut client, &text, titled(&found, title)[0]);
        assert!(next.contains(kept), "{next}");
        assert!(
            titled(&actions(&mut client, &next, None), title).is_empty(),
            "{next}"
        );
    }
    client.close();
}

#[test]
fn lint_v6_unsafe_candidates_are_not_offered() {
    let mut client = Client::start();
    client.initialize();
    for text in [
        format!("{MODERN}fn main() {{ x += y - y }}\n"),
        format!("{MODERN}fn main() {{ x += y ^ y ^ 1 }}\n"),
        format!("{MODERN}fn main() {{ x += 1 - y - y }}\n"),
        format!("{MODERN}fn main() {{ x += y & // keep\n y }}\n"),
        format!("{MODERN}fn main() {{ x += y & (y + 1) }}\n"),
        format!("{MODERN}fn main() {{ if (y < 10) && // keep\n 1 {{ x += 1 }} }}\n"),
        "x y\nprocedure main\n  if y && 1 then x += 1 fi x == 1\n".to_owned(),
        "x y\nprocedure main\n  if 5 && 1 then x += 1 fi x == 1\n".to_owned(),
        constant("let a = n > 1; if a && true { 1 } else { 0 }"),
        constant("let mut a = n; a += // keep\n 0; a"),
        constant("let mut a = n; a %= 1; a"),
        constant("let mut a = n; a += 0 as u32; a"),
        constant("let mut b = [n, 0]; b[0] += 0; b[0]"),
        format!("{MODERN}fn main()\n  requires (y & y) == y\n{{ x += y }}\n"),
    ] {
        let found = titles(&mut client, &text);
        assert!(
            !found.iter().any(|t| t.contains("idempotent-op")
                || t.contains("self-cancel")
                || t.contains("redundant-bool-logic")
                || t.contains("noop-const-assign")),
            "{text}: {found:?}"
        );
    }
    client.close();
}
