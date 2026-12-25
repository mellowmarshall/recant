#![doc = "Core cleanup code actions, cast normalization, and quickfix filter isolation over stdio."]

use crate::const_eval_hover_links::{URI, actions, apply_action, clean};
use crate::protocol::*;

#[test]
fn zero_updates_operators_spellings_fields_tuples_and_legacy_blocks() {
    let mut client = Client::start();
    client.initialize();
    for op in ["+=", "-=", "^=", "rotl=", "rotr="] {
        for zero in ["0", "0x0", "0b0", "(0)", "0 as u32"] {
            let text = format!("edition \"2027\"\nx: u32\nfn main() {{ x {op} {zero}; }}\n");
            client.open(URI, &text);
            clean(&mut client, URI);
            let found = actions(
                &mut client,
                &text,
                0,
                text.len(),
                Some(&["refactor.rewrite"]),
            );
            let action = found
                .iter()
                .find(|a| field(a, "title").str().unwrap().contains("zero-update"))
                .unwrap_or_else(|| panic!("{text}: {found:?}"));
            apply_action(&mut client, &text, action);
        }
    }
    for (header, body) in [
        ("struct Point { x: u32 }\np: Point", "p.x += 0"),
        ("p: (u32, u32)", "p.1 += 0"),
    ] {
        let text = format!("edition \"2027\"\n{header}\nfn main() {{ {body} }}\n");
        client.open(URI, &text);
        clean(&mut client, URI);
        let found = actions(&mut client, &text, 0, text.len(), None);
        assert_eq!(found.len(), 1, "{text}: {found:?}");
        apply_action(&mut client, &text, &found[0]);
    }
    let text = "u32 x\nprocedure main\nx += // 😀 retained\n0\n";
    client.open(URI, text);
    clean(&mut client, URI);
    let found = actions(&mut client, text, 0, text.len(), None);
    assert_eq!(found.len(), 1);
    let next = apply_action(&mut client, text, &found[0]);
    assert!(next.contains("skip"));
    assert!(next.contains("// 😀 retained"));
    client.close();
}

#[test]
fn inverse_pairs_comments_skip_identity_cast_and_action_filters() {
    let mut client = Client::start();
    client.initialize();
    for body in [
        "x += y; x -= y",
        "x -= y; x += y",
        "x ^= y; x ^= y",
        "x rotl= y; x rotr= y",
        "x rotr= y; x rotl= y",
    ] {
        let text = format!("edition \"2027\"\nx: u32\ny: u32\nfn main() {{ {body} }}\n");
        client.open(URI, &text);
        clean(&mut client, URI);
        let found = actions(&mut client, &text, 0, text.len(), None);
        assert_eq!(found.len(), 1, "{body}: {found:?}");
        assert!(
            field(&found[0], "title")
                .str()
                .unwrap()
                .contains("inverse-pair")
        );
        apply_action(&mut client, &text, &found[0]);
    }
    for body in ["x <=> y; x <=> y", "x <=> y; y <=> x"] {
        let text = format!("edition \"2027\"\nx: u32\ny: u32\nfn main() {{ {body} }}\n");
        client.open(URI, &text);
        clean(&mut client, URI);
        let found = actions(&mut client, &text, 0, text.len(), None);
        assert_eq!(found.len(), 1, "{body}: {found:?}");
        assert!(
            field(&found[0], "title")
                .str()
                .unwrap()
                .contains("double-swap")
        );
        apply_action(&mut client, &text, &found[0]);
    }
    for (body, rule, retained) in [
        ("skip; // keep 😀\n", "redundant-skip", "// keep 😀"),
        ("x += y as // keep 😀\n u32", "identity-cast", "// keep 😀"),
        ("x += y; // keep 😀\n x -= y", "inverse-pair", "// keep 😀"),
    ] {
        let text = format!("edition \"2027\"\nx: u32\ny: u32\nfn main() {{ {body} }}\n");
        client.open(URI, &text);
        clean(&mut client, URI);
        for only in [
            None,
            Some(&[][..]),
            Some(&["refactor"][..]),
            Some(&["refactor.rewrite"][..]),
        ] {
            let found = actions(&mut client, &text, 0, text.len(), only);
            assert_eq!(found.len(), 1, "{body}: {found:?}");
            assert!(field(&found[0], "title").str().unwrap().contains(rule));
        }
        for only in [
            "quickfix",
            "source.organizeImports",
            "refactor.extract",
            "refactor.rewrite.extra",
        ] {
            assert!(actions(&mut client, &text, 0, text.len(), Some(&[only])).is_empty());
        }
        assert!(actions(&mut client, &text, 0, 4, None).is_empty());
        let found = actions(&mut client, &text, 0, text.len(), None);
        assert!(apply_action(&mut client, &text, &found[0]).contains(retained));
    }
    client.close();
}

#[test]
fn unsafe_cleanup_candidates_and_invalid_documents_are_not_offered() {
    let mut client = Client::start();
    client.initialize();
    for body in [
        "a[i] += 0",
        "x += y / z; x -= y / z",
        "x += y % z; x -= y % z",
        "x += a[i]; x -= a[i]",
        "cant f(&mut x); recant f(&mut x)",
        "x += y; x -= z",
        "x += (y as u8) as u32",
        "x += 1 as u32",
    ] {
        let text = format!(
            "edition \"2027\"\nx: u32\ny: u32\nz: u32\ni: u32\na: [u32; 4]\nfn f(v: &mut u32) {{ v += 1 }}\nfn main() {{ {body} }}\n"
        );
        client.open(URI, &text);
        clean(&mut client, URI);
        assert!(
            actions(&mut client, &text, 0, text.len(), Some(&["refactor"])).is_empty(),
            "{body}"
        );
    }
    let text = "edition \"2027\"\nx: u32\nfn main() { x += 0; missing += 1 }\n";
    client.open(URI, text);
    assert!(actions(&mut client, text, 0, text.len(), Some(&["refactor"])).is_empty());
    assert!(!client.diagnostics[URI].array().unwrap().is_empty());
    client.close();
}

#[test]
fn casts_preserve_narrow_normalization_and_follow_nested_cast_types() {
    let mut client = Client::start();
    client.initialize();
    for ty in ["u8", "i8", "u16", "i16", "bool"] {
        let text = format!("edition \"2027\"\nx: {ty}\ny: {ty}\nfn main() {{ x ^= y as {ty} }}\n");
        client.open(URI, &text);
        clean(&mut client, URI);
        assert!(
            actions(&mut client, &text, 0, text.len(), None).is_empty(),
            "{text}"
        );
    }
    for (ty, expr) in [
        ("u32", "(y as u8) as u32 as u32"),
        ("i32", "y as i32"),
        ("u64", "y as u64"),
        ("i64", "y as i64"),
    ] {
        let text = format!("edition \"2027\"\nx: {ty}\ny: {ty}\nfn main() {{ x += {expr} }}\n");
        client.open(URI, &text);
        clean(&mut client, URI);
        let found = actions(&mut client, &text, 0, text.len(), None);
        assert_eq!(found.len(), 1, "{text}: {found:?}");
        apply_action(&mut client, &text, &found[0]);
    }
    client.close();
}

#[test]
fn diagnostic_quickfix_filters_remain_independent() {
    let text = "fn main() {}\n";
    let mut client = Client::start();
    client.initialize();
    client.open(URI, text);
    for only in [None, Some(&[][..]), Some(&["quickfix"][..])] {
        let found = actions(&mut client, text, 0, text.len(), only);
        assert!(!found.is_empty());
        assert!(
            found
                .iter()
                .all(|a| field(a, "kind").str() == Some("quickfix"))
        );
    }
    for only in ["refactor", "refactor.rewrite", "source.organizeImports"] {
        assert!(actions(&mut client, text, 0, text.len(), Some(&[only])).is_empty());
    }
    client.close();
}

#[test]
fn signed_partial_operations_memory_syntax_and_legacy_skip_are_retained() {
    let mut client = Client::start();
    client.initialize();
    for body in [
        "x += y /$ z; x -= y /$ z",
        "x += y %$ z; x -= y %$ z",
        "skip",
    ] {
        let text = format!("x\ny\nz\nprocedure main {body}\n");
        client.open(URI, &text);
        clean(&mut client, URI);
        assert!(actions(&mut client, &text, 0, text.len(), None).is_empty());
    }
    let text = "edition \"2027\"\ni: u32\nfn main() { m[i] += 0 }\n";
    client.open(URI, text);
    assert!(actions(&mut client, text, 0, text.len(), Some(&["refactor"])).is_empty());
    client.close();
}
