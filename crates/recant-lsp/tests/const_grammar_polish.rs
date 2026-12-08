#![doc = "Composite literals as binary operands in const values through the live language server protocol."]
#[path = "../src/json.rs"]
mod json;
#[allow(dead_code)]
#[path = "ide/support.rs"]
mod support;
use json::{Json, object};
use support::*;

const URI: &str = "file:///const-grammar-polish/main.rc";
const ANNOTATE: &str = "Add explicit type annotation";
const SOURCE: &str = concat!(
    "edition \"2027\"\n",
    "struct Point { x: u32, y: u32 }\n",
    "struct Wrapper { ok: bool }\n",
    "const EQ = [1, 2] == [1, 2]\n",
    "const NEQ = (1, 2) != (1, 3)\n",
    "const SAME = Point { x: 1, y: 2 } == Point { x: 1, y: 2 }\n",
    "const BOTH: bool = Point { x: 1, y: 2 } == Point { x: 1, y: 2 } && [1] == [2]\n",
    "const PAIR = ([1, 2] == [1, 2], (3, 4) == (3, 5))\n",
    "const WRAP = Wrapper { ok: [1, 2] == [1, 2] }\n",
    "const HEAD = b\"hi\"[0]\n",
    "const fn same(a: u32) -> bool {\n",
    "  let bytes = b\"hi\"\n",
    "  [a, 2] == [1, 2] && bytes[0] == 104\n",
    "}\n",
    "const assert EQ && NEQ && SAME && !BOTH && PAIR.0 && WRAP.ok && same(1)\n",
    "out: u32\n",
    "fn main() { out += HEAD }\n",
);

fn whole(text: &str) -> Json {
    let mut params = doc(URI);
    put(
        &mut params,
        "range",
        object([
            ("start", position(text, 0)),
            ("end", position(text, text.len())),
        ]),
    );
    params
}

fn annotated(client: &mut Client, text: &str, needle: &str) -> String {
    let offset = text.find(needle).unwrap();
    let mut params = doc(URI);
    put(
        &mut params,
        "range",
        object([
            ("start", position(text, offset)),
            ("end", position(text, offset)),
        ]),
    );
    put(
        &mut params,
        "context",
        object([("diagnostics", Json::Array(vec![]))]),
    );
    let actions = client.result("textDocument/codeAction", params);
    let action = actions
        .array()
        .unwrap()
        .iter()
        .find(|a| field(a, "title").str() == Some(ANNOTATE))
        .unwrap_or_else(|| panic!("{needle}: {actions:?}"));
    apply(text, field(field(field(action, "edit"), "changes"), URI))
}

#[test]
fn composite_comparisons_have_no_diagnostics_and_show_their_values() {
    recant_syntax::parse_checked(SOURCE).unwrap();
    let mut client = Client::start();
    client.initialize();
    client.open(URI, SOURCE);
    for (name, value) in [
        ("EQ = ", "true"),
        ("NEQ = ", "true"),
        ("SAME = ", "true"),
        ("BOTH: ", "false"),
        ("PAIR = ", "(true, false)"),
        ("HEAD = ", "104"),
    ] {
        let offset = SOURCE.find(name).unwrap();
        let hover = client.result("textDocument/hover", at(URI, SOURCE, offset));
        assert!(hover.encode().contains(value), "{name}: {hover:?}");
    }
    let hints = client.result("textDocument/inlayHint", whole(SOURCE));
    for (name, label) in [
        ("const EQ = [1, 2] == [1, 2]", "= true"),
        (
            "const PAIR = ([1, 2] == [1, 2], (3, 4) == (3, 5))",
            "= (true, false)",
        ),
        ("const HEAD = b\"hi\"[0]", "= 104"),
    ] {
        let end = SOURCE.find(name).unwrap() + name.len();
        assert!(
            hints.array().unwrap().iter().any(|h| {
                byte(SOURCE, field(h, "position")) == end && field(h, "label").str() == Some(label)
            }),
            "{name}: {hints:?}"
        );
    }
    assert!(client.diagnostics[URI].array().unwrap().is_empty());
    client.close();
}

#[test]
fn untyped_composite_comparisons_gain_type_annotations() {
    let mut client = Client::start();
    client.initialize();
    let mut text = SOURCE.to_owned();
    for (needle, typed) in [
        ("EQ = ", "const EQ: bool = [1, 2] == [1, 2]\n"),
        ("NEQ = ", "const NEQ: bool = (1, 2) != (1, 3)\n"),
        (
            "SAME = ",
            "const SAME: bool = Point { x: 1, y: 2 } == Point { x: 1, y: 2 }\n",
        ),
        (
            "PAIR = ",
            "const PAIR: (bool, bool) = ([1, 2] == [1, 2], (3, 4) == (3, 5))\n",
        ),
        (
            "WRAP = ",
            "const WRAP: Wrapper = Wrapper { ok: [1, 2] == [1, 2] }\n",
        ),
    ] {
        client.open(URI, &text);
        let next = annotated(&mut client, &text, needle);
        assert!(next.contains(typed), "{needle}: {next}");
        recant_syntax::parse_checked(&next).unwrap_or_else(|e| panic!("{e:?}\n{next}"));
        text = next;
    }
    client.open(URI, &text);
    client.result("textDocument/documentSymbol", doc(URI));
    assert_eq!(client.diagnostics[URI], Json::Array(vec![]), "{text}");
    client.close();
}

#[test]
fn a_bracket_on_the_next_line_does_not_index_a_byte_string() {
    let mut client = Client::start();
    client.initialize();
    let split = concat!(
        "edition \"2027\"\n",
        "const fn pair() -> [u32; 2] {\n",
        "  let bytes = b\"hi\"\n",
        "  [bytes[0], 2]\n",
        "}\n",
        "const fn one() -> [u32; 1] {\n",
        "  let bytes = b\"hi\"\n",
        "  [bytes.len()]\n",
        "}\n",
        "const assert pair() == [104, 2] && one() == [2]\n",
        "fn main() {}\n",
    );
    recant_syntax::parse_checked(split).unwrap();
    client.open(URI, split);
    client.result("textDocument/documentSymbol", doc(URI));
    assert_eq!(client.diagnostics[URI], Json::Array(vec![]));
    let broken = "edition \"2027\"\nconst B = b\"hi\"\n[0]\nfn main() {}\n";
    client.open(URI, broken);
    client.result("textDocument/documentSymbol", doc(URI));
    let diagnostics = client.diagnostics[URI].encode();
    assert!(diagnostics.contains("R-SYN-001"), "{diagnostics}");
    client.close();
}
