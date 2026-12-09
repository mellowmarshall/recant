#![doc = "LSP hygiene over stdio: no `local` hints outside the brace edition, no `: u32` hint on word-typed boolean arithmetic, tuple hover without internal record names, and byte-string split hints through the compiler's escape decoder."]
#[path = "../src/json.rs"]
mod json;
#[allow(dead_code)]
#[path = "ide/support.rs"]
mod support;
use json::object;
use support::*;

const URI: &str = "file:///lsp-v22/main.rc";

const HEAD: &str = "edition \"2027\"\na: u32\nb: u32\ns: i32\nflag: bool\ng: bool\nout: u32\n";

const SCALARS: [&str; 6] = ["bool", "u8", "u16", "u32", "i32", "u64"];

const WORDS: [&str; 12] = [
    "(a < 4) + 1",
    "(a < 4) * 2",
    "(a < 4) + (b < 4)",
    "(a < 4) - (b < 4)",
    "!(a < 4) + 1",
    "(a == b) ^ 2",
    "(a < 4) & 2",
    "~(a < 4)",
    "-(a < 4)",
    "(a < 4) << 1",
    "(flag == g) + 1",
    "((a < 4) + 1) * 2",
];

const PREDICATES: [&str; 2] = ["(a == b) ^ 1", "(a < 4) & 1"];

const KEPT: [(&str, Option<&str>, &str); 14] = [
    ("1 + 2", Some("u32"), "u32"),
    ("7", Some("u32"), "u32"),
    ("a + 1", Some("u32"), "u32"),
    ("1 + a", Some("u32"), "u32"),
    ("a * b", Some("u32"), "u32"),
    ("s", Some("i32"), "i32"),
    ("s + 1", Some("i32"), "i32"),
    ("a < 4", Some("bool"), "bool"),
    ("(a < 4) | (b < 4)", Some("bool"), "bool"),
    ("flag ^ g", Some("bool"), "bool"),
    ("flag ^ 1", Some("bool"), "bool"),
    ("(a < 4) && (b < 4) + 1", Some("bool"), "bool"),
    ("(a < 4) as u32", None, "u32"),
    ("((a < 4) as u32) + 1", None, "u32"),
];

fn with(lets: &str) -> String {
    format!("{HEAD}fn main() {{ with {{ {lets} }} {{ out ^= 1 }} }}\n")
}

fn local(expr: &str) -> String {
    format!("{HEAD}fn main() {{ local q = {expr} {{ out ^= 1 }} delocal q = {expr} }}\n")
}

fn function(body: &str) -> String {
    named("", body)
}

fn named(decl: &str, body: &str) -> String {
    format!(
        "edition \"2027\"\n{decl}\nconst fn f(x: u32) -> u32 {{ {body}; x }}\nout: u32\nfn main() {{ out += f(1) }}\n"
    )
}

fn constant(decl: &str) -> String {
    format!("edition \"2027\"\n{decl}\nout: u32\nfn main() {{ out += 1 }}\n")
}

fn accepted(text: &str, name: &str) -> Vec<&'static str> {
    SCALARS
        .into_iter()
        .filter(|ty| checks(&typed(text, name, ty)))
        .collect()
}

fn each_checks(text: &str, found: &[(usize, String)]) {
    for hint in found {
        assert!(
            checks(&annotated(text, std::slice::from_ref(hint))),
            "{text}: {hint:?}"
        );
    }
    assert!(checks(&annotated(text, found)), "{text}");
}

fn detail(c: &mut Client, text: &str, offset: usize) -> String {
    c.open(URI, text);
    let note = hover(c, text, offset);
    assert!(!note.contains('$'), "{text}: {note}");
    note.lines().next().unwrap().to_owned()
}

fn checks(text: &str) -> bool {
    recant_syntax::parse_checked(text).is_ok()
}

fn hover(c: &mut Client, text: &str, offset: usize) -> String {
    let result = c.result("textDocument/hover", at(URI, text, offset));
    field(field(&result, "contents"), "value")
        .str()
        .unwrap()
        .to_owned()
}

fn hints(c: &mut Client, text: &str) -> Vec<(usize, String)> {
    c.open(URI, text);
    let mut params = doc(URI);
    put(
        &mut params,
        "range",
        object([
            ("start", position(text, 0)),
            ("end", position(text, text.len())),
        ]),
    );
    c.result("textDocument/inlayHint", params)
        .array()
        .unwrap()
        .iter()
        .map(|hint| {
            (
                byte(text, field(hint, "position")),
                field(hint, "label").str().unwrap().to_owned(),
            )
        })
        .filter(|(_, label)| label.starts_with(": "))
        .collect()
}

fn annotated(text: &str, hints: &[(usize, String)]) -> String {
    let mut out = text.to_owned();
    for (offset, label) in hints.iter().rev() {
        out.insert_str(*offset, label);
    }
    out
}

fn after(text: &str, name: &str) -> usize {
    ["let", "local"]
        .iter()
        .find_map(|keyword| {
            let binding = format!("{keyword} {name} =");
            text.find(&binding).map(|at| at + binding.len() - 2)
        })
        .unwrap()
}

fn typed(text: &str, name: &str, ty: &str) -> String {
    annotated(text, &[(after(text, name), format!(": {ty}"))])
}

fn client() -> Client {
    let mut c = Client::start();
    c.initialize();
    c
}

#[test]
fn legacy_local_bindings_take_no_hint() {
    let mut c = client();
    let body = "u32 a\nu32 out\nprocedure main\n  local t = a < 4 do out += 1 delocal t = a < 4;\n  with let p = a < 4 do out += 1 end;\n  local u = a + 1 do out += 1 delocal u = a + 1\n";
    for text in [body.to_owned(), format!("edition \"2026\"\n{body}")] {
        assert!(checks(&text), "{text}");
        for name in ["t", "u"] {
            for ty in SCALARS {
                assert!(!checks(&typed(&text, name, ty)), "{name}: {ty}");
            }
        }
        let found = hints(&mut c, &text);
        assert_eq!(found, [(after(&text, "p"), ": bool".to_owned())], "{text}");
        each_checks(&text, &found);
        for (name, ty) in [("t", "bool"), ("p", "bool"), ("u", "u32")] {
            let note = detail(&mut c, &text, after(&text, name) - 1);
            assert_eq!(note, format!("**variable · {ty}**"), "{name}");
        }
    }
}

#[test]
fn brace_edition_local_and_let_bindings_keep_their_hints() {
    let mut c = client();
    let text = format!(
        "{HEAD}fn main() {{ local t = a < 4 {{ with {{ let p = a + 1; let r = s }} {{ out ^= 1 }} }} delocal t = a < 4 }}\n"
    );
    assert!(checks(&text), "{text}");
    let found = hints(&mut c, &text);
    let expected: Vec<_> = [("t", "bool"), ("p", "u32"), ("r", "i32")]
        .iter()
        .map(|(name, ty)| (after(&text, name), format!(": {ty}")))
        .collect();
    assert_eq!(found, expected);
    each_checks(&text, &found);
}

#[test]
fn word_typed_boolean_arithmetic_takes_no_hint() {
    let mut c = client();
    for expr in WORDS {
        for text in [with(&format!("let q = {expr}")), local(expr)] {
            assert!(checks(&text), "{text}");
            assert_eq!(accepted(&text, "q"), [""; 0], "{text}");
            assert_eq!(hints(&mut c, &text), [], "{text}");
            let note = detail(&mut c, &text, after(&text, "q") - 1);
            assert_eq!(note, "**variable · word**", "{text}");
        }
    }
    for expr in PREDICATES {
        for text in [with(&format!("let q = {expr}")), local(expr)] {
            assert!(checks(&text), "{text}");
            assert_eq!(accepted(&text, "q"), ["bool"], "{text}");
            assert_eq!(hints(&mut c, &text), [], "{text}");
        }
    }
    let mixed = with("let q = (a < 4) + 1; let v = a + 1; let k = a < 4; let n = 1 + 2");
    assert!(checks(&mixed));
    let found = hints(&mut c, &mixed);
    let expected: Vec<_> = [("v", "u32"), ("k", "bool"), ("n", "u32")]
        .iter()
        .map(|(name, ty)| (after(&mixed, name), format!(": {ty}")))
        .collect();
    assert_eq!(found, expected);
    each_checks(&mixed, &found);
}

#[test]
fn concrete_runtime_bindings_keep_hints_that_check() {
    let mut c = client();
    for (expr, hint, ty) in KEPT {
        for text in [with(&format!("let q = {expr}")), local(expr)] {
            assert!(checks(&text), "{text}");
            assert!(accepted(&text, "q").contains(&ty), "{text}");
            let found = hints(&mut c, &text);
            let expected: Vec<_> = hint
                .map(|ty| (after(&text, "q"), format!(": {ty}")))
                .into_iter()
                .collect();
            assert_eq!(found, expected, "{text}");
            each_checks(&text, &found);
        }
    }
}

#[test]
fn const_fn_tuple_bindings_hover_as_their_tuple_type() {
    let mut c = client();
    for (body, name, shape) in [
        ("let t = (x, 1 as u8)", "t", Some("(u32, u8)")),
        ("let t = (x < 2, 1 as u8)", "t", Some("(bool, u8)")),
        ("let t = (1, 2)", "t", Some("(u32, u32)")),
        (
            "let one = [1 as u8, 2]; let t = (one, one)",
            "t",
            Some("([u8; 2], [u8; 2])"),
        ),
        (
            "let t = ((x < 2, 1 as u8), 2 as u16)",
            "t",
            Some("((bool, u8), u16)"),
        ),
        ("let t: (u32, u8) = (x, 1)", "t", Some("(u32, u8)")),
        ("let t: (u32,\n  u8) = (x, 1)", "t", Some("(u32, u8)")),
        (
            "let t: ((bool, u8), u16) = ((true, 1), 2)",
            "t",
            Some("((bool, u8), u16)"),
        ),
        ("let s = (x, 1 as u8); let t = s", "t", Some("(u32, u8)")),
        (
            "let s = (x, (x, 1 as u8)); let t = s.1",
            "t",
            Some("(u32, u8)"),
        ),
        (
            "let s = (x, x); let t = (s, s)",
            "t",
            Some("((u32, u32), (u32, u32))"),
        ),
        ("let t = (b\"ab\", b\"cd\")", "t", None),
        ("let t = (t, 1 as u8)", "t", None),
        (
            "let t = b\"abcd\".split_first()",
            "t",
            Some("(u8, [u8; 3])"),
        ),
        ("let t = b\"abcd\".split_last()", "t", Some("([u8; 3], u8)")),
        (
            "let t = b\"abcd\".split_at::<1>()",
            "t",
            Some("([u8; 1], [u8; 3])"),
        ),
    ] {
        let text = function(body);
        if !body.contains("(t, 1") {
            assert!(checks(&text), "{text}");
        }
        let at = text.find(&format!("let {name}")).unwrap() + 4;
        let expected = match shape {
            Some(shape) => format!("**variable · {shape}**"),
            None => "**variable**".to_owned(),
        };
        assert_eq!(detail(&mut c, &text, at), expected, "{body}");
        if let Some(shape) = shape.filter(|_| !body.contains("let t:")) {
            let found = hints(&mut c, &text);
            assert!(found.contains(&(at + 1, format!(": {shape}"))), "{body}");
            each_checks(&text, &found);
        }
    }
}

#[test]
fn destructured_and_projected_tuple_bindings_hover_without_internal_names() {
    let mut c = client();
    for (body, expected) in [
        (
            "let (inner, n) = ((1 as u8, true), 2 as u16)",
            [("inner", "(u8, bool)"), ("n", "u16")],
        ),
        (
            "let s = (x, 1 as u8); let (inner, n) = (s, 2 as u16)",
            [("inner", "(u32, u8)"), ("n", "u16")],
        ),
        (
            "let s: ((bool, u8), u16) = ((true, 1), 2); let (inner, n) = s",
            [("inner", "(bool, u8)"), ("n", "u16")],
        ),
        (
            "let (inner, n) = b\"abcd\".split_at::<2>()",
            [("inner", "[u8; 2]"), ("n", "[u8; 2]")],
        ),
    ] {
        let text = function(body);
        assert!(checks(&text), "{text}");
        for (name, shape) in expected {
            let at = text
                .find(&format!("{name},"))
                .or(text.find(&format!("{name})")));
            let note = detail(&mut c, &text, at.unwrap());
            assert_eq!(note, format!("**variable · {shape}**"), "{body}: {name}");
        }
    }
    let text = function("let s = (x, (x, 1 as u8)); let k = s.1.0");
    assert!(checks(&text));
    let field = text.find("s.1").unwrap() + 2;
    assert_eq!(detail(&mut c, &text, field), "**field · (u32, u8)**");
}

#[test]
fn const_tuple_declarations_hover_as_their_tuple_type() {
    let mut c = client();
    for (decl, shape) in [
        ("const PAIR = (1 as u32, 2 as u8)", Some("(u32, u8)")),
        ("const PAIR = (1, 2)", Some("(u32, u32)")),
        (
            "const PAIR = ((true, 1 as u8), 2 as u16)",
            Some("((bool, u8), u16)"),
        ),
        ("const PAIR: (u32, u8) = (1, 2)", Some("(u32, u8)")),
        (
            "const PAIR: ((bool, u8), u16) = ((true, 1), 2)",
            Some("((bool, u8), u16)"),
        ),
        (
            "const PAIR: ([u8; 2], [u8; 2]) = (b\"ab\", b\"cd\")",
            Some("([u8; 2], [u8; 2])"),
        ),
        (
            "const PAIR = (b\"ab\", b\"cd\")",
            Some("([u8; 2], [u8; 2])"),
        ),
        ("const PAIR = (1, -2)", None),
    ] {
        let text = constant(decl);
        assert!(checks(&text), "{text}");
        let expected = match shape {
            Some(shape) => format!("**constant · {shape}**"),
            None => "**constant**".to_owned(),
        };
        assert_eq!(
            detail(&mut c, &text, text.find("PAIR").unwrap()),
            expected,
            "{decl}"
        );
        let outline = c.result("textDocument/documentSymbol", doc(URI)).encode();
        assert!(!outline.contains('$'), "{outline}");
    }
    let scalar = constant("const N: u8 = 3");
    assert_eq!(
        detail(&mut c, &scalar, scalar.find('N').unwrap()),
        "**constant · u8**"
    );
}

#[test]
fn byte_string_splits_size_through_the_compiler_escape_decoder() {
    let mut c = client();
    for (literal, length) in [
        (r#"b"abc""#, 3),
        (r#"b"\x01ab""#, 3),
        (r#"b"\x41\x42""#, 2),
        (r#"b"\n\r\t\0""#, 4),
        (r#"b"\"\\""#, 2),
        (r#"b"\\x41""#, 4),
        (r#"b"\\\"\x00a""#, 4),
    ] {
        assert_eq!(
            recant_syntax::decode_byte_string(literal).map(|b| b.len()),
            Some(length)
        );
        let rest = length - 1;
        for (method, shape) in [
            ("split_first()", format!("(u8, [u8; {rest}])")),
            ("split_last()", format!("([u8; {rest}], u8)")),
            ("split_at::<1>()", format!("([u8; 1], [u8; {rest}])")),
        ] {
            for text in [
                function(&format!("let t = {literal}.{method}")),
                named(
                    &format!("const B = {literal}"),
                    &format!("let t = B.{method}"),
                ),
            ] {
                assert!(checks(&text), "{text}");
                let found = hints(&mut c, &text);
                assert!(
                    found.contains(&(after(&text, "t"), format!(": {shape}"))),
                    "{text}: {found:?}"
                );
                each_checks(&text, &found);
                assert!(!checks(&typed(
                    &text,
                    "t",
                    &shape.replace(&format!("; {rest}]"), "; 9]")
                )));
            }
        }
    }
    for literal in [
        r#"b"\qab""#,
        r#"b"\xZZ""#,
        r#"b"\x4""#,
        r#"b"ab"#,
        r#"b"a\""#,
    ] {
        assert_eq!(
            recant_syntax::decode_byte_string(literal),
            None,
            "{literal}"
        );
        for method in ["split_first()", "split_last()", "split_at::<1>()"] {
            for text in [
                function(&format!("let t = {literal}.{method}")),
                named(
                    &format!("const B = {literal}"),
                    &format!("let t = B.{method}"),
                ),
            ] {
                assert!(!checks(&text), "{text}");
                assert_eq!(hints(&mut c, &text), [], "{text}");
            }
        }
    }
    let alive = function("let t = b\"ab\".split_first()");
    assert_eq!(
        hints(&mut c, &alive),
        [(after(&alive, "t"), ": (u8, [u8; 1])".to_owned())]
    );
}
