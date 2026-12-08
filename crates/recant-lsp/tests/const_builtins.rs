#![doc = "Built-in const scalar and array methods through the live language server protocol."]
#[path = "../src/json.rs"]
mod json;
#[path = "ide/support.rs"]
mod support;
use support::*;

const URI: &str = "file:///const-builtins/main.rc";
const SOURCE: &str = "edition \"2027\"\nconst S: i8 = -5\nconst U: u32 = 0x81\nconst LUT: [u32; 4] = [1, 2, 3, 4]\nconst fn mix(x: u32, y: i32) -> u32 {\n  let a = x.rotate_left(3)\n  let b: i32 = y.clamp(-2, 2)\n  a.count_ones() + LUT.len() + b.max(0).count_ones()\n}\nconst assert S.abs() == 5\nconst K: u32 = U.reverse_bits().max(mix(1, 3))\nout: u32\nfn main() { out += K }\n";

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

#[test]
fn const_builtins_completion_hover_signature_and_diagnostics() {
    recant_syntax::parse_checked(SOURCE).unwrap();
    let mut client = Client::start();
    client.initialize();
    client.open(URI, SOURCE);
    let unsigned = labels(&mut client, "x.");
    for method in ["count_ones", "rotate_left", "reverse_bits", "clamp", "min"] {
        assert!(unsigned.contains(&method.to_owned()), "{unsigned:?}");
    }
    assert!(!unsigned.contains(&"abs".to_owned()), "{unsigned:?}");
    assert!(!unsigned.contains(&"len".to_owned()), "{unsigned:?}");
    let signed = labels(&mut client, "y.");
    assert!(signed.contains(&"abs".to_owned()), "{signed:?}");
    let constant = labels(&mut client, "assert S.");
    assert!(constant.contains(&"abs".to_owned()), "{constant:?}");
    assert_eq!(labels(&mut client, "LUT."), vec!["len".to_owned()]);
    assert_eq!(
        labels(&mut client, "U.rev"),
        vec!["reverse_bits".to_owned()]
    );
    for (marker, label) in [
        ("count_ones", "fn count_ones(self) -> u32"),
        ("rotate_left", "fn rotate_left(self, n: u32) -> Self"),
        ("len", "fn len(self) -> u32"),
    ] {
        let hover = client.result(
            "textDocument/hover",
            at(URI, SOURCE, SOURCE.find(marker).unwrap() + 1),
        );
        assert!(hover.encode().contains(label), "{marker}: {hover:?}");
    }
    let rotate = client.result(
        "textDocument/signatureHelp",
        at(URI, SOURCE, SOURCE.find("rotate_left(").unwrap() + 12),
    );
    let text = rotate.encode();
    assert!(text.contains("fn rotate_left(n: u32) -> Self"), "{text}");
    assert!(text.contains("\"label\":\"n: u32\""), "{text}");
    let clamp = client.result(
        "textDocument/signatureHelp",
        at(URI, SOURCE, SOURCE.find("clamp(-2, ").unwrap() + 10),
    );
    let text = clamp.encode();
    assert!(
        text.contains("fn clamp(lo: Self, hi: Self) -> Self"),
        "{text}"
    );
    assert_eq!(field(&clamp, "activeParameter").integer(), Some(1));
    assert!(client.diagnostics[URI].array().unwrap().is_empty());
    let offset = SOURCE.find("LUT.len").unwrap();
    let changed = client.result("textDocument/rename", rename(URI, SOURCE, offset, "TABLE"));
    let source = apply(SOURCE, field(field(&changed, "changes"), URI));
    recant_syntax::parse_checked(&source).unwrap();
    assert!(source.contains("TABLE.len()"), "{source}");
    let collision = client.request("textDocument/rename", rename(URI, SOURCE, offset, "out"));
    invalid(&collision);
    let user_len_uri = "file:///const-builtins/user_len.rc";
    let user_len = concat!(
        "edition \"2027\"\n",
        "struct P { x: u32 }\n",
        "const Q: P = P { x: 1 }\n",
        "const fn use_arr(xs: [u32; 4]) -> u32 { xs.len() + Q.len() }\n",
        "const K: u32 = use_arr([1, 2, 3, 4])\n",
        "out: u32\n",
        "impl P {\n",
        "  const fn len(self) -> u32 { 42 }\n",
        "}\n",
        "fn main() { out += K }\n",
    );
    recant_syntax::parse_checked(user_len).unwrap();
    client.open(user_len_uri, user_len);
    let xs_items = client
        .result(
            "textDocument/completion",
            at(user_len_uri, user_len, user_len.find("xs.").unwrap() + 3),
        )
        .array()
        .unwrap()
        .iter()
        .map(|item| field(item, "label").str().unwrap().to_owned())
        .collect::<Vec<_>>();
    assert_eq!(xs_items, vec!["len".to_owned()]);
    let q_hover = client.result(
        "textDocument/hover",
        at(user_len_uri, user_len, user_len.find("Q.len").unwrap() + 3),
    );
    assert!(
        !q_hover.encode().contains("built-in const method"),
        "user struct method len must not show array built-in hover: {q_hover:?}"
    );
    let q_sig = client.result(
        "textDocument/signatureHelp",
        at(user_len_uri, user_len, user_len.find("Q.len(").unwrap() + 6),
    );
    assert!(
        !q_sig.encode().contains("fn len() -> u32"),
        "user struct method len must not show array built-in signature: {q_sig:?}"
    );
    client.close();
}
