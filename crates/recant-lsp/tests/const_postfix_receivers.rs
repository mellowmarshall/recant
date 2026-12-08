#![doc = "Postfix suffixes on literal and parenthesized constant receivers through the live language server protocol."]
#[path = "../src/json.rs"]
mod json;
#[path = "ide/support.rs"]
mod support;
use support::*;

const URI: &str = "file:///const-postfix-receivers/main.rc";
const SOURCE: &str = concat!(
    "edition \"2027\"\n",
    "struct Point { x: u32, y: u32 }\n",
    "const A: u32 = 5\n",
    "const B: u32 = 3\n",
    "const ONES: u32 = (A + B).count_ones()\n",
    "const HEAD: u32 = [1, 2, 3].reverse().first()\n",
    "const SAME: bool = b\"abc\".starts_with(b\"a\")\n",
    "const LOG = 16.ilog2()\n",
    "const NORM: u32 = Point { x: 3, y: 4 }.norm()\n",
    "const LEFT: u32 = (1, 2).0\n",
    "const MID: u32 = [1, 2, 3][1]\n",
    "const FAR: u32 = (A - B).abs_diff(7).pow(2)\n",
    "const fn pick(a: u32) -> u32 {\n",
    "  let pair = [a, 6]\n",
    "  let low = pair[0].min(4)\n",
    "  low + [pair[1]].sum() + (a, 1).1\n",
    "}\n",
    "const assert pick(1) == 8\n",
    "out: u32\n",
    "impl Point {\n",
    "  const fn norm(self) -> u32 { self.x * self.x + self.y * self.y }\n",
    "}\n",
    "fn main() { out += ONES + [1, 2, 3].sum() + 16.ilog2() + (10 + 6).ilog2() }\n",
);

fn labels(client: &mut Client, uri: &str, source: &str, marker: &str) -> Vec<String> {
    let offset = source.find(marker).unwrap() + marker.len();
    let items = client.result("textDocument/completion", at(uri, source, offset));
    items
        .array()
        .unwrap()
        .iter()
        .map(|item| field(item, "label").str().unwrap().to_owned())
        .collect()
}

#[test]
fn postfix_receivers_have_no_diagnostics_and_keep_hover_and_signature_help() {
    recant_syntax::parse_checked(SOURCE).unwrap();
    let mut client = Client::start();
    client.initialize();
    client.open(URI, SOURCE);
    for (marker, label) in [
        (").count_ones", "fn count_ones(self) -> u32"),
        ("].reverse", "fn reverse(self) -> Self"),
        (").first", "fn first(self) -> T"),
        (
            "\".starts_with",
            "fn starts_with(self, prefix: [T; M]) -> bool",
        ),
        ("16.ilog2", "fn ilog2(self) -> u32"),
        (").abs_diff", "fn abs_diff(self, other: Self) -> Unsigned"),
        ("].min", "fn min(self, other: Self) -> Self"),
        ("]].sum", "fn sum(self) -> T"),
    ] {
        let offset = SOURCE.find(marker).unwrap() + marker.len() - 1;
        let hover = client.result("textDocument/hover", at(URI, SOURCE, offset));
        assert!(hover.encode().contains(label), "{marker}: {hover:?}");
    }
    for (marker, label, parameter) in [
        (
            "abs_diff(",
            "fn abs_diff(other: Self) -> Unsigned",
            "other: Self",
        ),
        (".pow(", "fn pow(exp: u32) -> Self", "exp: u32"),
        (
            "starts_with(",
            "fn starts_with(prefix: [T; M]) -> bool",
            "prefix: [T; M]",
        ),
        ("pair[0].min(", "fn min(other: Self) -> Self", "other: Self"),
    ] {
        let offset = SOURCE.find(marker).unwrap() + marker.len();
        let help = client.result("textDocument/signatureHelp", at(URI, SOURCE, offset));
        let text = help.encode();
        assert!(text.contains(label), "{marker}: {text}");
        assert!(
            text.contains(&format!("\"label\":\"{parameter}\"")),
            "{marker}: {text}"
        );
    }
    let norm = client.result(
        "textDocument/hover",
        at(URI, SOURCE, SOURCE.find("}.norm").unwrap() + 3),
    );
    assert!(!norm.encode().contains("built-in const method"), "{norm:?}");
    assert!(client.diagnostics[URI].array().unwrap().is_empty());
    let offset = SOURCE.find("A: u32").unwrap();
    let renamed = client.result("textDocument/rename", rename(URI, SOURCE, offset, "BASE"));
    let changed = apply(SOURCE, field(field(&renamed, "changes"), URI));
    recant_syntax::parse_checked(&changed).unwrap();
    for text in ["(BASE + B).count_ones()", "(BASE - B).abs_diff(7).pow(2)"] {
        assert!(changed.contains(text), "{changed}");
    }
    let collision = client.request("textDocument/rename", rename(URI, SOURCE, offset, "out"));
    invalid(&collision);
    client.close();
}

#[test]
fn literal_receivers_complete_built_in_methods() {
    let uri = "file:///const-postfix-receivers/typing.rc";
    let source = concat!(
        "edition \"2027\"\n",
        "const XS: [u32; 2] = [1, 2]\n",
        "const fn typing(t: (u32, u32)) -> u32 {\n",
        "  let a = [1, 2, 3].\n",
        "  let b = b\"abc\".\n",
        "  let c = 16.\n",
        "  let d = XS[0].\n",
        "  let e = t.0.\n",
        "  let f = [4, 5].re\n",
        "  0\n",
        "}\n",
        "fn main() {}\n",
    );
    let mut client = Client::start();
    client.initialize();
    client.open(uri, source);
    for marker in ["[1, 2, 3].", "b\"abc\"."] {
        let items = labels(&mut client, uri, source, marker);
        for method in ["len", "first", "reverse", "sum", "starts_with"] {
            assert!(items.contains(&method.to_owned()), "{marker}: {items:?}");
        }
        assert!(!items.contains(&"ilog2".to_owned()), "{marker}: {items:?}");
    }
    let number = labels(&mut client, uri, source, "= 16.");
    for method in ["ilog2", "pow", "count_ones", "min"] {
        assert!(number.contains(&method.to_owned()), "{number:?}");
    }
    assert!(!number.contains(&"first".to_owned()), "{number:?}");
    assert!(!number.contains(&"signum".to_owned()), "{number:?}");
    for marker in ["XS[0].", "t.0."] {
        let items = labels(&mut client, uri, source, marker);
        assert!(!items.contains(&"first".to_owned()), "{marker}: {items:?}");
    }
    assert_eq!(
        labels(&mut client, uri, source, "[4, 5].re"),
        vec!["reverse".to_owned(), "repeat".to_owned()]
    );
    client.close();
}
