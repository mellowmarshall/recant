#![doc = "Loop variable types from both range bounds for const for, const comprehensions, and strided runtime loops over LSP stdio."]
#[path = "../src/json.rs"]
mod json;
#[allow(dead_code)]
#[path = "ide/support.rs"]
mod support;
use json::{Json, object};
use support::*;

const HEADER: &str = concat!(
    "edition \"2027\"\n",
    "struct Point { x: u32, y: u32 }\n",
    "const N8: u8 = 4\n",
    "const N16: u16 = 4\n",
    "const N64: u64 = 4\n",
    "const I16: i16 = 4\n",
);

#[doc = "One expected type hint: byte offset and label."]
type Hint = (usize, String);

#[doc = "Splits a marked body into plain source and the type hints written inline as `⟦label⟧`."]
fn unmark(body: &str) -> (String, Vec<Hint>) {
    let mut source = HEADER.to_owned();
    let mut expected = Vec::new();
    let mut rest = body;
    while let Some(open) = rest.find('⟦') {
        source.push_str(&rest[..open]);
        let close = rest.find('⟧').unwrap();
        expected.push((source.len(), rest[open + '⟦'.len_utf8()..close].to_owned()));
        rest = &rest[close + '⟧'.len_utf8()..];
    }
    source.push_str(rest);
    expected.sort();
    (source, expected)
}

#[doc = "Requests every type hint of the document in position order."]
fn type_hints(client: &mut Client, uri: &str, source: &str) -> Vec<Hint> {
    let mut params = doc(uri);
    put(
        &mut params,
        "range",
        object([
            ("start", position(source, 0)),
            ("end", position(source, source.len())),
        ]),
    );
    let hints = client.result("textDocument/inlayHint", params);
    let mut found: Vec<Hint> = hints
        .array()
        .unwrap()
        .iter()
        .filter(|hint| hint.get("kind").and_then(Json::integer::<usize>) == Some(1))
        .map(|hint| {
            (
                byte(source, field(hint, "position")),
                field(hint, "label").str().unwrap().to_owned(),
            )
        })
        .collect();
    found.sort();
    found
}

#[doc = "Opens a marked valid program, asserts it compiles cleanly and yields exactly the marked type hints."]
fn open(uri: &str, body: &str) -> (Client, String) {
    let (source, expected) = unmark(body);
    recant_syntax::parse_checked(&source).unwrap_or_else(|e| panic!("{source}\n{e:?}"));
    let mut client = Client::start();
    client.initialize();
    client.open(uri, &source);
    let found = type_hints(&mut client, uri, &source);
    assert!(
        client.diagnostics[uri].array().unwrap().is_empty(),
        "{:?}",
        client.diagnostics
    );
    assert_eq!(found, expected, "{source}");
    (client, source)
}

#[doc = "Hover text at the last occurrence of a marker."]
fn hover(client: &mut Client, uri: &str, source: &str, marker: &str) -> String {
    let offset = source.rfind(marker).unwrap();
    client
        .result("textDocument/hover", at(uri, source, offset))
        .encode()
}

#[doc = "Asserts the hover on a loop variable names no scalar type at all."]
fn untyped(text: &str) {
    assert!(text.contains("variable"), "{text}");
    for ty in ["u8", "u16", "u32", "u64", "i8", "i16", "i32", "i64", "word"] {
        assert!(!text.contains(&format!("· {ty}")), "{text}");
    }
}

#[test]
fn const_fn_ranged_for_takes_the_type_of_either_bound() {
    let uri = "file:///ranged-for-types/const_for.rc";
    let (mut client, source) = open(
        uri,
        concat!(
            "const fn loops() -> u64 {\n",
            "let mut acc: u64 = 0\n",
            "for a⟦: u8⟧ in 0..N8 {\nacc += a as u64\n}\n",
            "for b⟦: u8⟧ in N8..4 {\nacc += b as u64\n}\n",
            "for c⟦: u16⟧ in 0..=N16 {\nacc += c as u64\n}\n",
            "for d⟦: u64⟧ in (0..N64).rev().step_by(2) {\nacc += d\n}\n",
            "for e⟦: u8⟧ in (0..N8).step_by(2) {\nacc += e as u64\n}\n",
            "for f⟦: i16⟧ in (0..I16).rev() {\nacc += f as u64\n}\n",
            "for g⟦: u32⟧ in 0..4 {\nacc += g as u64\n}\n",
            "acc\n}\n",
            "const RESULT = loops()\n",
            "fn main() {}\n",
        ),
    );
    for (marker, ty) in [
        ("a as", "u8"),
        ("b as", "u8"),
        ("c as", "u16"),
        ("d\n", "u64"),
        ("e as", "u8"),
        ("f as", "i16"),
    ] {
        let text = hover(&mut client, uri, &source, marker);
        assert!(text.contains(&format!("· {ty}")), "{marker} {text}");
    }
    client.close();
}

const CASTS: &str = concat!(
    "const fn casts() -> u64 {\n",
    "let mut acc: u64 = 0\n",
    "for i in 0..(4 as u8) {\nlet y⟦: u8⟧ = i\nacc += y as u64\n}\n",
    "for j in (0 as i16)..4 {\nacc += j as u64\n}\n",
    "acc\n}\n",
    "const RESULT = casts()\n",
    "fn main() {}\n",
);

#[test]
fn cast_bounds_type_hover_and_downstream_bindings_without_a_wrong_hint() {
    let uri = "file:///ranged-for-types/casts.rc";
    let (mut client, source) = open(uri, CASTS);
    let text = hover(&mut client, uri, &source, "i\nacc");
    assert!(text.contains("· u8"), "{text}");
    let text = hover(&mut client, uri, &source, "j as");
    assert!(text.contains("· i16"), "{text}");
    client.close();
}

#[test]
fn cast_bound_loop_variable_completes_signed_scalar_methods() {
    let uri = "file:///ranged-for-types/completion.rc";
    let (mut client, source) = open(
        uri,
        concat!(
            "const fn magnitudes() -> u64 {\n",
            "let mut acc: u64 = 0\n",
            "for j in (0 as i16)..4 {\nlet size⟦: u16⟧ = j.unsigned_abs()\nacc += size as u64\n}\n",
            "for i in 0..(4 as u8) {\nlet ones⟦: u32⟧ = i.count_ones()\nacc += ones as u64\n}\n",
            "acc\n}\n",
            "const RESULT = magnitudes()\n",
            "fn main() {}\n",
        ),
    );
    let mut labels = |marker: &str| -> Vec<String> {
        let offset = source.find(marker).unwrap() + marker.len();
        client
            .result("textDocument/completion", at(uri, &source, offset))
            .array()
            .unwrap()
            .iter()
            .map(|item| field(item, "label").str().unwrap().to_owned())
            .collect()
    };
    let signed = labels("= j.");
    assert!(signed.iter().any(|l| l == "unsigned_abs"), "{signed:?}");
    assert!(signed.iter().any(|l| l == "count_ones"), "{signed:?}");
    let unsigned = labels("= i.");
    assert!(unsigned.iter().any(|l| l == "count_ones"), "{unsigned:?}");
    assert!(
        !unsigned.iter().any(|l| l == "unsigned_abs"),
        "{unsigned:?}"
    );
    client.close();
}

#[test]
fn ranged_comprehensions_hint_the_loop_variable_past_typed_bodies() {
    let uri = "file:///ranged-for-types/comprehensions.rc";
    let (mut client, source) = open(
        uri,
        concat!(
            "const A: [u8; 4] = [i for i⟦: u8⟧ in 0..N8]\n",
            "const B: [u32; 4] = [i as u32 for i⟦: u8⟧ in 0..N8]\n",
            "const C: [Point; 4] = [Point { x: i as u32, y: 0 } for i⟦: u8⟧ in 0..N8]\n",
            "const D: [u16; 3] = [i + 1 for i⟦: u16⟧ in (0..=N16).rev().step_by(2)]\n",
            "const E: [u8; 4] = [q for q in 0..(4 as u8)]\n",
            "const F: [u32; 4] = [i for i⟦: u32⟧ in 0..4]\n",
            "fn main() {}\n",
        ),
    );
    let text = hover(&mut client, uri, &source, "q for");
    assert!(text.contains("· u8"), "{text}");
    let offset = source.find("i as u32, y").unwrap();
    let text = client
        .result("textDocument/hover", at(uri, &source, offset))
        .encode();
    assert!(text.contains("· u8"), "{text}");
    client.close();
}

#[test]
fn runtime_strided_loops_ignore_the_stride_type() {
    let uri = "file:///ranged-for-types/runtime.rc";
    let (mut client, source) = open(
        uri,
        concat!(
            "const STRIDE: u32 = 2\n",
            "x: u64\n",
            "n8: u8\n",
            "n: u16\n",
            "fn main() {\n",
            "for i⟦: u8⟧ in (0..n8).step_by(2) {\nx += i as u64\n}\n",
            "for k⟦: u16⟧ in (0..n).step_by(STRIDE) {\nx += k as u64\n}\n",
            "}\n",
        ),
    );
    let text = hover(&mut client, uri, &source, "i as");
    assert!(text.contains("· u8"), "{text}");
    let text = hover(&mut client, uri, &source, "k as");
    assert!(text.contains("· u16"), "{text}");
    client.close();
}

#[test]
fn const_strides_never_reach_the_loop_variable_type() {
    let uri = "file:///ranged-for-types/strides.rc";
    let (mut client, source) = open(
        uri,
        concat!(
            "const fn strides() -> u64 {\n",
            "let mut acc: u64 = 0\n",
            "for s⟦: u8⟧ in (0..N8).step_by(2 as u32) {\nacc += s as u64\n}\n",
            "acc\n}\n",
            "const RESULT = strides()\n",
            "fn main() {}\n",
        ),
    );
    let text = hover(&mut client, uri, &source, "s as");
    assert!(text.contains("· u8"), "{text}");
    client.close();
}

#[test]
fn mismatched_bounds_emit_no_hint_and_no_hover_type() {
    let uri = "file:///ranged-for-types/mismatch.rc";
    let (source, expected) = unmark(concat!(
        "const fn mixed() -> u64 {\n",
        "let mut acc: u64 = 0\n",
        "for v in N8..N16 {\nacc += v as u64\n}\n",
        "for w in (0 as u8)..(4 as u16) {\nacc += w as u64\n}\n",
        "acc\n}\n",
        "const G: [u16; 4] = [z for z in N8..N16]\n",
        "fn main() {}\n",
    ));
    let mut client = Client::start();
    client.initialize();
    client.open(uri, &source);
    assert_eq!(type_hints(&mut client, uri, &source), expected, "{source}");
    for marker in ["v as", "w as", "z for"] {
        untyped(&hover(&mut client, uri, &source, marker));
    }
    for marker in ["v in", "w in", "z in"] {
        untyped(&hover(&mut client, uri, &source, marker));
    }
    client.close();
}
