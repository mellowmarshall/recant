#![doc = "Edition 2027 integer byte-order constructors through the live language server protocol."]
#[path = "../src/json.rs"]
mod json;
#[path = "ide/support.rs"]
mod support;
use support::*;

const URI: &str = "file:///const-from-bytes/main.rc";
const SOURCE: &str = concat!(
    "edition \"2027\"\n",
    "const B4: [u8; 4] = [0x78, 0x56, 0x34, 0x12]\n",
    "const WORD: u32 = u32::from_le_bytes(B4)\n",
    "const MAGIC: u32 = u32::from_be_bytes(b\"ABCD\").swap_bytes()\n",
    "const WIDE: i64 = i64::from_be_bytes((-42 as i64).to_be_bytes())\n",
    "const SIGMA: [u32; 4] = [u32::from_le_bytes(w) for w in b\"expand 32-byte k\".chunks::<4>()]\n",
    "const fn load(b: [u8; 2]) -> i16 {\n",
    "  let a = u8::\n",
    "  let b1 = i8::\n",
    "  let c = u16::\n",
    "  let d = i16::\n",
    "  let e = u32::\n",
    "  let f = i32::\n",
    "  let g = u64::\n",
    "  let h = i64::\n",
    "  let i = bool::\n",
    "  let j = u32::from_b\n",
    "  let k = u16::M\n",
    "  i16::from_le_bytes(b)\n",
    "}\n",
    "out: u32\n",
    "fn main() { out ^= u32::from_le_bytes(b\"expa\") }\n",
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
    let start = SOURCE.find("  let a = u8::").unwrap();
    let end = SOURCE.find("  i16::from_le_bytes(b)").unwrap();
    format!("{}{}", &SOURCE[..start], &SOURCE[end..])
}

#[test]
fn constructors_complete_after_every_integer_type() {
    let mut client = Client::start();
    client.initialize();
    client.open(URI, SOURCE);
    for marker in [
        "let a = u8::",
        "let b1 = i8::",
        "let c = u16::",
        "let d = i16::",
        "let e = u32::",
        "let f = i32::",
        "let g = u64::",
        "let h = i64::",
    ] {
        let found = labels(&mut client, marker);
        for name in ["from_le_bytes", "from_be_bytes", "MIN", "MAX", "BITS"] {
            assert_eq!(
                found.iter().filter(|label| *label == name).count(),
                1,
                "{marker} {name}: {found:?}"
            );
        }
    }
    let boolean = labels(&mut client, "let i = bool::");
    for name in ["from_le_bytes", "from_be_bytes", "MIN", "MAX", "BITS"] {
        assert!(!boolean.contains(&name.to_owned()), "{boolean:?}");
    }
    assert_eq!(
        labels(&mut client, "let j = u32::from_b"),
        vec!["from_be_bytes".to_owned()]
    );
    assert_eq!(
        labels(&mut client, "let k = u16::M"),
        vec!["MIN".to_owned(), "MAX".to_owned()]
    );
    let offset = SOURCE.find("let g = u64::").unwrap() + "let g = u64::".len();
    let items = client
        .result("textDocument/completion", at(URI, SOURCE, offset))
        .encode();
    assert!(
        items.contains("fn from_le_bytes(bytes: [u8; 8]) -> u64"),
        "{items}"
    );
    assert!(items.contains("const MAX: u64"), "{items}");
    client.close();
}

#[test]
fn hover_and_signature_help_describe_the_constructor() {
    let source = clean();
    recant_syntax::parse_checked(&source).unwrap();
    let mut client = Client::start();
    client.initialize();
    client.open(URI, &source);
    for (marker, label, doc) in [
        (
            "u32::from_le_bytes",
            "fn from_le_bytes(bytes: [u8; 4]) -> u32",
            "little-endian",
        ),
        (
            "u32::from_be_bytes",
            "fn from_be_bytes(bytes: [u8; 4]) -> u32",
            "big-endian",
        ),
        (
            "i64::from_be_bytes",
            "fn from_be_bytes(bytes: [u8; 8]) -> i64",
            "big-endian",
        ),
        (
            "i16::from_le_bytes",
            "fn from_le_bytes(bytes: [u8; 2]) -> i16",
            "little-endian",
        ),
    ] {
        let offset = source.find(marker).unwrap() + marker.len() - 1;
        let text = client
            .result("textDocument/hover", at(URI, &source, offset))
            .encode();
        assert!(
            text.contains("built-in const constructor"),
            "{marker}: {text}"
        );
        assert!(text.contains(label), "{marker}: {text}");
        assert!(text.contains(doc), "{marker}: {text}");
    }
    for (marker, label, parameter) in [
        (
            "u32::from_le_bytes(",
            "fn from_le_bytes(bytes: [u8; 4]) -> u32",
            "bytes: [u8; 4]",
        ),
        (
            "i64::from_be_bytes(",
            "fn from_be_bytes(bytes: [u8; 8]) -> i64",
            "bytes: [u8; 8]",
        ),
        (
            "i16::from_le_bytes(",
            "fn from_le_bytes(bytes: [u8; 2]) -> i16",
            "bytes: [u8; 2]",
        ),
        (
            "out ^= u32::from_le_bytes(",
            "fn from_le_bytes(bytes: [u8; 4]) -> u32",
            "bytes: [u8; 4]",
        ),
    ] {
        let offset = source.find(marker).unwrap() + marker.len();
        let text = client
            .result("textDocument/signatureHelp", at(URI, &source, offset))
            .encode();
        assert!(text.contains(label), "{marker}: {text}");
        assert!(
            text.contains(&format!("\"label\":\"{parameter}\"")),
            "{marker}: {text}"
        );
        assert!(text.contains("\"activeParameter\":0"), "{marker}: {text}");
    }
    let offset = source.find("swap_bytes(").unwrap() + "swap_bytes(".len();
    let chained = client
        .result("textDocument/signatureHelp", at(URI, &source, offset))
        .encode();
    assert!(chained.contains("fn swap_bytes() -> Self"), "{chained}");
    assert!(client.diagnostics[URI].array().unwrap().is_empty());
    let offset = source.find("B4: [u8; 4]").unwrap();
    let renamed = client.result("textDocument/rename", rename(URI, &source, offset, "RAW"));
    let changed = apply(&source, field(field(&renamed, "changes"), URI));
    recant_syntax::parse_checked(&changed).unwrap();
    assert!(changed.contains("u32::from_le_bytes(RAW)"), "{changed}");
    let collision = client.request("textDocument/rename", rename(URI, &source, offset, "out"));
    invalid(&collision);
    client.close();
}

#[test]
fn invalid_constructor_calls_publish_invalid_const_diagnostics() {
    let source = "edition \"2027\"\nconst K = u32::from_le_bytes([1, 2, 3])\nout: u32\nfn main() { out += K }\n";
    let mut client = Client::start();
    client.initialize();
    client.open(URI, source);
    let offset = source.find("from_le_bytes").unwrap();
    let hover = client
        .result("textDocument/hover", at(URI, source, offset))
        .encode();
    assert!(hover.contains("built-in const constructor"), "{hover}");
    let text = client.diagnostics[URI].encode();
    assert!(text.contains("R-WF-017"), "{text}");
    assert!(text.contains("expects 4 byte(s), found 3"), "{text}");
    client.close();
}
