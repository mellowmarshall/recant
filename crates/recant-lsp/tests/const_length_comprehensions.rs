#![doc = "Const-generic array-length comprehension bounds over LSP stdio."]
#[path = "../src/json.rs"]
mod json;
#[allow(dead_code)]
#[path = "ide/support.rs"]
mod support;
use json::{Json, number, object};
use support::*;

const URI: &str = "file:///const-length-comprehensions/main.rc";
const SOURCE: &str = concat!(
    "edition \"2027\"\n",
    "\n",
    "const fn fir<const K: u32>(window: [i32; K], taps: [i32; K]) -> i32 {\n",
    "  let mut acc: i32 = 0\n",
    "  for j in 0..K {\n",
    "    acc += window[j] * taps[K - 1 - j]\n",
    "  }\n",
    "  (acc + 16384) >>$ 15\n",
    "}\n",
    "const fn ch_len<const N: u32, const K: u32, const P: u32, const S: u32>(x: [i32; N], h: [i32; K]) -> [i32; (N - K + S - P) / S] {\n",
    "  let frames = x.windows::<K>()\n",
    "  [fir::<_>(frames[i], h) for i in (P..len(frames)).step_by(S)]\n",
    "}\n",
    "const fn ch_method<const N: u32, const K: u32, const P: u32, const S: u32>(x: [i32; N], h: [i32; K]) -> [i32; (N - K + S - P) / S] {\n",
    "  let frames = x.windows::<K>()\n",
    "  [fir::<_>(frames[i], h) for i in (P..frames.len()).step_by(S)]\n",
    "}\n",
    "const fn ch_inc<const N: u32, const K: u32, const P: u32, const S: u32>(x: [i32; N], h: [i32; K]) -> [i32; (N - K + S - P) / S] {\n",
    "  let frames = x.windows::<K>()\n",
    "  [fir::<_>(frames[i], h) for i in (P..=(len(frames) - 1)).rev().step_by(S)]\n",
    "}\n",
    "const fn ch_arith<const N: u32, const K: u32, const P: u32, const S: u32>(x: [i32; N], h: [i32; K]) -> [i32; (N - K + S - P) / S] {\n",
    "  let frames = x.windows::<K>()\n",
    "  [fir::<_>(frames[i], h) for i in (P..(x.len() - K + 1)).step_by(S).rev()]\n",
    "}\n",
    "const fn copy_method<const N: u32>(bank: [i32; N]) -> [i32; N] {\n",
    "  [bank[i] for i in 0..bank.len()]\n",
    "}\n",
    "const fn grid_method<const R: u32, const C: u32>(g: [[i32; C]; R]) -> [[i32; C]; R] {\n",
    "  [[g[r][c] for c in 0..g[0].len()] for r in 0..g.len()]\n",
    "}\n",
    "const fn narrow_len<const N: u32>(a: [i32; N]) -> [u8; N] {\n",
    "  [idx for idx in (0 as u8)..len(a)]\n",
    "}\n",
    "const X: [i32; 8] = [1000, 2000, 3000, 4000, 5000, 6000, 7000, 8000]\n",
    "const H: [i32; 4] = [4096, 8192, 8192, 4096]\n",
    "const G: [[i32; 3]; 2] = [[1, 2, 3], [4, 5, 6]]\n",
    "const A = ch_len::<_, 4, 0, 2>(X, H)\n",
    "const B = ch_method::<8, 4, 1, 2>(X, H)\n",
    "const C = ch_inc::<_, _, 0, 2>(X, H)\n",
    "const D = ch_arith::<_, _, 0, 2>(X, H)\n",
    "const E = copy_method(H)\n",
    "const F = grid_method(G)\n",
    "const U = narrow_len(H)\n",
    "out: i32\n",
    "fn main() {\n",
    "  out += A[0] + B[0] + C[0] + D[0] + E[0] + F[0][0] + (U[0] as i32)\n",
    "}\n",
);

#[test]
fn const_length_comprehensions_lsp_features_and_clean_diagnostics() {
    recant_syntax::parse_checked(SOURCE).unwrap();
    let mut client = Client::start();
    client.initialize();
    client.open(URI, SOURCE);
    let symbols = client
        .result("textDocument/documentSymbol", doc(URI))
        .encode();
    for name in ["ch_len", "ch_method", "ch_inc", "ch_arith", "grid_method"] {
        assert!(symbols.contains(name), "{name}: {symbols}");
    }
    assert!(
        client.diagnostics[URI].array().unwrap().is_empty(),
        "{:?}",
        client.diagnostics
    );

    for (marker, want) in [
        ("i in (P..len(frames))", "variable · u32"),
        ("i in (P..frames.len())", "variable · u32"),
        ("i in (P..=(len(frames) - 1))", "variable · u32"),
        ("i in (P..(x.len() - K + 1))", "variable · u32"),
        ("i in 0..bank.len()", "variable · u32"),
        ("c in 0..g[0].len()", "variable · u32"),
        ("r in 0..g.len()", "variable · u32"),
        ("idx in (0 as u8)..len(a)", "variable · u8"),
    ] {
        let offset = SOURCE.find(marker).unwrap();
        let hover = client.result("textDocument/hover", at(URI, SOURCE, offset));
        let text = field(field(&hover, "contents"), "value").str().unwrap();
        assert!(text.contains(want), "{marker}: {text}");
    }

    let len_kw = SOURCE.find("len(frames)").unwrap();
    let kw_hover = client
        .result("textDocument/hover", at(URI, SOURCE, len_kw))
        .encode();
    assert!(kw_hover.contains("length"), "{kw_hover}");

    let dot_len = SOURCE.find("frames.len()").unwrap() + "frames.".len();
    let method_hover = client
        .result("textDocument/hover", at(URI, SOURCE, dot_len))
        .encode();
    assert!(
        method_hover.contains("fn len(self) -> u32"),
        "{method_hover}"
    );

    let mut hint_params = doc(URI);
    put(
        &mut hint_params,
        "range",
        object([
            ("start", position(SOURCE, 0)),
            ("end", position(SOURCE, SOURCE.len())),
        ]),
    );
    let hints = client
        .result("textDocument/inlayHint", hint_params)
        .encode();
    assert!(!hints.contains("[i32;N]"), "{hints}");
    assert!(!hints.contains("[[i32;C];R]"), "{hints}");
    assert!(hints.contains(": u32"), "{hints}");

    let frames_use = SOURCE.find("frames.len()").unwrap();
    let def = client.result("textDocument/definition", at(URI, SOURCE, frames_use));
    let def_start = byte(SOURCE, field(field(&def, "range"), "start"));
    assert!(SOURCE[def_start..].starts_with("frames ="), "{def:?}");

    let renamed = client.result(
        "textDocument/rename",
        rename(URI, SOURCE, frames_use, "windows"),
    );
    let changed = apply(SOURCE, field(field(&renamed, "changes"), URI));
    assert!(changed.contains("windows.len()"), "{changed}");
    recant_syntax::parse_checked(&changed).unwrap_or_else(|e| panic!("{changed}\n{e:?}"));

    let mut fmt_params = doc(URI);
    put(
        &mut fmt_params,
        "options",
        object([("tabSize", number(2)), ("insertSpaces", Json::Bool(true))]),
    );
    let edits = client.result("textDocument/formatting", fmt_params);
    assert!(edits.array().unwrap().is_empty(), "{edits:?}");

    client.close();
}

#[test]
fn const_length_comprehensions_lsp_publishes_invalid_bound_diagnostics() {
    for (decls, needle) in [
        (
            "const fn bad<const N: u32>(a: [u32; N], k: u32) -> [u32; 1] { [i for i in 0..(len(a) + k)] }",
            "comprehension bound must have a constant value",
        ),
        (
            "const fn bad<const R: u32, const C: u32>(g: [[i32; C]; R], k: u32) -> [i32; C] { [g[0][j] for j in 0..g[k].len()] }",
            "comprehension bound must have a constant value",
        ),
        (
            "const fn bad<const N: u32>(a: [i32; N]) -> [i32; N] { let hi = len(a); [a[i] for i in 0..hi] }",
            "comprehension bound must have a constant value",
        ),
        (
            "const fn bad<const N: u32>(a: [u32; N]) -> [u32; 1] { [i for i in (0..len(a)).step_by(len(a))] }",
            "step_by stride must not depend on locals",
        ),
        (
            "const fn bad<const N: u32>(a: [u32; N]) -> [u32; 1] { [i for i in 0..len(a)] }\nconst X = bad([1, 2])",
            "mismatch",
        ),
    ] {
        let source = format!("edition \"2027\"\n{decls}\nout: u32\nfn main() {{}}\n");
        let mut client = Client::start();
        client.initialize();
        client.open(URI, &source);
        client.result("textDocument/documentSymbol", doc(URI));
        let diagnostics = client.diagnostics[URI].encode();
        assert!(diagnostics.contains("R-WF-017"), "{decls}: {diagnostics}");
        assert!(diagnostics.contains(needle), "{decls}: {diagnostics}");
        client.close();
    }
}
