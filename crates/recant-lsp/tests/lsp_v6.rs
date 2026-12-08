#![doc = "LSP v6 requests and edits through the compiled stdio server."]
#[path = "../src/json.rs"]
mod json;
#[allow(dead_code)]
#[path = "ide/support.rs"]
mod support;
use json::{Json, number, object, string};
use support::*;

const URI: &str = "file:///lsp-v6/main.rc";
const LIB: &str = r#"edition "2027"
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

fn assemble(head: &str, rest: &str) -> String {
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

fn ranged(text: &str, start: usize, end: usize) -> Json {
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

fn clean(c: &mut Client) {
    c.result("textDocument/documentSymbol", doc(URI));
    assert_eq!(
        c.diagnostics.get(URI),
        Some(&Json::Array(vec![])),
        "{:?}",
        c.diagnostics
    );
}

fn action(c: &mut Client, text: &str, start: usize, only: Option<&[&str]>) -> Json {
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

fn labels(value: &Json) -> Vec<&str> {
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
fn associated_and_receiver_completion_local_and_imported() {
    let mut c = Client::start();
    c.initialize();
    c.open("file:///lsp-v6/lib.rc", LIB);
    for imported in [false, true] {
        let (head, owner) = if imported {
            (
                "edition \"2027\"\nimport \"lib.rc\" as lib\n".to_owned(),
                "lib::Point",
            )
        } else {
            (LIB.to_owned(), "Point")
        };
        for (prefix, expected, absent) in [
            (
                format!("{owner}::"),
                vec!["new", "origin", "shift", "norm2", "move_by", "ZERO"],
                vec!["x", "y"],
            ),
            (
                "p.".to_owned(),
                vec!["x", "y", "shift", "norm2", "move_by"],
                vec!["new", "origin", "ZERO"],
            ),
            (
                format!("{owner}::new(1, 2)."),
                vec!["x", "y", "shift", "norm2", "move_by"],
                vec!["new", "origin", "ZERO"],
            ),
        ] {
            let text = assemble(
                &head,
                &format!("p: {owner}\nout: u32\nfn main() {{ out += {prefix}"),
            );
            c.open(URI, &text);
            let got = c.result("textDocument/completion", at(URI, &text, text.len()));
            let names = labels(&got);
            for name in expected {
                assert!(names.contains(&name), "{prefix}: {names:?}");
            }
            for name in absent {
                assert!(!names.contains(&name), "{prefix}: {names:?}");
            }
        }
    }
    let text = "edition \"2027\"\nimport \"lib.rc\" as lib\nfn main() { lib::";
    c.open(URI, text);
    let got = c.result("textDocument/completion", at(URI, text, text.len()));
    for name in ["Point", "P", "fib"] {
        assert!(labels(&got).contains(&name), "{got:?}");
    }
    for (head, prefix) in [
        (LIB, "INFERRED."),
        (
            "edition \"2027\"\nimport \"lib.rc\" as lib\n",
            "lib::INFERRED.",
        ),
    ] {
        let text = assemble(head, &format!("out: u32\nfn main() {{ out += {prefix}"));
        c.open(URI, &text);
        let got = c.result("textDocument/completion", at(URI, &text, text.len()));
        for name in ["x", "y", "shift", "norm2"] {
            assert!(labels(&got).contains(&name), "{got:?}");
        }
    }
    c.close();
}

#[test]
fn const_call_parameter_hints_and_ground_hover() {
    let mut c = Client::start();
    c.initialize();
    c.open("file:///lsp-v6/lib.rc", LIB);
    for imported in [false, true] {
        let (head, owner, point, fib) = if imported {
            (
                "edition \"2027\"\nimport \"lib.rc\" as lib\n".to_owned(),
                "lib::Point",
                "lib::P",
                "lib::fib",
            )
        } else {
            (LIB.to_owned(), "Point", "P", "fib")
        };
        let text = assemble(
            &head,
            &format!(
                "const ASSERTED = {fib}(10)\nconst assert {owner}::new(3, 4).norm2() == 25\nout: u32\np: {owner}\nfn main() {{ out += {fib}(10) + {owner}::new(1, 2).shift(3, 4).norm2() + {point}.shift(1, 2).norm2() }}\n"
            ),
        );
        c.open(URI, &text);
        clean(&mut c);
        let hints = c.result("textDocument/inlayHint", ranged(&text, 0, text.len()));
        for (marker, expected) in [
            ("new(1, 2)", vec![(4, "x:"), (7, "y:")]),
            ("shift(3, 4)", vec![(6, "dx:"), (9, "dy:")]),
            ("shift(1, 2)", vec![(6, "dx:"), (9, "dy:")]),
        ] {
            let base = text.find(marker).unwrap();
            for (delta, label) in expected {
                let matching: Vec<_> = hints
                    .array()
                    .unwrap()
                    .iter()
                    .filter(|h| {
                        field(h, "position") == &position(&text, base + delta)
                            && field(h, "label").str() == Some(label)
                    })
                    .collect();
                assert_eq!(matching.len(), 1, "{marker} {label}: {hints:?}");
            }
        }
        assert!(!labels(&hints).contains(&"self:"));
        for (marker, value) in [
            ("fib(10)", "55"),
            ("new(3, 4)", "Point { x: 3, y: 4 }"),
            ("norm2() ==", "25"),
            ("shift(3, 4)", "Point { x: 4, y: 6 }"),
        ] {
            let hover = c.result(
                "textDocument/hover",
                at(URI, &text, text.find(marker).unwrap()),
            );
            let markdown = field(field(&hover, "contents"), "value").str().unwrap();
            assert!(markdown.contains("const fn"), "{markdown}");
            if imported && value.starts_with("Point") {
                assert!(
                    markdown.contains(&format!("{{ {}", value.split_once("{ ").unwrap().1)),
                    "{markdown}"
                );
                assert!(markdown.contains("Value:"), "{markdown}");
            } else {
                assert!(
                    markdown.contains(&format!(
                        "Value: {}{value}{}",
                        char::from(96),
                        char::from(96)
                    )),
                    "{marker}: {markdown}"
                );
            }
        }
    }
    let text = assemble(
        LIB,
        "const fn nonground(x: u32, y: u32) -> Point { Point::new(x, y).shift(x, y) }\nout: u32\nfn main() { out += fib(10) }\n",
    );
    c.open(URI, &text);
    clean(&mut c);
    let hints = c.result(
        "textDocument/inlayHint",
        ranged(
            &text,
            text.find("nonground").unwrap(),
            text.find("out:").unwrap(),
        ),
    );
    assert!(
        !labels(&hints).contains(&"x:") && !labels(&hints).contains(&"y:"),
        "{hints:?}"
    );
    for marker in ["fib(n - 1)", "new(x, y)", "shift(x, y)"] {
        let hover = c.result(
            "textDocument/hover",
            at(URI, &text, text.find(marker).unwrap()),
        );
        assert!(!hover.encode().contains("Value:"), "{marker}: {hover:?}");
    }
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
fn checked_field_shorthand_and_ambiguous_single_field() {
    let mut c = Client::start();
    c.initialize();
    let text = "edition \"2027\"\nstruct Point { x: u32, y: u32 }\nstruct Wrap { x: u32 }\nconst fn point(x: u32, y: u32) -> Point { Point { x: x, y: y } }\nconst fn wrap(x: u32) -> Wrap { Wrap { x: x } }\nfn main() {}\n";
    c.open(URI, text);
    clean(&mut c);
    let start = text.find("x: x, y").unwrap();
    for only in [
        None,
        Some(&[""][..]),
        Some(&["refactor"][..]),
        Some(&["refactor.rewrite"][..]),
    ] {
        let got = action(&mut c, text, start, only);
        let shorthand = got
            .array()
            .unwrap()
            .iter()
            .find(|a| field(a, "title").str() == Some("Use struct field shorthand"))
            .unwrap();
        let next = apply(text, field(field(field(shorthand, "edit"), "changes"), URI));
        assert!(next.contains("Point { x, y: y }"));
        recant_syntax::parse_checked(&next).unwrap();
        c.open(URI, &next);
        clean(&mut c);
        assert!(
            !action(&mut c, &next, start, Some(&["refactor.rewrite"]))
                .encode()
                .contains("Use struct field shorthand")
        );
        c.open(URI, text);
    }
    for only in ["quickfix", "source.organizeImports"] {
        assert!(
            !action(&mut c, text, start, Some(&[only]))
                .encode()
                .contains("Use struct field shorthand")
        );
    }
    let ambiguous = text.rfind("x: x").unwrap();
    assert!(
        !action(&mut c, text, ambiguous, None)
            .encode()
            .contains("Use struct field shorthand")
    );
    c.close();
}

#[test]
fn ground_values_skip_runtime_shadowing_generics_and_unbounded_calls() {
    let mut c = Client::start();
    c.initialize();
    let text = r#"edition "2027"
const N = 10
const fn fib(n: u32) -> u32 { if n < 2 { return n }; fib(n - 1) + fib(n - 2) }
const fn global() -> u32 { N }
const fn sum(a: [u32; 2]) -> u32 { a[0] + a[1] }
const fn sized<const K: u32>(x: u32) -> u32 { x + K }
const fn recurse(x: u32) -> u32 { recurse(x) }
const fn generic<const K: u32>(x: u32) -> u32 { sized::<K>(x) }
out: u32
fn use_runtime(N: u32) { out += fib(N) + global() }
fn main() { out += fib(10) + sized::<3>(4) + sum([3, 4]) + fib(if true { 4 } else { 5 }) }
"#;
    c.open(URI, text);
    for (marker, value) in [
        ("fib(10)", "55"),
        ("sized::<3>(4)", "7"),
        ("global() }", "10"),
        ("sum([3, 4])", "7"),
        ("fib(if true", "3"),
    ] {
        let hover = c.result(
            "textDocument/hover",
            at(URI, text, text.find(marker).unwrap()),
        );
        assert!(
            hover.encode().contains(&format!(
                "Value: {}{value}{}",
                char::from(96),
                char::from(96)
            )),
            "{hover:?}"
        );
    }
    for marker in ["fib(N)", "sized::<K>(x)", "recurse(x) }"] {
        let hover = c.result(
            "textDocument/hover",
            at(URI, text, text.find(marker).unwrap()),
        );
        assert!(!hover.encode().contains("Value:"), "{marker}: {hover:?}");
    }
    let text = "edition \"2027\"\nconst fn spin() -> u32 { while true {} 0 }\nout: u32\nfn main() { out += spin() }\n";
    c.open(URI, text);
    let hover = c.result(
        "textDocument/hover",
        at(URI, text, text.rfind("spin()").unwrap()),
    );
    assert!(!hover.encode().contains("Value:"), "{hover:?}");
    c.close();
}

#[test]
fn runtime_dot_receiver_hints_and_constant_receiver_completion() {
    let mut c = Client::start();
    c.initialize();
    c.open("file:///lsp-v6/lib.rc", LIB);
    for imported in [false, true] {
        let (head, owner, constant) = if imported {
            (
                "edition \"2027\"\nimport \"lib.rc\" as lib\n",
                "lib::Point",
                "lib::P",
            )
        } else {
            (LIB, "Point", "P")
        };
        let text = assemble(
            head,
            &format!("p: {owner}\nout: u32\nfn main() {{ out += p.shift(1, 2).norm2() }}\n"),
        );
        c.open(URI, &text);
        let hints = c.result("textDocument/inlayHint", ranged(&text, 0, text.len()));
        let base = text.find("shift(1, 2)").unwrap();
        for (delta, label) in [(6, "dx:"), (9, "dy:")] {
            assert!(
                hints
                    .array()
                    .unwrap()
                    .iter()
                    .any(|h| field(h, "position") == &position(&text, base + delta)
                        && field(h, "label").str() == Some(label)),
                "{hints:?}"
            );
        }
        let text = assemble(head, &format!("out: u32\nfn main() {{ out += {constant}."));
        c.open(URI, &text);
        let got = c.result("textDocument/completion", at(URI, &text, text.len()));
        let names = labels(&got);
        for name in ["x", "y", "shift", "norm2", "move_by"] {
            assert!(names.contains(&name), "{names:?}");
        }
        for name in ["new", "origin", "ZERO"] {
            assert!(!names.contains(&name), "{names:?}");
        }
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
