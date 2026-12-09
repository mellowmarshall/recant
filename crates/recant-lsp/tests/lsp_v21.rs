#![doc = "Runtime boolean `let` and `local` bindings over stdio: `: bool` inlay hints that `recant check` accepts, `bool` hover, and no hint where no annotation checks."]
#[path = "../src/json.rs"]
mod json;
#[allow(dead_code)]
#[path = "ide/support.rs"]
mod support;
use json::{Json, object};
use support::*;

const URI: &str = "file:///lsp-v21/main.rc";

const HEAD: &str =
    "edition \"2027\"\na: u32\nb: u32\ns: i32\nw: u64\nflag: bool\ng: bool\nout: u32\n";

const BOOLEANS: [&str; 24] = [
    "a < 4",
    "a <= 4",
    "a > 4",
    "a >= 4",
    "a == 4",
    "a != 4",
    "s <$ 4",
    "s <=$ 4",
    "s >$ 4",
    "s >=$ 4",
    "w < 4",
    "a < 4 && b < 2",
    "a < 4 || b < 2",
    "!flag",
    "!!flag",
    "!(a < 4)",
    "(a < 4)",
    "((a < 4) && flag)",
    "flag",
    "flag & g",
    "flag == g",
    "1 < 2 as u8",
    "a as bool",
    "(a < 4) as bool",
];

const INTEGERS: [(&str, Option<&str>, &str); 8] = [
    ("a + 1", Some("u32"), "u32"),
    ("~a", Some("u32"), "u32"),
    ("a", Some("u32"), "u32"),
    ("s", Some("i32"), "i32"),
    ("(a < 4) as u32", None, "u32"),
    ("(!flag) as u8", None, "u8"),
    ("flag as u32", None, "u32"),
    ("a as u8", None, "u8"),
];

fn with(lets: &str) -> String {
    format!("{HEAD}fn main() {{ with {{ {lets} }} {{ out ^= 1 }} }}\n")
}

fn local(expr: &str) -> String {
    format!("{HEAD}fn main() {{ local q = {expr} {{ out ^= 1 }} delocal q = {expr} }}\n")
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
fn runtime_boolean_bindings_hint_and_hover_as_bool() {
    let mut c = client();
    for expr in BOOLEANS {
        for text in [with(&format!("let q = {expr}")), local(expr)] {
            assert!(checks(&text), "{text}");
            let found = hints(&mut c, &text);
            assert_eq!(found, [(after(&text, "q"), ": bool".to_owned())], "{text}");
            assert!(checks(&annotated(&text, &found)), "{text}");
            assert!(!checks(&typed(&text, "q", "u32")), "{text}");
            let note = hover(&mut c, &text, after(&text, "q") - 1);
            assert!(note.starts_with("**variable · bool**"), "{text}: {note}");
        }
    }
}

#[test]
fn runtime_integer_bindings_keep_their_hints_and_hover() {
    let mut c = client();
    for (expr, hint, ty) in INTEGERS {
        for text in [with(&format!("let q = {expr}")), local(expr)] {
            assert!(checks(&text), "{text}");
            let found = hints(&mut c, &text);
            let expected: Vec<_> = hint
                .map(|ty| (after(&text, "q"), format!(": {ty}")))
                .into_iter()
                .collect();
            assert_eq!(found, expected, "{text}");
            assert!(checks(&annotated(&text, &found)), "{text}");
            assert!(checks(&typed(&text, "q", ty)), "{text}");
            assert!(!checks(&typed(&text, "q", "bool")), "{text}");
            let note = hover(&mut c, &text, after(&text, "q") - 1);
            assert!(
                note.starts_with(&format!("**variable · {ty}**")),
                "{text}: {note}"
            );
        }
    }
}

#[test]
fn copies_of_an_unannotated_boolean_binding_take_no_hint() {
    let mut c = client();
    let text = with(
        "let q = a < 4; let r = q; let n = !q; let e = q == 1; let k = q as u32; let x = a + 1",
    );
    assert!(checks(&text), "{text}");
    let found = hints(&mut c, &text);
    let expected: Vec<_> = [("q", "bool"), ("n", "bool"), ("e", "bool"), ("x", "u32")]
        .iter()
        .map(|(name, ty)| (after(&text, name), format!(": {ty}")))
        .collect();
    assert_eq!(found, expected);
    for hint in &found {
        assert!(
            checks(&annotated(&text, std::slice::from_ref(hint))),
            "{hint:?}"
        );
    }
    assert!(checks(&annotated(&text, &found)));
    for ty in ["bool", "u32"] {
        assert!(!checks(&typed(&text, "r", ty)), "{ty}");
    }
    assert!(hover(&mut c, &text, after(&text, "r") - 1).starts_with("**variable · word**"));
    assert!(checks(&typed(&text, "k", "u32")));
    assert!(hover(&mut c, &text, after(&text, "k") - 1).starts_with("**variable · u32**"));

    let sum = with("let q = a < 4; let v = q + 1");
    assert!(checks(&sum));
    assert_eq!(
        hints(&mut c, &sum),
        [(after(&sum, "q"), ": bool".to_owned())]
    );
    for ty in ["bool", "u32"] {
        assert!(!checks(&typed(&sum, "v", ty)), "{ty}");
    }
    assert!(hover(&mut c, &sum, after(&sum, "v") - 1).starts_with("**variable · word**"));

    let nested = format!(
        "{HEAD}fn main() {{ local q = a < 4 {{ local r = q {{ out ^= 1 }} delocal r = q }} delocal q = a < 4 }}\n"
    );
    assert!(checks(&nested));
    let found = hints(&mut c, &nested);
    assert_eq!(found, [(after(&nested, "q"), ": bool".to_owned())]);
    assert!(checks(&annotated(&nested, &found)));
}

#[test]
fn runtime_boolean_bindings_complete_no_integer_methods() {
    let mut c = client();
    let text = with("let q = a < 4").replace("out ^= 1", "out ^= q.");
    let dot = text.find("q.").unwrap() + 2;
    c.open(URI, &text);
    let items = c.result("textDocument/completion", at(URI, &text, dot));
    assert_eq!(items, Json::Array(vec![]));
}

#[test]
fn const_fn_and_legacy_bindings_are_unchanged() {
    let mut c = client();
    let text = "edition \"2027\"\nconst fn f(a: u32) -> u32 { let q = a < 4; let n = a + 1; if q { n } else { 0 } }\nout: u32\nfn main() { out += f(1) }\n";
    assert!(checks(text));
    let found = hints(&mut c, text);
    let expected = [
        (after(text, "q"), ": bool".to_owned()),
        (after(text, "n"), ": u32".to_owned()),
    ];
    assert_eq!(found, expected);
    assert!(checks(&annotated(text, &found)));
    assert!(hover(&mut c, text, after(text, "n") - 1).starts_with("**variable · u32**"));

    let legacy = "u32 a\nu32 out\nprocedure main\n  local t = a < 4 do out += 1 delocal t = a < 4;\n  with let p = a < 4 do out += 1 end;\n  local u = a + 1 do out += 1 delocal u = a + 1\n";
    assert!(checks(legacy));
    let found = hints(&mut c, legacy);
    let expected: Vec<_> = [("t", "bool"), ("p", "bool"), ("u", "u32")]
        .iter()
        .map(|(name, ty)| (after(legacy, name), format!(": {ty}")))
        .collect();
    assert_eq!(found, expected);
    for (binding, ty, other) in [
        ("local t", "bool", "u32"),
        ("let p", "bool", "u32"),
        ("local u", "u32", "bool"),
    ] {
        let (keyword, name) = binding.split_once(' ').unwrap();
        let spelled = |ty: &str| legacy.replacen(binding, &format!("{keyword} {ty} {name}"), 1);
        assert!(checks(&spelled(ty)), "{binding}");
        assert!(!checks(&spelled(other)), "{binding}");
        let note = hover(&mut c, legacy, after(legacy, name) - 1);
        assert!(
            note.starts_with(&format!("**variable · {ty}**")),
            "{binding}: {note}"
        );
    }
}
