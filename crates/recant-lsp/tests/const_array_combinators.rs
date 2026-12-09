#![doc = "Edition 2027 constant array and byte-string combinators through the live language server protocol."]
#[path = "../src/json.rs"]
mod json;
#[path = "ide/support.rs"]
mod support;
use support::*;

const URI: &str = "file:///const-array-combinators/main.rc";
const SOURCE: &str = concat!(
    "edition \"2027\"\n",
    "const A: [u32; 4] = [1, 2, 3, 4]\n",
    "const JOIN: [u32; 6] = A.concat([5, 6])\n",
    "const MID: [u32; 2] = A.slice::<1, 2>()\n",
    "const HEAD: [u32; 2] = A.take::<2>()\n",
    "const ROWS: [[u32; 2]; 2] = A.chunks::<2>()\n",
    "const WINS = A.windows::<3>()\n",
    "const FLAT: [u32; 4] = ROWS.flatten()\n",
    "const ENUM: [(u32, u32); 4] = A.enumerate()\n",
    "const PAIR: [(u32, u32); 4] = A.zip(A)\n",
    "const BYTES = b\"ab\".concat(b\"cd\")\n",
    "const fn dot(a: [u32; 4], b: [u32; 4]) -> u32 {\n",
    "  let mut t = 0\n",
    "  for (x, y) in a.zip(b) { t += x * y }\n",
    "  for (i, x) in a.enumerate() { t += i * x }\n",
    "  t\n",
    "}\n",
    "const assert dot(A, A) == 50\n",
    "out: u32\n",
    "fn main() { out += MID[0] + [1, 2].concat([3]).len() }\n",
);
const COMBINATORS: [&str; 8] = [
    "concat",
    "slice",
    "take",
    "chunks",
    "windows",
    "flatten",
    "enumerate",
    "zip",
];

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
fn combinators_have_no_diagnostics_and_offer_hover_and_signature_help() {
    recant_syntax::parse_checked(SOURCE).unwrap();
    let mut client = Client::start();
    client.initialize();
    client.open(URI, SOURCE);
    for (marker, label) in [
        ("A.concat", "fn concat(self, other: Self) -> [T; N + M]"),
        ("A.slice", "fn slice::<START, LEN>(self) -> [T; LEN]"),
        ("A.take", "fn take::<K>(self) -> [T; K]"),
        ("A.chunks", "fn chunks::<K>(self) -> [[T; K]; N / K]"),
        ("A.windows", "fn windows::<K>(self) -> [[T; K]; N - K + 1]"),
        ("ROWS.flatten", "fn flatten(self) -> [T; N * M]"),
        ("A.enumerate", "fn enumerate(self) -> [(u32, T); N]"),
        ("A.zip", "fn zip(self, other: [U; N]) -> [(T, U); N]"),
        ("\".concat", "fn concat(self, other: Self) -> [T; N + M]"),
        ("].concat", "fn concat(self, other: Self) -> [T; N + M]"),
    ] {
        let offset = SOURCE.find(marker).unwrap() + marker.len() - 1;
        let hover = client.result("textDocument/hover", at(URI, SOURCE, offset));
        let text = hover.encode();
        assert!(text.contains("built-in const method"), "{marker}: {text}");
        assert!(text.contains(label), "{marker}: {text}");
    }
    for (marker, label, parameter) in [
        (
            "A.concat(",
            "fn concat(other: Self) -> [T; N + M]",
            Some("other: Self"),
        ),
        (
            "A.zip(",
            "fn zip(other: [U; N]) -> [(T, U); N]",
            Some("other: [U; N]"),
        ),
        (
            "A.slice::<1, 2>(",
            "fn slice::<START, LEN>() -> [T; LEN]",
            None,
        ),
        ("A.take::<2>(", "fn take::<K>() -> [T; K]", None),
        (
            "A.chunks::<2>(",
            "fn chunks::<K>() -> [[T; K]; N / K]",
            None,
        ),
        (
            "A.windows::<3>(",
            "fn windows::<K>() -> [[T; K]; N - K + 1]",
            None,
        ),
        ("ROWS.flatten(", "fn flatten() -> [T; N * M]", None),
        ("A.enumerate(", "fn enumerate() -> [(u32, T); N]", None),
    ] {
        let offset = SOURCE.find(marker).unwrap() + marker.len();
        let help = client.result("textDocument/signatureHelp", at(URI, SOURCE, offset));
        let text = help.encode();
        assert!(text.contains(label), "{marker}: {text}");
        if let Some(parameter) = parameter {
            assert!(
                text.contains(&format!("\"label\":\"{parameter}\"")),
                "{marker}: {text}"
            );
        }
    }
    assert!(client.diagnostics[URI].array().unwrap().is_empty());
    let offset = SOURCE.find("A: [u32; 4]").unwrap();
    let renamed = client.result("textDocument/rename", rename(URI, SOURCE, offset, "BASE"));
    let changed = apply(SOURCE, field(field(&renamed, "changes"), URI));
    recant_syntax::parse_checked(&changed).unwrap();
    for text in [
        "BASE.slice::<1, 2>()",
        "BASE.chunks::<2>()",
        "BASE.zip(BASE)",
        "dot(BASE, BASE)",
    ] {
        assert!(changed.contains(text), "{changed}");
    }
    let collision = client.request("textDocument/rename", rename(URI, SOURCE, offset, "out"));
    invalid(&collision);
    client.close();
}

#[test]
fn array_and_byte_string_receivers_complete_the_combinators() {
    let uri = "file:///const-array-combinators/typing.rc";
    let source = concat!(
        "edition \"2027\"\n",
        "const XS: [u32; 2] = [1, 2]\n",
        "const GRID: [[u32; 2]; 1] = [[1, 2]]\n",
        "const N: u32 = 3\n",
        "const fn typing(a: [u32; 2]) -> u32 {\n",
        "  let p = [1, 2, 3].\n",
        "  let q = b\"abc\".\n",
        "  let r = XS.\n",
        "  let w = GRID.\n",
        "  let s = N.\n",
        "  let t = XS.enu\n",
        "  let u = XS.c\n",
        "  0\n",
        "}\n",
        "fn main() {}\n",
    );
    let mut client = Client::start();
    client.initialize();
    client.open(uri, source);
    for marker in ["[1, 2, 3].", "b\"abc\".", "= XS.", "= GRID."] {
        let items = labels(&mut client, uri, source, marker);
        for method in COMBINATORS {
            let nested = marker == "= GRID." || method != "flatten";
            assert_eq!(
                items.contains(&method.to_owned()),
                nested,
                "{marker}: {items:?}"
            );
        }
    }
    let scalar = labels(&mut client, uri, source, "= N.");
    for method in COMBINATORS {
        assert!(!scalar.contains(&method.to_owned()), "{scalar:?}");
    }
    assert_eq!(
        labels(&mut client, uri, source, "XS.enu"),
        vec!["enumerate".to_owned()]
    );
    assert_eq!(
        labels(&mut client, uri, source, "XS.c"),
        vec![
            "contains".to_owned(),
            "count".to_owned(),
            "concat".to_owned(),
            "chunks".to_owned()
        ]
    );
    client.close();
}
