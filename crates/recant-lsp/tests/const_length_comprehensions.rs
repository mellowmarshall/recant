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
    assert_eq!(
        client.diagnostics.get(URI).map(Json::encode).as_deref(),
        Some("[]"),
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
        let diagnostics = client
            .diagnostics
            .get(URI)
            .expect("published diagnostics")
            .encode();
        assert!(diagnostics.contains("R-WF-017"), "{decls}: {diagnostics}");
        assert!(diagnostics.contains(needle), "{decls}: {diagnostics}");
        client.close();
    }
}

#[test]
fn user_impl_len_methods_are_not_misclassified_as_u32() {
    let uri = "file:///const-length-comprehensions/user_len.rc";
    let source = concat!(
        "edition \"2027\"\n",
        "struct S { x: u8 }\n",
        "struct Signed { v: i16 }\n",
        "struct Wrap { v: u8 }\n",
        "struct WithArg { x: u8 }\n",
        "struct WithGen { x: i16 }\n",
        "const fn g(s: S) -> u8 {\n",
        "  let n = s.len()\n",
        "  let mut acc: u8 = n\n",
        "  for k in 0..s.len() {\n",
        "    acc += k\n",
        "  }\n",
        "  acc\n",
        "}\n",
        "const fn g_signed(s: Signed) -> i16 {\n",
        "  let sv = s.len()\n",
        "  sv\n",
        "}\n",
        "const fn g_wrap(r: Wrap) -> Wrap {\n",
        "  let w = r.len()\n",
        "  w\n",
        "}\n",
        "const fn g_arg(p: WithArg) -> u8 {\n",
        "  let a = p.len(1)\n",
        "  a\n",
        "}\n",
        "const fn g_gen(p: WithGen) -> i16 {\n",
        "  let d = p.len::<2>()\n",
        "  d\n",
        "}\n",
        "const fn g_qual(s: S) -> u8 {\n",
        "  let q = S::len(s)\n",
        "  q\n",
        "}\n",
        "const fn g_arr(arr: [S; 2]) -> u32 {\n",
        "  let outer = arr.len()\n",
        "  let inner = arr[0].len()\n",
        "  let bl = b\"abc\".len()\n",
        "  let bs = [b for b in 0..b\"abc\".len()]\n",
        "  outer + (inner as u32) + bl + bs[0]\n",
        "}\n",
        "const S0: S = S { x: 3 }\n",
        "const R0: u8 = g(S0)\n",
        "const R1: i16 = g_signed(Signed { v: -4 })\n",
        "const R2: Wrap = g_wrap(Wrap { v: 7 })\n",
        "const R3: u8 = g_arg(WithArg { x: 2 })\n",
        "const R4: i16 = g_gen(WithGen { x: 5 })\n",
        "const R5: u8 = g_qual(S0)\n",
        "const R6: u32 = g_arr([S0, S0])\n",
        "out: u32\n",
        "impl S {\n",
        "  const fn len(self) -> u8 { self.x }\n",
        "}\n",
        "impl Signed {\n",
        "  const fn len(self) -> i16 { self.v }\n",
        "}\n",
        "impl Wrap {\n",
        "  const fn len(self) -> Wrap { self }\n",
        "}\n",
        "impl WithArg {\n",
        "  const fn len(self, k: u8) -> u8 { self.x + k }\n",
        "}\n",
        "impl WithGen {\n",
        "  const fn len<const K: u32>(self) -> i16 { self.x + (K as i16) }\n",
        "}\n",
        "fn main() {\n",
        "  out += (R0 as u32) + (R1 as u32) + (R2.v as u32) + (R3 as u32) + (R4 as u32) + (R5 as u32) + R6\n",
        "}\n",
    );
    recant_syntax::parse_checked(source).unwrap();
    let mut client = Client::start();
    client.initialize();
    client.open(uri, source);
    client.result("textDocument/documentSymbol", doc(uri));
    assert_eq!(
        client.diagnostics.get(uri).map(Json::encode).as_deref(),
        Some("[]"),
        "{:?}",
        client.diagnostics
    );

    for (marker, name_offset, want, forbid) in [
        ("let n = s.len()", 4, "variable · u8", Some("u32")),
        ("for k in 0..s.len()", 4, "variable · u8", Some("u32")),
        ("let sv = s.len()", 4, "variable · i16", Some("u32")),
        ("let w = r.len()", 4, "variable · Wrap", Some("u32")),
        ("let a = p.len(1)", 4, "variable · u8", Some("u32")),
        ("let d = p.len::<2>()", 4, "variable · i16", Some("u32")),
        ("let q = S::len(s)", 4, "variable · u8", Some("u32")),
        ("let outer = arr.len()", 4, "variable · u32", None),
        ("let inner = arr[0].len()", 4, "variable · u8", Some("u32")),
        ("let bl = b\"abc\".len()", 4, "variable · u32", None),
        ("b in 0..b\"abc\".len()", 0, "variable · u32", None),
    ] {
        let offset = source.find(marker).unwrap() + name_offset;
        let hover = client.result("textDocument/hover", at(uri, source, offset));
        let text = field(field(&hover, "contents"), "value").str().unwrap();
        assert!(text.contains(want), "{marker}: {text}");
        if let Some(bad) = forbid {
            assert!(!text.contains(bad), "{marker}: {text}");
        }
    }

    let user_dot = source.find("s.len()").unwrap() + "s.".len();
    let user_hover = client
        .result("textDocument/hover", at(uri, source, user_dot))
        .encode();
    assert!(
        user_hover.contains("const fn len(self) -> u8"),
        "{user_hover}"
    );
    assert!(
        !user_hover.contains("built-in const method"),
        "{user_hover}"
    );
    let user_def = client.result("textDocument/definition", at(uri, source, user_dot));
    let def_start = byte(source, field(field(&user_def, "range"), "start"));
    assert!(
        source[def_start..].starts_with("len(self) -> u8"),
        "{user_def:?}"
    );

    let elem_dot = source.find("arr[0].len()").unwrap() + "arr[0].".len();
    let elem_hover = client
        .result("textDocument/hover", at(uri, source, elem_dot))
        .encode();
    assert!(
        elem_hover.contains("const fn len(self) -> u8"),
        "{elem_hover}"
    );

    let arr_dot = source.find("arr.len()").unwrap() + "arr.".len();
    let arr_hover = client
        .result("textDocument/hover", at(uri, source, arr_dot))
        .encode();
    assert!(arr_hover.contains("fn len(self) -> u32"), "{arr_hover}");

    let mut hint_params = doc(uri);
    put(
        &mut hint_params,
        "range",
        object([
            ("start", position(source, 0)),
            ("end", position(source, source.len())),
        ]),
    );
    let hints = client.result("textDocument/inlayHint", hint_params);
    let hint_pairs: Vec<(usize, String)> = hints
        .array()
        .unwrap()
        .iter()
        .map(|h| {
            (
                byte(source, field(h, "position")),
                field(h, "label").str().unwrap().to_owned(),
            )
        })
        .collect();
    for (marker, want) in [
        ("let n", ": u8"),
        ("let sv", ": i16"),
        ("let w", ": Wrap"),
        ("let a", ": u8"),
        ("let d", ": i16"),
        ("let q", ": u8"),
        ("let outer", ": u32"),
        ("let inner", ": u8"),
        ("let bl", ": u32"),
    ] {
        let end = source.find(marker).unwrap() + marker.len();
        assert!(
            hint_pairs
                .iter()
                .any(|(at, label)| *at == end && label == want),
            "{marker} ({end}) expected {want}: {hint_pairs:?}"
        );
    }

    let lit_uri = "file:///const-length-comprehensions/lit_len.rc";
    let lit_source = concat!(
        "edition \"2027\"\n",
        "struct S { x: u8 }\n",
        "const fn g() -> u8 {\n",
        "  let n = S { x: 1 }.len()\n",
        "  n\n",
        "}\n",
        "const R: u8 = g()\n",
        "out: u32\n",
        "impl S { const fn len(self) -> u8 { self.x } }\n",
        "fn main() { out += R as u32 }\n",
    );
    recant_syntax::parse_checked(lit_source).unwrap();
    client.open(lit_uri, lit_source);
    client.result("textDocument/documentSymbol", doc(lit_uri));
    assert_eq!(
        client.diagnostics.get(lit_uri).map(Json::encode).as_deref(),
        Some("[]"),
        "{:?}",
        client.diagnostics
    );
    let lit_n = lit_source.find("let n = S { x: 1 }.len()").unwrap() + 4;
    let lit_hover = client
        .result("textDocument/hover", at(lit_uri, lit_source, lit_n))
        .encode();
    assert!(!lit_hover.contains("u32"), "{lit_hover}");

    client.close();
}
