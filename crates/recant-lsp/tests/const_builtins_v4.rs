#![doc = "Edition 2027 const built-ins v4 through the live language server protocol."]
#[path = "../src/json.rs"]
mod json;
#[path = "ide/support.rs"]
mod support;
use support::*;

const URI: &str = "file:///const-builtins-v4/main.rc";
const SOURCE: &str = concat!(
    "edition \"2027\"\n",
    "const A: [i8; 3] = [-5, 3, -10]\n",
    "const BYTES = b\"cab\"\n",
    "const U: u32 = 0x01020304\n",
    "const LE: [u8; 4] = U.to_le_bytes()\n",
    "const BE: [u8; 4] = U.to_be_bytes()\n",
    "const SORTED: [i8; 3] = A.sort()\n",
    "const TURNED: [i8; 3] = A.rotate_left(1)\n",
    "const BACK = BYTES.rotate_right(1)\n",
    "const LOW: i8 = A.min()\n",
    "const HIGH: u8 = BYTES.max()\n",
    "const PROD: i8 = A.product()\n",
    "const assert A.sort().is_sorted() && U.min(7) == 7 && U.rotate_left(8) == 0x02030401\n",
    "const fn spin(u: u32, a: [u32; 4]) -> u32 {\n",
    "  let b = U.\n",
    "  let c = A.\n",
    "  a.max() + u.max(1)\n",
    "}\n",
    "out: u32\n",
    "fn main() { out += (LE[0] as u32) + (BE[0] as u32) }\n",
);

fn labels(client: &mut Client, marker: &str) -> Vec<String> {
    let offset = SOURCE.find(marker).unwrap() + marker.len();
    let items = client.result("textDocument/completion", at(URI, SOURCE, offset));
    items
        .array()
        .unwrap()
        .iter()
        .map(|item| field(item, "label").str().unwrap().to_owned())
        .collect()
}

fn clean() -> String {
    SOURCE.replace("  let b = U.\n  let c = A.\n", "")
}

fn hover(client: &mut Client, source: &str, marker: &str) -> String {
    let offset = source.find(marker).unwrap() + marker.len() - 1;
    client
        .result("textDocument/hover", at(URI, source, offset))
        .encode()
}

#[test]
fn v4_methods_complete_on_matching_receivers() {
    let mut client = Client::start();
    client.initialize();
    client.open(URI, SOURCE);
    let integer = labels(&mut client, "let b = U.");
    for method in ["to_le_bytes", "to_be_bytes", "rotate_left", "min", "max"] {
        assert!(integer.contains(&method.to_owned()), "{integer:?}");
    }
    for method in ["sort", "is_sorted", "product"] {
        assert!(!integer.contains(&method.to_owned()), "{integer:?}");
    }
    let array = labels(&mut client, "let c = A.");
    for method in [
        "rotate_left",
        "rotate_right",
        "min",
        "max",
        "sort",
        "is_sorted",
        "product",
    ] {
        assert_eq!(
            array.iter().filter(|m| *m == method).count(),
            1,
            "{method}: {array:?}"
        );
    }
    assert!(!array.contains(&"to_le_bytes".to_owned()), "{array:?}");
    let bytes = labels(&mut client, "= BYTES.");
    for method in ["rotate_right", "min", "max", "sort", "is_sorted"] {
        assert!(bytes.contains(&method.to_owned()), "{bytes:?}");
    }
    assert!(!bytes.contains(&"product".to_owned()), "{bytes:?}");
    assert_eq!(
        labels(&mut client, "= U.to_l"),
        vec!["to_le_bytes".to_owned()]
    );
    assert_eq!(labels(&mut client, "= A.so"), vec!["sort".to_owned()]);
    client.close();
}

#[test]
fn v4_hover_and_signature_follow_the_receiver() {
    let source = clean();
    recant_syntax::parse_checked(&source).unwrap();
    let mut client = Client::start();
    client.initialize();
    client.open(URI, &source);
    for (marker, label, doc) in [
        (
            "U.to_le_bytes",
            "fn to_le_bytes(self) -> [u8; W / 8]",
            "Little-endian",
        ),
        (
            "U.to_be_bytes",
            "fn to_be_bytes(self) -> [u8; W / 8]",
            "Big-endian",
        ),
        ("A.sort", "fn sort(self) -> Self", "ascending"),
        (
            "sort().is_sorted",
            "fn is_sorted(self) -> bool",
            "non-decreasing",
        ),
        ("A.product", "fn product(self) -> T", "Wrapping product"),
        ("A.min", "fn min(self) -> T", "Smallest element"),
        ("BYTES.max", "fn max(self) -> T", "Largest element"),
        (
            "U.min",
            "fn min(self, other: Self) -> Self",
            "Smaller of two values",
        ),
        (
            "u.max",
            "fn max(self, other: Self) -> Self",
            "Larger of two values",
        ),
        (
            "A.rotate_left",
            "fn rotate_left(self, n: u32) -> Self",
            "Elements rotated left",
        ),
        (
            "BYTES.rotate_right",
            "fn rotate_right(self, n: u32) -> Self",
            "Elements rotated right",
        ),
        (
            "U.rotate_left",
            "fn rotate_left(self, n: u32) -> Self",
            "`n % width` bits",
        ),
    ] {
        let text = hover(&mut client, &source, marker);
        assert!(text.contains("built-in const method"), "{marker}: {text}");
        assert!(text.contains(label), "{marker}: {text}");
        assert!(text.contains(doc), "{marker}: {text}");
    }
    for (marker, label, parameter) in [
        (
            "A.rotate_left(",
            "fn rotate_left(n: u32) -> Self",
            Some("n: u32"),
        ),
        ("U.min(", "fn min(other: Self) -> Self", Some("other: Self")),
        ("A.min(", "fn min() -> T", None),
        ("BYTES.max(", "fn max() -> T", None),
        ("A.sort(", "fn sort() -> Self", None),
        ("A.product(", "fn product() -> T", None),
        ("U.to_le_bytes(", "fn to_le_bytes() -> [u8; W / 8]", None),
    ] {
        let offset = source.find(marker).unwrap() + marker.len();
        let help = client.result("textDocument/signatureHelp", at(URI, &source, offset));
        let text = help.encode();
        assert!(text.contains(label), "{marker}: {text}");
        if let Some(parameter) = parameter {
            assert!(
                text.contains(&format!("\"label\":\"{parameter}\"")),
                "{marker}: {text}"
            );
        } else {
            assert!(text.contains("\"parameters\":[]"), "{marker}: {text}");
        }
    }
    assert!(client.diagnostics[URI].array().unwrap().is_empty());
    let offset = source.find("A: [i8; 3]").unwrap();
    let renamed = client.result("textDocument/rename", rename(URI, &source, offset, "BASE"));
    let changed = apply(&source, field(field(&renamed, "changes"), URI));
    recant_syntax::parse_checked(&changed).unwrap();
    for text in [
        "BASE.sort()",
        "BASE.rotate_left(1)",
        "BASE.min()",
        "BASE.product()",
    ] {
        assert!(changed.contains(text), "{changed}");
    }
    let collision = client.request("textDocument/rename", rename(URI, &source, offset, "out"));
    invalid(&collision);
    client.close();
}
