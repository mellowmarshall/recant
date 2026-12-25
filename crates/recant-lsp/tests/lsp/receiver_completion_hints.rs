#![doc = "Associated/receiver completion, parameter hints, ground hover, and field shorthand."]

use crate::protocol::*;
use crate::range_formatting::{LIB, URI, action, assemble, clean, labels, ranged};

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
