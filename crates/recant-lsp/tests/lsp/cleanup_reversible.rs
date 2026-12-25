#![doc = "Reversible cleanup actions (unused mut, redundant rotate, cancelling swaps, empty else)."]

use crate::json::{Json, object, string};
use crate::protocol::{Client, apply, doc, field, put};
use crate::queries::whole_range;

pub(crate) const URI: &str = "file:///lint-cleanup/main.rc";

pub(crate) fn clean(client: &mut Client) {
    client.result("textDocument/documentSymbol", doc(URI));
    assert_eq!(
        client.diagnostics.get(URI),
        Some(&Json::Array(vec![])),
        "{:?}",
        client.diagnostics
    );
}

pub(crate) fn actions(client: &mut Client, text: &str, only: Option<&[&str]>) -> Vec<Json> {
    let mut params = doc(URI);
    put(&mut params, "range", whole_range(text));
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

pub(crate) fn titled<'a>(found: &'a [Json], title: &str) -> Vec<&'a Json> {
    found
        .iter()
        .filter(|a| field(a, "title").str().is_some_and(|t| t.contains(title)))
        .collect()
}

pub(crate) fn apply_action(client: &mut Client, text: &str, action: &Json) -> String {
    assert_eq!(field(action, "kind").str(), Some("refactor.rewrite"));
    let next = apply(text, field(field(field(action, "edit"), "changes"), URI));
    assert_ne!(next, text);
    client.did_change(URI, 2, &next);
    clean(client);
    next
}

pub(crate) fn offered(client: &mut Client, text: &str, title: &str) -> Vec<Json> {
    client.open(URI, text);
    clean(client);
    titled(&actions(client, text, None), title)
        .into_iter()
        .cloned()
        .collect()
}

pub(crate) fn titles(client: &mut Client, text: &str) -> Vec<String> {
    client.open(URI, text);
    clean(client);
    actions(client, text, None)
        .iter()
        .filter_map(|a| field(a, "title").str().map(str::to_owned))
        .collect()
}

const HEADER: &str = "edition \"2027\"\nstruct Point { x: u32, y: u32 }\n";

#[test]
fn remove_unused_mut_in_const_fns() {
    let mut client = Client::start();
    client.initialize();
    for (body, want) in [
        ("let mut a = n; a", "let a = n; a"),
        (
            "let (mut a, b) = (n, n); a + b",
            "let (a, b) = (n, n); a + b",
        ),
        (
            "let Point { mut x, y } = Point { x: n, y: n }; x + y",
            "let Point { x, y } = Point { x: n, y: n }; x + y",
        ),
        (
            "let Point { x: mut a, .. } = Point { x: n, y: n }; a",
            "let Point { x: a, .. } = Point { x: n, y: n }; a",
        ),
    ] {
        let text = format!(
            "{HEADER}const fn f(n: u32) -> u32 {{ {body} }}\nv: u32\nfn main() {{ v += 1 }}\n"
        );
        let found = offered(&mut client, &text, "Remove unused mut");
        assert_eq!(found.len(), 1, "{body}: {found:?}");
        let next = apply_action(&mut client, &text, &found[0]);
        assert!(next.contains(want), "{next}");
        assert!(titled(&actions(&mut client, &next, None), "Remove unused mut").is_empty());
    }
    let text = format!(
        "{HEADER}v: u32\nimpl Point {{ const fn get(mut self) -> u32 {{ self.x }} }}\nfn main() {{ v += 1 }}\n"
    );
    let found = offered(&mut client, &text, "Remove unused mut");
    assert_eq!(found.len(), 1, "{found:?}");
    assert!(apply_action(&mut client, &text, &found[0]).contains("const fn get(self)"));
    client.close();
}

#[test]
fn mutated_bindings_keep_mut() {
    let mut client = Client::start();
    client.initialize();
    for body in [
        "let mut a = n; a += 1; a",
        "let mut a = n; a = 3; a",
        "let mut a = n; if n > 1 { a *= 2 } else { a = 1 }; a",
        "let mut p = Point { x: n, y: n }; p.x = 1; p.x",
        "let mut t = (n, n); t.0 = 1; t.0",
        "let mut r = [n; 2]; r[0] = 1; r[0]",
        "let mut a = n; while a < 9 { a += 1 }; a",
    ] {
        let text = format!(
            "{HEADER}const fn f(n: u32) -> u32 {{ {body} }}\nv: u32\nfn main() {{ v += 1 }}\n"
        );
        assert!(
            offered(&mut client, &text, "Remove unused mut").is_empty(),
            "{body}"
        );
    }
    let text = format!(
        "{HEADER}v: u32\nimpl Point {{ const fn bump(mut self) -> u32 {{ self.x += 1; self.x }} }}\nfn main() {{ v += 1 }}\n"
    );
    assert!(offered(&mut client, &text, "Remove unused mut").is_empty());
    client.close();
}

#[test]
fn remove_redundant_rotate_and_unused_local() {
    let mut client = Client::start();
    client.initialize();
    for (body, title) in [
        ("x += 1; x rotl= 32 as u32", "Remove redundant rotate"),
        ("x += 1; w rotl= 64", "Remove redundant rotate"),
        ("x += 1; w rotr= 128", "Remove redundant rotate"),
        (
            "local t: u32 = 0 { x += 1 } delocal t = 0",
            "Remove unused local",
        ),
        ("local p: P { x += 1 } delocal p", "Remove unused local"),
    ] {
        let text = format!(
            "edition \"2027\"\nstruct P {{ a: u32 }}\nx: u32\nw: u64\nfn main() {{ {body} }}\n"
        );
        for only in [
            None,
            Some(&[][..]),
            Some(&["refactor"][..]),
            Some(&["refactor.rewrite"][..]),
        ] {
            client.open(URI, &text);
            clean(&mut client);
            let found = actions(&mut client, &text, only);
            assert_eq!(titled(&found, title).len(), 1, "{body}: {found:?}");
        }
        client.open(URI, &text);
        clean(&mut client);
        assert!(titled(&actions(&mut client, &text, Some(&["quickfix"])), title).is_empty());
        let found = offered(&mut client, &text, title);
        let next = apply_action(&mut client, &text, &found[0]);
        assert!(next.contains("x += 1"), "{next}");
        assert!(titled(&actions(&mut client, &next, None), title).is_empty());
    }
    client.close();
}

#[test]
fn unsafe_rotate_and_local_candidates_are_not_offered() {
    let mut client = Client::start();
    client.initialize();
    for body in [
        "x += 1; w rotl= 32",
        "x += 1; w rotr= 32 as u32",
        "local t: u32 = 1 { x += 1 } delocal t = 2",
        "local t: u32 = 0 { x += t } delocal t = 0",
        "local t: u32 = a[i] { x += 1 } delocal t = a[i]",
        "local t: u32 = y / 2 { x += 1 } delocal t = y / 2",
        "local t: u32 = y { x += 1 } delocal t = y",
    ] {
        let text = format!(
            "edition \"2027\"\nx: u32\ny: u32\ni: u32\nw: u64\na: [u32; 4]\nfn main() {{ {body} }}\n"
        );
        client.open(URI, &text);
        clean(&mut client);
        let found = actions(&mut client, &text, None);
        assert!(
            titled(&found, "Remove redundant rotate").is_empty(),
            "{body}"
        );
        assert!(titled(&found, "Remove unused local").is_empty(), "{body}");
    }
    let text = "edition \"2027\"\nx: u32\nfn main() { x += 1; x rotl= 0 as u32 }\n";
    client.open(URI, text);
    clean(&mut client);
    let found = actions(&mut client, text, None);
    assert!(titled(&found, "Remove redundant rotate").is_empty());
    assert_eq!(titled(&found, "zero-update").len(), 1, "{found:?}");
    let payload = concat!(
        "edition \"2027\"\n",
        "enum Phase { Idle, Active(u64), Rec { w: u64 } }\n",
        "x: u32\n",
        "p: Phase\n",
        "fn a() { local u: u32 = 0 { u += 1; x ^= u; u -= 1 } delocal u = 0 }\n",
        "fn b() { local w: u32 = 0 { w += 1; x ^= w; w -= 1 } delocal w = 0 }\n",
        "fn bump() { if let Phase::Active(u) = p { u rotl= 32 } }\n",
        "fn main() {\n",
        "  cant bump()\n",
        "  match p {\n",
        "    Phase::Active(u) => { u rotl= 32 },\n",
        "    Phase::Rec { w } => { w rotl= 32 },\n",
        "    Phase::Idle => { x += 1 },\n",
        "  }\n",
        "}\n",
    );
    assert!(
        offered(&mut client, payload, "Remove redundant rotate").is_empty(),
        "64-bit enum payload bindings must not trigger 32-bit rotate cleanup"
    );
    let with_runs = concat!(
        "edition \"2027\"\n",
        "x: u32\n",
        "fn main() {\n",
        "  local t: u32 = 0 { x += 1 } delocal t = 0\n",
        "}\n",
        "// run: [4, 0] -> [5, 0]\n",
    );
    assert!(
        offered(&mut client, with_runs, "Remove unused local").is_empty(),
        "files with // run: vectors must not offer store-shrinking unused-local removal"
    );
    client.close();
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
