#![doc = "Range formatting, organize-imports idempotence, and CRLF hunk splicing over stdio."]

use crate::json::{Json, number, object, string};
use crate::protocol::*;

pub(crate) const URI: &str = "file:///lsp-v6/main.rc";
pub(crate) const LIB: &str = r#"edition "2027"
struct Point { x: u32, y: u32 }
const P: Point = Point::new(3, 4)
const INFERRED = Point::new(3, 4)
const fn fib(n: u32) -> u32 { if n < 2 { return n }; fib(n - 1) + fib(n - 2) }
impl Point {
 const ZERO = 0
 const fn new(x: u32, y: u32) -> Self { Self { x: x, y: y } }
 const fn origin() -> Self { Self { x: 0, y: 0 } }
 const fn shift(mut self, dx: u32, dy: u32) -> Self { self.x += dx; self.y += dy; self }
 const fn norm2(self) -> u32 { self.x * self.x + self.y * self.y }
 fn move_by(&mut self, dx: u32) { self.x += dx }
}
"#;

pub(crate) fn assemble(head: &str, rest: &str) -> String {
    if let Some((declarations, implementation)) = head.split_once("impl Point") {
        let split = rest.find("fn main").unwrap();
        format!(
            "{declarations}{}impl Point{implementation}{}",
            &rest[..split],
            &rest[split..]
        )
    } else {
        format!("{head}{rest}")
    }
}

pub(crate) fn ranged(text: &str, start: usize, end: usize) -> Json {
    let mut p = doc(URI);
    put(
        &mut p,
        "range",
        object([
            ("start", position(text, start)),
            ("end", position(text, end)),
        ]),
    );
    p
}

fn options(p: &mut Json) {
    put(
        p,
        "options",
        object([("tabSize", number(2)), ("insertSpaces", Json::Bool(true))]),
    );
}

pub(crate) fn clean(c: &mut Client) {
    c.result("textDocument/documentSymbol", doc(URI));
    assert_eq!(
        c.diagnostics.get(URI),
        Some(&Json::Array(vec![])),
        "{:?}",
        c.diagnostics
    );
}

pub(crate) fn action(c: &mut Client, text: &str, start: usize, only: Option<&[&str]>) -> Json {
    let mut p = ranged(text, start, start);
    let mut context = object([("diagnostics", Json::Array(vec![]))]);
    if let Some(only) = only {
        put(
            &mut context,
            "only",
            Json::Array(only.iter().map(|k| string(*k)).collect()),
        );
    }
    put(&mut p, "context", context);
    c.result("textDocument/codeAction", p)
}

pub(crate) fn labels(value: &Json) -> Vec<&str> {
    value
        .array()
        .unwrap()
        .iter()
        .map(|v| field(v, "label").str().unwrap())
        .collect()
}

#[test]
fn range_formatting_capabilities_and_validation_over_stdio() {
    let mut c = Client::start();
    let init = c.initialize();
    let caps = field(&init, "capabilities");
    assert_eq!(
        field(caps, "documentRangeFormattingProvider"),
        &Json::Bool(true)
    );
    assert_eq!(
        field(field(caps, "completionProvider"), "triggerCharacters"),
        &Json::Array(vec![string("."), string(":")])
    );
    let text = "edition \"2027\"\nx: u32\nfn main() {\n x+=1\n x+=2\n}\n";
    c.open(URI, text);
    let start = text.find(" x+=1").unwrap();
    let end = text.find(" x+=2").unwrap();
    let mut p = ranged(text, start, end);
    options(&mut p);
    let edits = c.result("textDocument/rangeFormatting", p.clone());
    assert_eq!(edits.array().unwrap().len(), 1, "{edits:?}");
    let next = apply(text, &edits);
    assert_eq!(&next[..start], &text[..start]);
    assert!(next.ends_with(" x+=2\n}\n"), "{next}");
    assert!(next.contains("x += 1"));
    recant_syntax::parse_checked(&next).unwrap();
    c.open(URI, &next);
    assert_eq!(
        c.result("textDocument/rangeFormatting", p),
        Json::Array(vec![])
    );
    let mut p = ranged(text, end, start);
    options(&mut p);
    invalid(&c.request("textDocument/rangeFormatting", p));
    let mut p = ranged(text, 0, text.len());
    options(&mut p);
    put(
        &mut p,
        "options",
        object([("tabSize", number(0)), ("insertSpaces", Json::Bool(true))]),
    );
    invalid(&c.request("textDocument/rangeFormatting", p));
    for range in [
        Json::Null,
        object([]),
        object([("start", position(text, 0))]),
        object([
            (
                "start",
                object([("line", number(-1)), ("character", number(0))]),
            ),
            ("end", position(text, 0)),
        ]),
    ] {
        let mut p = doc(URI);
        options(&mut p);
        put(&mut p, "range", range);
        invalid(&c.request("textDocument/rangeFormatting", p));
    }
    let formatted = recant_fmt::format_str(text).unwrap();
    c.open(URI, &formatted);
    let mut p = ranged(&formatted, 0, formatted.len());
    options(&mut p);
    assert_eq!(
        c.result("textDocument/rangeFormatting", p),
        Json::Array(vec![])
    );
    c.open(URI, "edition \"2027\"\nfn main( {");
    let mut p = ranged("", 0, 0);
    options(&mut p);
    assert_eq!(
        c.result("textDocument/rangeFormatting", p),
        Json::Array(vec![])
    );
    c.close();
}

#[test]
fn organize_imports_filters_comments_dedup_and_idempotence() {
    let mut c = Client::start();
    c.initialize();
    c.open("file:///lsp-v6/z.rc", "edition \"2027\"\nconst Z = 3\n");
    c.open("file:///lsp-v6/a.rc", "edition \"2027\"\nconst A = 1\n");
    let text = "edition \"2027\"\nimport \"z.rc\" as z;\nimport \"std/bits.rc\" as bits;\nimport \"a.rc\" as a;\nimport \"z.rc\" as z;\nfn main() {}\n";
    c.open(URI, text);
    for only in [
        None,
        Some(&[][..]),
        Some(&[""][..]),
        Some(&["source"][..]),
        Some(&["source.organizeImports"][..]),
    ] {
        let got = action(&mut c, text, 0, only);
        let organize = got
            .array()
            .unwrap()
            .iter()
            .find(|a| field(a, "title").str() == Some("Organize imports"))
            .unwrap_or_else(|| panic!("{got:?}"));
        let next = apply(text, field(field(field(organize, "edit"), "changes"), URI));
        assert_eq!(
            next,
            "edition \"2027\"\nimport \"std/bits.rc\" as bits;\nimport \"a.rc\" as a;\nimport \"z.rc\" as z;\nfn main() {}\n"
        );
        c.open(URI, &next);
        clean(&mut c);
        assert!(
            action(&mut c, &next, 0, Some(&["source"]))
                .array()
                .unwrap()
                .is_empty()
        );
        c.open(URI, text);
    }
    for only in ["quickfix", "refactor.rewrite"] {
        assert!(
            !action(&mut c, text, 0, Some(&[only]))
                .encode()
                .contains("Organize imports")
        );
    }
    for text in [
        text.replace("import \"a.rc\"", "// keep this note\nimport \"a.rc\""),
        text.replace(" as bits;", " as bits; // attached note"),
        "edition \"2027\"\nimport \"z.rc\" as z;\nimport \"a.rc\" as a; // documents a\nfn main() {}\n"
            .to_owned(),
    ] {
        c.open(URI, &text);
        assert!(
            !action(&mut c, &text, 0, None)
                .encode()
                .contains("Organize imports")
        );
    }
    c.close();
}

#[test]
fn range_formatting_utf16_line_hunks_and_safe_splice() {
    let mut c = Client::start();
    c.initialize();
    let text = "edition \"2027\"\n// 🧪 selection\nx: u32\nfn main() {\n x+=1\n\n x+=2\n}\n";
    c.open(URI, text);
    let first = text.find(" x+=1").unwrap();
    let last = text.find(" x+=2").unwrap();
    let mut p = ranged(text, first, last + 2);
    options(&mut p);
    let got = c.result("textDocument/rangeFormatting", p);
    let next = apply(text, &got);
    assert_eq!(&next[..first], &text[..first]);
    assert!(next.contains("x += 1") && next.contains("x += 2"), "{next}");
    recant_syntax::parse_checked(&next).unwrap();
    c.open(URI, &next);
    let mut p = ranged(&next, first, next.find("x += 2").unwrap() + 1);
    options(&mut p);
    assert_eq!(
        c.result("textDocument/rangeFormatting", p),
        Json::Array(vec![])
    );
    let mut p = ranged(&next, 0, 0);
    options(&mut p);
    put(
        &mut p,
        "range",
        object([
            (
                "start",
                object([("line", number(1)), ("character", number(4))]),
            ),
            (
                "end",
                object([("line", number(1)), ("character", number(4))]),
            ),
        ]),
    );
    invalid(&c.request("textDocument/rangeFormatting", p));
    let inline = "edition \"2027\"\nx: u32\nfn main() {x+=1}\n";
    c.open(URI, inline);
    let start = inline.find("fn main").unwrap();
    let mut p = ranged(inline, start, inline.len());
    options(&mut p);
    let edits = c.result("textDocument/rangeFormatting", p);
    let next = apply(inline, &edits);
    assert!(next.starts_with(&inline[..start]));
    recant_syntax::parse_checked(&next).unwrap();
    c.open(URI, &next);
    let mut p = ranged(&next, start, next.len());
    options(&mut p);
    assert_eq!(
        c.result("textDocument/rangeFormatting", p),
        Json::Array(vec![])
    );
    c.close();
}

#[test]
fn range_formatting_crlf_with_blank_line_changes() {
    let mut c = Client::start();
    c.initialize();
    let text = "edition \"2027\"\r\nx: u32\r\nfn main() {\r\n x+=1\r\n x+=2\r\n}\r\nfn other() {\r\n x+=3\r\n}\r\n";
    let formatted = recant_fmt::format_str(text).unwrap();
    assert_ne!(
        formatted.lines().filter(|line| line.is_empty()).count(),
        text.lines().filter(|line| line.is_empty()).count(),
        "{formatted}"
    );
    let range = |start: u32, end: u32, character: u32| {
        let mut p = doc(URI);
        put(
            &mut p,
            "range",
            object([
                (
                    "start",
                    object([("line", number(start)), ("character", number(0))]),
                ),
                (
                    "end",
                    object([("line", number(end)), ("character", number(character))]),
                ),
            ]),
        );
        options(&mut p);
        p
    };
    let line = |start: u32, end: u32| range(start, end, 0);
    c.open(URI, text);
    let edits = c.result("textDocument/rangeFormatting", line(3, 4));
    assert_eq!(edits.array().unwrap().len(), 1, "{edits:?}");
    let next = apply(text, &edits);
    let before: Vec<_> = text.split_inclusive('\n').collect();
    let after: Vec<_> = next.split_inclusive('\n').collect();
    assert_eq!(before.len(), after.len(), "{next:?}");
    for (index, (old, new)) in before.iter().zip(&after).enumerate() {
        if index == 3 {
            assert_eq!(new.trim(), "x += 1", "{next:?}");
        } else {
            assert_eq!(old, new, "line {index}: {next:?}");
        }
    }
    recant_syntax::parse_checked(&next).unwrap();
    c.open(URI, &next);
    assert_eq!(
        c.result("textDocument/rangeFormatting", line(3, 4)),
        Json::Array(vec![])
    );
    let open = "edition \"2027\"\r\nx: u32\r\nfn main() {\r\n x+=1\r\n}";
    c.open(URI, open);
    let edits = c.result("textDocument/rangeFormatting", range(4, 4, 1));
    let next = apply(open, &edits);
    assert_eq!(next, format!("{open}\n"), "{edits:?}");
    c.open(URI, "edition \"2027\"\nx: u32\nfn main() {\n  x += 1\n}");
    let edits = c.result("textDocument/rangeFormatting", range(4, 4, 1));
    assert_eq!(edits.array().unwrap().len(), 1, "{edits:?}");
    c.close();
}
