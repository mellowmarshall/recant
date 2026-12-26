//! Exercise Edition 2027 completion and navigation with framed JSON-RPC requests.

use crate::incremental_sync::{did_change, range_edit};
use crate::json::{Json, number, object, string};
use crate::protocol::{at, doc, field};
use crate::queries::{completion_items, completion_labels, hover_markdown, range_between, started};

const URI: &str = "file:///ed2027-editor.rc";

#[test]
fn effect_completions_respect_list_prefix_and_domain() {
    let mut client = started();
    for (list, expected) in [
        ("needs [|]", &["Burn", "Horizon", "Memory", "Park"][..]),
        (
            "fails [|]",
            &["Bounds", "DivZero", "Assert", "Horizon", "Frame"],
        ),
        (
            "needs [Memory, |] fails [Horizon]",
            &["Burn", "Horizon", "Park"],
        ),
        (
            "needs [Horizon] fails [Bounds, // 🐙\n  |Assert]",
            &["DivZero", "Horizon", "Frame"],
        ),
        ("needs [Park, M|]", &["Memory"]),
        ("requires 1 needs [B|]", &["Burn"]),
        ("fails [D|]", &["DivZero"]),
        ("needs [Memory, H|", &["Horizon"]),
        (
            "requires 1 needs [|",
            &["Burn", "Horizon", "Memory", "Park"],
        ),
        (
            "needs [| fails [Horizon]",
            &["Burn", "Horizon", "Memory", "Park"],
        ),
        ("needs [| [Park]", &["Burn", "Horizon", "Memory", "Park"]),
    ] {
        let marked = format!("edition \"2027\"\nfn main() {list} {{ skip }}\n");
        let offset = marked.find('|').unwrap();
        let text = marked.replace('|', "");
        client.open(URI, &text);
        let response = client.request("textDocument/completion", at(URI, &text, offset));
        assert_eq!(field(&response, "jsonrpc"), &string("2.0"));
        let labels: Vec<_> = field(&response, "result")
            .array()
            .unwrap()
            .iter()
            .map(|item| {
                let detail = field(item, "detail").str().unwrap();
                assert!(!detail.is_empty());
                assert_eq!(
                    field(field(item, "documentation"), "value").str(),
                    Some(detail)
                );
                assert_eq!(field(item, "kind"), &number(20));
                field(item, "label").str().unwrap()
            })
            .collect();
        assert_eq!(labels, expected, "{marked}");
    }
    client.close();
}

#[test]
fn comments_and_literals_do_not_select_signature_completions() {
    let mut client = started();
    for body in [
        "fn main() needs [Memory, // |",
        "fn main() needs [Memory, // 🧭 B|",
        "fn f(v: &mut simd< // |",
        "fn lift() {}\nproof p for // |",
        "fn main() needs [\"B|\"]",
        "fn main() needs [b\"B|\"]",
        "fn main() needs ['B|']",
        "fn f(v: &mut simd<\"u|\", 4>) {}",
        "fn lift() {}\nproof p for \"|\"",
    ] {
        let marked = format!("edition \"2027\"\n{body}");
        let offset = marked.find('|').unwrap();
        let text = marked.replace('|', "");
        client.open(URI, &text);
        let items = completion_items(&mut client, URI, &text, offset);
        assert!(
            !items
                .iter()
                .any(|(name, detail)| name == "Burn" || detail.starts_with("SIMD ")),
            "{marked}: {items:?}"
        );
        if body.contains("proof") {
            assert!(
                items.iter().any(|(name, _)| name == "fn"),
                "{marked}: {items:?}"
            );
        }
    }
    client.close();
}

#[test]
fn indexing_and_calls_after_expressions_are_not_effect_clauses() {
    let mut client = started();
    for body in [
        "array needs[4]\nfn helper() { skip }\nfn main() { cant helper()\nneeds[|] += 1 }",
        "array needs[4]\narray a[2]\nx: u32\nfn main() { x ^= a[0]\nneeds[|] += 1 }",
        "const fn f() -> u32 { let v = h()\nneeds(|) }",
        "fn main() { cant helper()\nfails[|] += 1 }",
    ] {
        let marked = format!("edition \"2027\"\n{body}");
        let text = marked.replace('|', "");
        client.open(URI, &text);
        let labels = completion_labels(&mut client, URI, &text, marked.find('|').unwrap());
        assert!(
            !labels.iter().any(|l| l == "Horizon"),
            "{marked}: {labels:?}"
        );
    }
    client.close();
}

#[test]
fn incomplete_declaration_headers_still_offer_effects() {
    let mut client = started();
    for header in [
        "fn main() requires 1",
        "law step<T>(x: &T) requires 1",
        "proof p for S::step() ensures 1",
        "trait Read { fn read(&mut self)",
        "impl S { fn step(&mut self) needs [Memory]",
    ] {
        let text = format!("edition \"2027\"\n{header} fails [");
        client.open(URI, &text);
        let labels = completion_labels(&mut client, URI, &text, text.len());
        assert_eq!(
            labels,
            ["Bounds", "DivZero", "Assert", "Horizon", "Frame"],
            "{text}"
        );
    }
    client.close();
}

#[test]
fn simd_counts_include_each_visible_name_once() {
    let mut client = started();
    for lane in ["secret T", "secret u32", "api::Lane"] {
        let text = format!(
            "edition \"2027\"\nconst N: u32 = 4\nfn use_lanes<T, const N: usize>(x: &mut simd<{lane}, N>) {{ skip }}\nfn main() {{}}"
        );
        client.open(URI, &text);
        let offset = text.find(", N>").unwrap() + 2;
        let labels = completion_labels(&mut client, URI, &text, offset);
        assert_eq!(labels, ["2", "4", "8", "16", "N"], "{text}");
    }
    client.close();
}

#[test]
fn qualified_proof_targets_offer_only_procedures() {
    let mut client = started();
    let text = concat!(
        "edition \"2027\"\nstruct MyStruct { v: u32 }\n",
        "impl MyStruct { const SIZE: u32 = 1; const fn two() -> u32 { 2 } fn step(&mut self) { skip } }\n",
        "fn helper() {}\nproof p for MyStruct::"
    );
    client.open(URI, text);
    assert_eq!(
        completion_labels(&mut client, URI, text, text.len()),
        ["step"]
    );
    client.close();
}

#[test]
fn ordinary_calls_and_legacy_buffers_do_not_get_effect_lists() {
    let mut client = started();
    for text in [
        "edition \"2027\"\nfn needs() {}\nfn main() { cant needs() }\n",
        "edition \"2026\"\nprocedure main\n  needs [",
    ] {
        client.open(URI, text);
        let offset = text.rfind("needs").unwrap() + if text.ends_with('[') { 7 } else { 6 };
        let labels = completion_labels(&mut client, URI, text, offset);
        assert!(!labels.iter().any(|l| l == "Burn"));
    }
    client.close();
}

const PROGRAM: &str = concat!(
    "edition \"2027\"\n",
    "a: q16\nb: q32\n",
    "fn lift(v: &mut q16) needs [] fails [] { skip }\n",
    "/// 🧭 Café \"rotate\"\n",
    "law rotate(v: &mut simd<u32, 4>) needs [Memory] fails [] {\n",
    "  rotl_lanes(v, 1)\n  rotr_lanes(v, 1)\n}\n",
    "/// Undo the lift.\n",
    "proof inverse for lift(v: &mut q16) needs [] fails [] {\n",
    "  cant lift(v)\n  recant lift(v)\n}\n",
    "proof twice for rotate(v: &mut simd<u32, 4>) needs [Memory] fails [] { skip }\n",
    "fn main() { cant inverse(&mut a) }\n",
);

#[test]
fn simd_lane_and_proof_target_completions() {
    let mut client = started();
    client.open(URI, PROGRAM);
    assert!(client.published(URI, Some(1)).is_empty());
    for (marker, expected) in [
        ("simd<", &["u8", "i8", "u16", "i16", "u32", "i32"][..]),
        ("simd<u32, ", &["2", "4", "8", "16"]),
        ("proof inverse for ", &["lift", "rotate", "twice"]),
    ] {
        let offset = PROGRAM.find(marker).unwrap() + marker.len();
        let mut labels = completion_labels(&mut client, URI, PROGRAM, offset);
        let mut expected = expected.to_vec();
        labels.sort();
        expected.sort();
        assert_eq!(labels, expected, "{marker}");
    }
    for (word, expected) in [("simd", "simd<T, N>"), ("q16", "Q16.16"), ("q32", "Q32.32")] {
        let at = PROGRAM.find(word).unwrap();
        let hover = hover_markdown(&mut client, URI, PROGRAM, at).unwrap();
        assert!(hover.contains(expected), "{hover}");
    }
    client.close();
}

fn selection(name: &str) -> Json {
    let start = PROGRAM.find(&format!(" {name}")).unwrap() + 1;
    range_between(PROGRAM, start, start + name.len())
}

#[test]
fn law_and_proof_symbols_hover_and_definitions_have_exact_ranges() {
    let mut client = started();
    client.open(URI, PROGRAM);
    assert!(client.published(URI, Some(1)).is_empty());
    let symbols = client.result("textDocument/documentSymbol", doc(URI));
    for (kind, name, docs) in [
        ("law", "rotate", "🧭 Café \"rotate\""),
        ("proof", "inverse", "Undo the lift."),
    ] {
        let start = PROGRAM.find(&format!("{kind} {name}")).unwrap();
        let end = start + PROGRAM[start..].find('}').unwrap() + 1;
        let signature = PROGRAM[start..end].split_once(" {").unwrap().0;
        let symbol = symbols
            .array()
            .unwrap()
            .iter()
            .find(|sym| field(sym, "name").str() == Some(name))
            .unwrap();
        assert_eq!(field(symbol, "kind"), &number(12));
        assert_eq!(field(symbol, "range"), &range_between(PROGRAM, start, end));
        assert_eq!(field(symbol, "selectionRange"), &selection(name));
        assert_eq!(field(symbol, "detail").str(), Some(signature));
        let workspace = client.result(
            "workspace/symbol",
            object([("query", string(name.to_uppercase()))]),
        );
        let [hit] = workspace.array().unwrap() else {
            panic!("{workspace:?}")
        };
        assert_eq!(field(hit, "name").str(), Some(name));
        assert_eq!(field(hit, "kind"), &number(12));
        assert_eq!(
            field(hit, "location"),
            &object([("uri", string(URI)), ("range", selection(name))])
        );
        let hover = client.result(
            "textDocument/hover",
            at(URI, PROGRAM, start + kind.len() + 1),
        );
        assert_eq!(field(&hover, "range"), &selection(name));
        let value = field(field(&hover, "contents"), "value").str().unwrap();
        assert!(value.contains(signature) && value.contains(docs), "{value}");
    }
    for (needle, name) in [
        ("for lift", "lift"),
        ("for rotate", "rotate"),
        ("cant inverse", "inverse"),
    ] {
        let offset = PROGRAM.find(needle).unwrap() + needle.len() - 1;
        let location = client.result("textDocument/definition", at(URI, PROGRAM, offset));
        assert_eq!(field(&location, "uri").str(), Some(URI));
        assert_eq!(field(&location, "range"), &selection(name));
    }
    did_change(&mut client, URI, 2, vec![range_edit(4, 7, 4, 11, "Naïve")]);
    assert!(client.published(URI, Some(2)).is_empty());
    let updated = PROGRAM.replace("Café", "Naïve");
    let offset = updated.find("law rotate").unwrap() + 4;
    let hover = hover_markdown(&mut client, URI, &updated, offset).unwrap();
    assert!(hover.contains("🧭 Naïve \"rotate\""), "{hover}");
    client.close();
}
