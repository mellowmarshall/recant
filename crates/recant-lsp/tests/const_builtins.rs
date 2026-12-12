#![doc = "Built-in const scalar and array methods through the live language server protocol."]
#[path = "../src/json.rs"]
mod json;
#[path = "ide/support.rs"]
mod support;
use support::*;

const ARRAY_METHODS: [&str; 31] = [
    "len",
    "first",
    "last",
    "reverse",
    "contains",
    "count",
    "sum",
    "starts_with",
    "ends_with",
    "concat",
    "slice",
    "take",
    "repeat",
    "chunks",
    "windows",
    "enumerate",
    "zip",
    "rotate_left",
    "rotate_right",
    "min",
    "max",
    "sort",
    "is_sorted",
    "product",
    "set",
    "swap",
    "fill",
    "skip",
    "split_at",
    "split_first",
    "split_last",
];

fn array_methods() -> Vec<String> {
    ARRAY_METHODS.map(str::to_owned).to_vec()
}

fn byte_methods() -> Vec<String> {
    let mut methods = array_methods();
    methods.retain(|m| m != "product");
    methods.extend(
        [
            "is_ascii",
            "to_ascii_uppercase",
            "to_ascii_lowercase",
            "eq_ignore_ascii_case",
            "is_ascii_digit",
            "is_ascii_alphabetic",
            "is_ascii_alphanumeric",
            "is_ascii_hexdigit",
            "is_ascii_uppercase",
            "is_ascii_lowercase",
            "is_ascii_whitespace",
            "is_ascii_control",
            "is_ascii_graphic",
            "is_ascii_punctuation",
        ]
        .map(str::to_owned),
    );
    methods
}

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
    assert_eq!(labels(&mut client, "LUT."), array_methods());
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
    assert_eq!(xs_items, array_methods());
    let q_hover = client.result(
        "textDocument/hover",
        at(user_len_uri, user_len, user_len.find("Q.len").unwrap() + 3),
    );
    assert!(
        q_hover.encode().contains("const fn len(self) -> u32"),
        "user struct method len must show its own hover: {q_hover:?}"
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
        q_sig
            .encode()
            .contains("\"label\":\"const fn len() -> u32\""),
        "user struct method len must show its own signature: {q_sig:?}"
    );
    assert!(
        !q_sig.encode().contains("\"label\":\"fn len() -> u32\""),
        "user struct method len must not show array built-in signature: {q_sig:?}"
    );
    client.close();
}

const V2_URI: &str = "file:///const-builtins/v2.rc";
const V2: &str = concat!(
    "edition \"2027\"\n",
    "struct P { x: u32 }\n",
    "const Q: P = P { x: 1 }\n",
    "const ARR: [u32; 3] = [1, 2, 3]\n",
    "const BYTES = b\"hello\"\n",
    "const fn pick(xs: [u32; 3], n: u32, s: i32) -> u32 {\n",
    "  let pair: [u32; 2] = [4, 5]\n",
    "  let d: u32 = s.abs_diff(-3)\n",
    "  let g: i32 = s.signum()\n",
    "  xs.count(2) + pair.sum() + n.pow(2) + n.ilog2() + d + Q.first()\n",
    "}\n",
    "const assert ARR.contains(2) && ARR.starts_with([1, 2])\n",
    "const assert BYTES.ends_with(b\"lo\")\n",
    "const K: u32 = pick(ARR, 8, -1)\n",
    "out: u32\n",
    "impl P {\n",
    "  const fn first(self) -> u32 { 7 }\n",
    "}\n",
    "fn main() { out += K }\n",
);

fn v2_labels(client: &mut Client, marker: &str) -> Vec<String> {
    let offset = V2.find(marker).unwrap() + marker.len();
    let items = client.result("textDocument/completion", at(V2_URI, V2, offset));
    items
        .array()
        .unwrap()
        .iter()
        .map(|item| field(item, "label").str().unwrap().to_owned())
        .collect()
}

#[test]
fn const_builtins_v2_array_and_integer_methods() {
    recant_syntax::parse_checked(V2).unwrap();
    let mut client = Client::start();
    client.initialize();
    client.open(V2_URI, V2);
    for marker in ["xs.", "pair.", "assert ARR."] {
        let items = v2_labels(&mut client, marker);
        assert_eq!(items, array_methods(), "{marker}");
    }
    assert_eq!(v2_labels(&mut client, "assert BYTES."), byte_methods());
    let unsigned = v2_labels(&mut client, "n.");
    for method in [
        "pow",
        "abs_diff",
        "is_power_of_two",
        "next_power_of_two",
        "ilog2",
    ] {
        assert!(unsigned.contains(&method.to_owned()), "{unsigned:?}");
    }
    assert!(!unsigned.contains(&"signum".to_owned()), "{unsigned:?}");
    assert!(!unsigned.contains(&"first".to_owned()), "{unsigned:?}");
    let signed = v2_labels(&mut client, "s.");
    for method in ["pow", "abs_diff", "signum", "abs"] {
        assert!(signed.contains(&method.to_owned()), "{signed:?}");
    }
    for method in ["ilog2", "is_power_of_two", "next_power_of_two", "sum"] {
        assert!(!signed.contains(&method.to_owned()), "{signed:?}");
    }
    assert_eq!(
        v2_labels(&mut client, "&& ARR.st"),
        vec!["starts_with".to_owned()]
    );
    for (marker, label) in [
        ("count(2)", "fn count(self, elem: T) -> u32"),
        ("sum()", "fn sum(self) -> T"),
        ("pow(2)", "fn pow(self, exp: u32) -> Self"),
        ("ilog2()", "fn ilog2(self) -> u32"),
        ("abs_diff(", "fn abs_diff(self, other: Self) -> Unsigned"),
        ("signum()", "fn signum(self) -> Self"),
        ("contains(2)", "fn contains(self, elem: T) -> bool"),
        (
            "starts_with(",
            "fn starts_with(self, prefix: [T; M]) -> bool",
        ),
        ("ends_with(", "fn ends_with(self, suffix: [T; M]) -> bool"),
    ] {
        let hover = client.result(
            "textDocument/hover",
            at(V2_URI, V2, V2.find(marker).unwrap() + 1),
        );
        assert!(hover.encode().contains(label), "{marker}: {hover:?}");
    }
    for (marker, label, param) in [
        ("count(", "fn count(elem: T) -> u32", "elem: T"),
        ("pow(", "fn pow(exp: u32) -> Self", "exp: u32"),
        (
            "abs_diff(",
            "fn abs_diff(other: Self) -> Unsigned",
            "other: Self",
        ),
        (
            "starts_with(",
            "fn starts_with(prefix: [T; M]) -> bool",
            "prefix: [T; M]",
        ),
    ] {
        let help = client.result(
            "textDocument/signatureHelp",
            at(V2_URI, V2, V2.find(marker).unwrap() + marker.len()),
        );
        let text = help.encode();
        assert!(text.contains(label), "{marker}: {text}");
        assert!(text.contains(&format!("\"label\":\"{param}\"")), "{text}");
    }
    let q_hover = client.result(
        "textDocument/hover",
        at(V2_URI, V2, V2.find("Q.first").unwrap() + 3),
    );
    assert!(
        !q_hover.encode().contains("built-in const method"),
        "user struct method first must keep priority: {q_hover:?}"
    );
    let q_sig = client.result(
        "textDocument/signatureHelp",
        at(V2_URI, V2, V2.find("Q.first(").unwrap() + 8),
    );
    assert!(
        !q_sig.encode().contains("fn first() -> T"),
        "user struct method first must keep priority: {q_sig:?}"
    );
    let q_items = v2_labels(&mut client, "+ Q.");
    assert!(!q_items.contains(&"reverse".to_owned()), "{q_items:?}");
    assert!(client.diagnostics[V2_URI].array().unwrap().is_empty());
    client.close();
}
