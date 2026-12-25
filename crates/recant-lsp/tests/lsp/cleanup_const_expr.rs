#![doc = "Const-expression and boolean/identity cleanup actions (lint v4-v6) over LSP stdio."]

use crate::cleanup_reversible::{URI, actions, apply_action, clean, offered, titled, titles};
use crate::protocol::Client;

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
