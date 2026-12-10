#![doc = "Doc comments in hover and signature help, and turbofish signature help for declared const generics, over stdio."]
#[path = "../src/json.rs"]
mod json;
#[allow(dead_code)]
#[path = "ide/support.rs"]
mod support;
use json::Json;
use support::*;

const LIB: &str = r#"edition "2027"
/// Advance the counter by `k`.
fn step(dst: &mut u32, k: u32) { dst += k }
/// Add `N` then `M`.
fn sum<const N: u32, const M: u32>(dst: &mut u32) { dst += N + M }
"#;

const SOURCE: &str = r#"edition "2027"
import "lib.rc" as lib
//! Module notes.
struct Plain { v: u32, w: u32 }
/// A ring of `N` words.
struct Ring<const N: u32> {
    /// Write cursor.
    head: u32,
    buf: [u32; N],
}
/// A tagged choice.
enum Choice<const N: u32> {
    /// Nothing held.
    Empty,
    Full,
}
/// Largest step.
const LIMIT = 4
/// Running total.
total: u32
r: Ring<4>
/// Dot product width.
///
///  Indented detail.
const fn dot<const N: u32, const M: u32>(a: u32) -> u32 { a + N + M }
const fn bare(a: u32) -> u32 {
  let arr: [u32; 4] = [3, 1, 2, a]
  arr[0]
}
// Plain remark.
fn remark(x: &mut u32) { x += 1 }
/// Detached.

fn detached(x: &mut u32) { x += 1 }
//// Ruler.
fn ruled(x: &mut u32) { x += 1 }
/// Add twice.
#[budget(erased_bits <= 0)]
fn add<const N: u32, const M: u32>(x: &mut u32) { x += N + M }
/// Spread budget.
#[budget(
    erased_bits <= 0
)]
fn spread(x: &mut u32) { x += 1 }
fn plain(x: &mut u32) { x += 1 }
impl<const N: u32> Ring<N> {
    /// Bump the cursor.
    fn bump(&mut self, k: &u32) { self.head += k }
    /// Fill `K` slots.
    fn fill<const K: u32>(&mut self, k: &u32) { self.head += k + K }
}
fn main() {
  cant lib::step(&mut total, 1)
  cant r.bump(&LIMIT)
  cant plain(&mut total)
}
"#;

const PROC_TAIL: &str = "  cant plain(&mut total)\n";
const CONST_TAIL: &str = "  arr[0]\n";

struct Session {
    client: Client,
    uri: String,
    dir: std::path::PathBuf,
}

impl Session {
    fn start(name: &str) -> Self {
        let dir = std::env::temp_dir().join(format!("recant-1704/{name}-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join("lib.rc"), LIB).unwrap();
        let uri = format!("file://{}", dir.join("main.rc").display());
        let mut client = Client::start();
        client.initialize();
        client.open(&uri, SOURCE);
        Self { client, uri, dir }
    }

    fn hover(&mut self, marker: &str, skip: usize) -> String {
        let offset = SOURCE.find(marker).unwrap() + skip;
        let hover = self
            .client
            .result("textDocument/hover", at(&self.uri, SOURCE, offset));
        field(field(&hover, "contents"), "value")
            .str()
            .unwrap()
            .to_owned()
    }

    fn help(&mut self, tail: &str, typed: &str) -> Json {
        let probe = format!("  {typed}");
        let text = SOURCE.replacen(tail, &format!("{probe}\n{tail}"), 1);
        let offset = text.find(&probe).unwrap() + probe.len();
        self.client.open(&self.uri, &text);
        self.client
            .result("textDocument/signatureHelp", at(&self.uri, &text, offset))
    }

    fn finish(mut self) {
        self.client.close();
        std::fs::remove_dir_all(&self.dir).unwrap();
    }
}

fn documentation(help: &Json) -> Option<String> {
    let signature = &field(help, "signatures").array().unwrap()[0];
    let documentation = signature.get("documentation")?;
    assert_eq!(field(documentation, "kind").str(), Some("markdown"));
    Some(field(documentation, "value").str().unwrap().to_owned())
}

fn labels(help: &Json) -> (String, Vec<String>, usize) {
    let signature = &field(help, "signatures").array().unwrap()[0];
    (
        field(signature, "label").str().unwrap().to_owned(),
        field(signature, "parameters")
            .array()
            .unwrap()
            .iter()
            .map(|p| field(p, "label").str().unwrap().to_owned())
            .collect(),
        field(help, "activeParameter").integer().unwrap(),
    )
}

#[test]
fn hover_shows_doc_comments_on_every_declaration_kind() {
    let mut s = Session::start("hover");
    for (marker, skip, class, comment) in [
        ("fn add<", 3, "procedure", "Add twice."),
        ("fn spread(", 3, "procedure", "Spread budget."),
        (
            "const fn dot<",
            9,
            "const fn",
            "Dot product width.\n\n Indented detail.",
        ),
        ("struct Ring<", 7, "struct", "A ring of `N` words."),
        ("head: u32", 0, "field", "Write cursor."),
        ("enum Choice<", 5, "enum", "A tagged choice."),
        ("Empty,", 0, "variant", "Nothing held."),
        ("const LIMIT", 6, "constant", "Largest step."),
        ("total: u32", 0, "variable", "Running total."),
        ("fn bump(", 3, "procedure", "Bump the cursor."),
        ("r.bump(&LIMIT", 2, "procedure", "Bump the cursor."),
        ("&LIMIT)", 1, "constant", "Largest step."),
        ("&mut total, 1", 5, "variable", "Running total."),
        ("lib::step(", 5, "procedure", "Advance the counter by `k`."),
    ] {
        let text = s.hover(marker, skip);
        assert!(text.starts_with(&format!("**{class}")), "{marker}: {text}");
        assert!(
            text.contains(&format!("```\n\n{comment}")),
            "{marker}: {text}"
        );
    }
    s.finish();
}

#[test]
fn hover_leaves_out_comments_that_are_not_attached_docs() {
    let mut s = Session::start("negative");
    for (marker, skip, absent) in [
        ("fn remark(", 3, "Plain remark"),
        ("struct Plain", 7, "Module notes"),
        ("fn detached(", 3, "Detached"),
        ("fn ruled(", 3, "Ruler"),
        ("w: u32 }", 0, "Module notes"),
        ("buf: [u32; N],", 0, "Write cursor"),
        ("Full,", 0, "Nothing held"),
        ("r: Ring<4>", 0, "Running total"),
        ("fn plain(", 3, "budget"),
        ("x: &mut u32) { x += N", 0, "Add twice"),
        ("fn main(", 3, "Fill"),
    ] {
        let text = s.hover(marker, skip);
        assert!(text.starts_with("**"), "{marker}: {text}");
        assert!(text.trim_end().ends_with("```"), "{marker}: {text}");
        assert!(!text.contains(absent), "{marker}: {text}");
    }
    s.finish();
}

#[test]
fn signature_help_carries_doc_comments() {
    let mut s = Session::start("signature");
    for (tail, typed, label, comment) in [
        (
            PROC_TAIL,
            "cant add::<1, 2>(",
            "fn add<const N: u32, const M: u32>(x: &mut u32)",
            Some("Add twice."),
        ),
        (
            PROC_TAIL,
            "cant spread(",
            "fn spread(x: &mut u32)",
            Some("Spread budget."),
        ),
        (
            PROC_TAIL,
            "cant lib::step(",
            "fn step(dst: &mut u32, k: u32)",
            Some("Advance the counter by `k`."),
        ),
        (
            PROC_TAIL,
            "cant r.bump(",
            "fn bump(k: &u32)",
            Some("Bump the cursor."),
        ),
        (
            CONST_TAIL,
            "let d = dot::<1, 2>(",
            "const fn dot<const N: u32, const M: u32>(a: u32) -> u32",
            Some("Dot product width.\n\n Indented detail."),
        ),
        (PROC_TAIL, "cant plain(", "fn plain(x: &mut u32)", None),
        (PROC_TAIL, "cant remark(", "fn remark(x: &mut u32)", None),
        (
            PROC_TAIL,
            "cant detached(",
            "fn detached(x: &mut u32)",
            None,
        ),
    ] {
        let help = s.help(tail, typed);
        assert_eq!(labels(&help).0, label, "{typed}");
        assert_eq!(documentation(&help).as_deref(), comment, "{typed}");
    }
    let help = s.help(PROC_TAIL, "cant plain(");
    assert_eq!(
        help.encode(),
        r#"{"activeParameter":0,"activeSignature":0,"signatures":[{"label":"fn plain(x: &mut u32)","parameters":[{"label":"x: &mut u32"}]}]}"#
    );
    s.finish();
}

#[test]
fn turbofish_signature_help_lists_declared_const_generics() {
    let mut s = Session::start("turbofish");
    let add = "fn add<const N: u32, const M: u32>(x: &mut u32)";
    let dot = "const fn dot<const N: u32, const M: u32>(a: u32) -> u32";
    let pair = ["const N: u32", "const M: u32"];
    for (tail, typed, label, params, active, comment) in [
        (PROC_TAIL, "cant add::<", add, &pair[..], 0, "Add twice."),
        (PROC_TAIL, "cant add::<4, ", add, &pair[..], 1, "Add twice."),
        (
            PROC_TAIL,
            "cant add::<4, 2, ",
            add,
            &pair[..],
            1,
            "Add twice.",
        ),
        (
            PROC_TAIL,
            "recant add::<4, ",
            add,
            &pair[..],
            1,
            "Add twice.",
        ),
        (
            PROC_TAIL,
            "cant add::<(1 + 1), ",
            add,
            &pair[..],
            1,
            "Add twice.",
        ),
        (
            CONST_TAIL,
            "let d = dot::<",
            dot,
            &pair[..],
            0,
            "Dot product width.\n\n Indented detail.",
        ),
        (
            CONST_TAIL,
            "let d = dot::<4, ",
            dot,
            &pair[..],
            1,
            "Dot product width.\n\n Indented detail.",
        ),
        (
            PROC_TAIL,
            "cant lib::sum::<",
            "fn sum<const N: u32, const M: u32>(dst: &mut u32)",
            &pair[..],
            0,
            "Add `N` then `M`.",
        ),
        (
            PROC_TAIL,
            "cant lib::sum::<4, ",
            "fn sum<const N: u32, const M: u32>(dst: &mut u32)",
            &pair[..],
            1,
            "Add `N` then `M`.",
        ),
        (
            PROC_TAIL,
            "cant Ring::<",
            "struct Ring<const N: u32>",
            &pair[..1],
            0,
            "A ring of `N` words.",
        ),
        (
            PROC_TAIL,
            "cant Choice::<",
            "enum Choice<const N: u32>",
            &pair[..1],
            0,
            "A tagged choice.",
        ),
        (
            PROC_TAIL,
            "cant r.fill::<",
            "fn fill<const K: u32>(&mut self, k: &u32)",
            &["const K: u32"][..],
            0,
            "Fill `K` slots.",
        ),
    ] {
        let help = s.help(tail, typed);
        assert_ne!(help, Json::Null, "{typed}");
        let (shown, listed, at) = labels(&help);
        assert_eq!(shown, label, "{typed}");
        assert_eq!(listed, params, "{typed}");
        assert_eq!(at, active, "{typed}");
        assert_eq!(documentation(&help).as_deref(), Some(comment), "{typed}");
        assert_eq!(
            field(&help, "activeSignature").integer::<usize>(),
            Some(0),
            "{typed}"
        );
    }
    for typed in ["cant plain::<", "cant Plain::<", "cant total::<"] {
        assert_eq!(s.help(PROC_TAIL, typed), Json::Null, "{typed}");
    }
    let help = s.help(CONST_TAIL, "let c = arr.chunks::<");
    assert_eq!(
        help.encode(),
        r#"{"activeParameter":0,"activeSignature":0,"signatures":[{"label":"fn chunks::<K: u32>(self) -> [[T; K]; N / K]","parameters":[{"label":"K: u32"}]}]}"#
    );
    let help = s.help(CONST_TAIL, "let c = arr.slice::<1, ");
    assert_eq!(
        labels(&help),
        (
            "fn slice::<START: u32, LEN: u32>(self) -> [T; LEN]".to_owned(),
            vec!["START: u32".to_owned(), "LEN: u32".to_owned()],
            1
        )
    );
    s.finish();
}
