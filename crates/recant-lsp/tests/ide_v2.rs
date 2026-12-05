#![doc = "Highlights, inlay hints and applied quick fixes through real LSP stdio."]
#[path = "../src/json.rs"]
mod json;
#[path = "ide/support.rs"]
mod support;

use json::{Json, number, object, string};
use support::*;

const URI: &str = "file:///ide-v2/main.rc";

fn ranged(uri: &str, text: &str, start: usize, end: usize) -> Json {
    let mut params = doc(uri);
    put(
        &mut params,
        "range",
        object([
            ("start", position(text, start)),
            ("end", position(text, end)),
        ]),
    );
    params
}

#[test]
fn capabilities_validation_and_empty_results() {
    let mut client = Client::start();
    let init = client.initialize();
    for key in [
        "documentHighlightProvider",
        "inlayHintProvider",
        "codeActionProvider",
    ] {
        assert_eq!(field(field(&init, "capabilities"), key), &Json::Bool(true));
    }
    let text = "edition \"2027\"\nfn main() {}\n";
    for method in ["textDocument/documentHighlight", "textDocument/inlayHint"] {
        for params in [
            Json::Null,
            object([]),
            doc(URI),
            object([("textDocument", string(URI))]),
        ] {
            invalid(&client.request(method, params));
        }
        for bad in [
            Json::Null,
            object([]),
            object([("line", number(-1)), ("character", number(0))]),
            object([("line", number(0)), ("character", number(-1))]),
            object([("line", number(0)), ("character", string("1"))]),
            object([
                ("line", Json::Number("0.5".into())),
                ("character", number(0)),
            ]),
        ] {
            let mut params = doc(URI);
            if method.ends_with("inlayHint") {
                put(
                    &mut params,
                    "range",
                    object([("start", bad.clone()), ("end", position("", 0))]),
                );
                invalid(&client.request(method, params.clone()));
                put(
                    &mut params,
                    "range",
                    object([("start", position("", 0)), ("end", bad)]),
                );
            } else {
                put(&mut params, "position", bad);
            }
            invalid(&client.request(method, params));
        }
        let params = if method.ends_with("inlayHint") {
            ranged(URI, text, 0, text.len())
        } else {
            at(URI, text, 0)
        };
        assert_eq!(client.result(method, params), Json::Array(vec![]));
    }
    client.open(URI, text);
    let mut params = doc(URI);
    put(
        &mut params,
        "position",
        object([("line", number(99)), ("character", number(0))]),
    );
    assert_eq!(
        client.result("textDocument/documentHighlight", params),
        Json::Array(vec![])
    );
    assert_eq!(
        client.result("textDocument/inlayHint", ranged(URI, text, text.len(), 0)),
        Json::Array(vec![])
    );
    assert_eq!(
        client.result(
            "textDocument/documentHighlight",
            at(URI, text, text.find("{}").unwrap())
        ),
        Json::Array(vec![])
    );
    client.close();
}

fn highlights(client: &mut Client, text: &str, marker: &str) -> Vec<(usize, i32)> {
    let result = client.result(
        "textDocument/documentHighlight",
        at(URI, text, text.find(marker).unwrap()),
    );
    let hits: Vec<_> = result
        .array()
        .unwrap()
        .iter()
        .map(|hit| {
            (
                byte(text, field(field(hit, "range"), "start")),
                field(hit, "kind").integer().unwrap(),
            )
        })
        .collect();
    assert!(hits.windows(2).all(|pair| pair[0].0 < pair[1].0));
    hits
}

#[test]
fn highlights_reads_writes_indices_and_scopes() {
    let text = "edition \"2027\"\na: [u32; 4]\ni: u32\nx: u32\ny: u32\nfn read(p: &u32) {}\nfn write(p: &mut u32) { p += 1 }\nfn other(p: &mut u32) { p += 1 }\nfn main() { a[i] += 1; a[i] <=> x; y <=> a[i]; x += y; cant read(&x); cant write(&mut x); in_exch x; out_commit x; park x; wake x; burn x }\n";
    recant_syntax::contracts::parse(text).unwrap();
    let mut client = Client::start();
    client.initialize();
    client.open(URI, text);
    let array = highlights(&mut client, text, "a:");
    assert_eq!(array.len(), 4);
    assert!(array.iter().all(|(_, kind)| *kind == 3));
    let index = highlights(&mut client, text, "i:");
    assert_eq!(index.len(), 4);
    assert_eq!(index[0].1, 3);
    assert!(index[1..].iter().all(|(_, k)| *k == 2));
    let x = highlights(&mut client, text, "x:");
    for (marker, shift, kind) in [
        ("x; y", 0, 3),
        ("x +=", 0, 3),
        ("read(&x", 6, 2),
        ("write(&mut x", 11, 3),
        ("in_exch x", 8, 3),
        ("out_commit x", 11, 2),
        ("park x", 5, 3),
        ("wake x", 5, 3),
        ("burn x", 5, 3),
    ] {
        assert!(
            x.contains(&(text.find(marker).unwrap() + shift, kind)),
            "{marker}: {x:?}"
        );
    }
    let local = highlights(&mut client, text, "p: &mut");
    assert_eq!(local.len(), 2);
    assert!(local.iter().all(|(_, k)| *k == 3));
    let callee = highlights(&mut client, text, "read(p");
    assert_eq!(callee.iter().map(|(_, k)| *k).collect::<Vec<_>>(), [3, 2]);
    let params = rename(URI, text, text.find("x:").unwrap(), "renamed");
    let changed = client.result("textDocument/rename", params);
    recant_syntax::contracts::parse(&apply(text, field(field(&changed, "changes"), URI))).unwrap();
    client.close();
}

#[test]
fn highlights_fields_retag_and_receiver() {
    let text = "edition \"2027\"\nstruct P { value: u32 }\nenum State { Idle, Active }\np: P\ns: State\nimpl P { fn bump(&mut self) { self.value += 1 } }\nimpl State { fn step(&mut self) { retag self: Self::Idle -> Self::Active } }\nfn main() { p.value += 1; retag s: State::Idle -> State::Active }\n";
    recant_syntax::contracts::parse(text).unwrap();
    let mut client = Client::start();
    client.initialize();
    client.open(URI, text);
    assert_eq!(
        highlights(&mut client, text, "value:")
            .iter()
            .map(|(_, k)| *k)
            .collect::<Vec<_>>(),
        [3, 3, 3]
    );
    assert_eq!(
        highlights(&mut client, text, "s: State")
            .iter()
            .map(|(_, k)| *k)
            .collect::<Vec<_>>(),
        [3, 3]
    );
    assert_eq!(highlights(&mut client, text, "self)").len(), 2);
    let state = highlights(&mut client, text, "State {");
    assert!(state.iter().all(|(at, _)| !text[*at..].starts_with("Self")));
    client.close();
}

fn hints(client: &mut Client, uri: &str, text: &str) -> Vec<(usize, String, i32)> {
    let result = client.result("textDocument/inlayHint", ranged(uri, text, 0, text.len()));
    result
        .array()
        .unwrap()
        .iter()
        .map(|hint| {
            let kind = field(hint, "kind").integer().unwrap();
            if kind == 2 {
                assert_eq!(field(hint, "paddingRight"), &Json::Bool(true));
            }
            (
                byte(text, field(hint, "position")),
                field(hint, "label").str().unwrap().into(),
                kind,
            )
        })
        .collect()
}

#[test]
fn inlay_types_ranges_and_utf16() {
    let text = "edition \"2027\"\na: u32\nb: u64\nc: i32\nd: bool\nfn main() { // 🧪\nwith { let x = a; let signed = c; let flag = d; let explicit: u32 = 0 } do {}; local copy = a {} delocal copy = a; for i in a..a {}; for j in (a..=a).rev() {} }\n";
    recant_syntax::contracts::parse(text).unwrap();
    let mut client = Client::start();
    client.initialize();
    client.open(URI, text);
    let result = hints(&mut client, URI, text);
    for (name, ty) in [
        ("x", "u32"),
        ("signed", "i32"),
        ("flag", "bool"),
        ("copy", "u32"),
        ("i", "u32"),
        ("j", "u32"),
    ] {
        let at = text.find(&format!("{name} ")).unwrap() + name.len();
        assert!(
            result.contains(&(at, format!(": {ty}"), 1)),
            "{name}: {result:?}"
        );
        let single = client.result("textDocument/inlayHint", ranged(URI, text, at, at));
        assert_eq!(single.array().unwrap().len(), 1);
        assert_eq!(
            field(&single.array().unwrap()[0], "position"),
            &position(text, at)
        );
    }
    assert_eq!(result.len(), 6);
    assert_eq!(
        client.result(
            "textDocument/inlayHint",
            ranged(URI, text, 0, text.find("fn main").unwrap())
        ),
        Json::Array(vec![])
    );
    let wide = text.replace("let x = a", "let wide = b");
    let errors = recant_syntax::contracts::parse(&wide).unwrap_err();
    assert!(
        errors
            .iter()
            .all(|e| e.code == recant_ast::diag::Code::TypeMismatch)
    );
    client.open(URI, &wide);
    assert!(hints(&mut client, URI, &wide).contains(&(
        wide.find("wide =").unwrap() + 4,
        ": u64".into(),
        1
    )));
    client.close();
}

#[test]
fn inlay_parameters_imported_methods_and_trivial_names() {
    let library = "edition \"2027\"\nstruct P { value: u32 }\nimpl P { fn add(&mut self, delta: &u32) { self.value += delta } }\nfn increment(target: &mut u32, delta: &u32) { target += delta }\n";
    let text = "edition \"2027\"\nimport \"lib.rc\"\np: P\nx: u32\nfn same(target: &mut u32, delta: &u32) { target += delta }\nfn caller(delta: &u32) { // 🧪\ncant increment(&mut x, &delta); recant increment(&mut x, &delta); cant p.add(&x); cant same(&mut x, &delta); cant P::add(&mut p, &x) }\nfn main() {}\n";
    recant_syntax::contracts::parse_file_with(
        std::path::Path::new("/ide-v2/main.rc"),
        text,
        &|_| Ok(library.into()),
    )
    .unwrap();
    let mut client = Client::start();
    client.initialize();
    client.open("file:///ide-v2/lib.rc", library);
    client.open(URI, text);
    let result = hints(&mut client, URI, text);
    assert_eq!(
        result
            .iter()
            .filter(|(_, label, _)| label == "target:")
            .count(),
        3,
        "{result:?}"
    );
    assert_eq!(
        result
            .iter()
            .filter(|(_, label, _)| label == "delta:")
            .count(),
        2,
        "{result:?}"
    );
    assert!(result.contains(&(text.find("&mut x").unwrap(), "target:".into(), 2)));
    assert!(result.contains(&(text.find("p.add(&x").unwrap() + 6, "delta:".into(), 2)));
    assert!(result.contains(&(text.find("&mut p").unwrap(), "self:".into(), 2)));
    let legacy = "u32 x\nprocedure change(&mut u32 target, &u32 delta) target += delta\nprocedure caller(&u32 delta) call change(&mut x, &delta); uncall change(&mut x, &delta)\nprocedure main skip\n";
    recant_syntax::contracts::parse(legacy).unwrap();
    client.open(URI, legacy);
    assert_eq!(hints(&mut client, URI, legacy).len(), 2);
    client.close();
}

fn fixed(client: &mut Client, text: &str, title: &str) -> String {
    assert!(recant_syntax::contracts::parse(text).is_err());
    client.open(URI, text);
    let actions = client.result("textDocument/codeAction", ranged(URI, text, 0, text.len()));
    let action = actions
        .array()
        .unwrap()
        .iter()
        .find(|a| field(a, "title").str() == Some(title))
        .unwrap_or_else(|| panic!("{title}: {actions:?}"));
    assert_eq!(field(action, "kind").str(), Some("quickfix"));
    let result = apply(text, field(field(field(action, "edit"), "changes"), URI));
    recant_syntax::contracts::parse(&result).unwrap_or_else(|e| panic!("{result}\n{e:?}"));
    assert!(
        actions
            .array()
            .unwrap()
            .iter()
            .any(|a| a.get("command").is_some())
    );
    result
}

#[test]
fn quickfix_edits_parse_cleanly_for_all_diagnostics() {
    let mut client = Client::start();
    client.initialize();
    let header = fixed(&mut client, "fn main() {}\n", "Add edition \"2027\" header");
    assert!(header.starts_with("edition \"2027\"\n"));
    for text in [
        "edition \"2027\"\nfn f(x: &u32) { x += 1 }\nfn main() {}\n",
        "procedure f(&u32 x) x += 1\nprocedure main skip\n",
        "edition \"2027\"\nstruct P { x: u32 }\nimpl P { fn f(&self) { self.x += 1 } }\nfn main() {}\n",
    ] {
        assert!(fixed(&mut client, text, "Change parameter to &mut").contains("&mut "));
    }
    for text in [
        "edition \"2027\"\nfn main() { local x = 0 {} delocal wrong = 0 }\n",
        "edition \"2027\"\nfn main() { local outer = 0 { local inner = 0 {} delocal wrong = 0 } delocal outer = 0 }\n",
    ] {
        let name = if text.contains("inner") { "inner" } else { "x" };
        assert!(
            fixed(&mut client, text, &format!("Rename delocal to {name}"))
                .contains(&format!("delocal {name}"))
        );
    }
    for existing in ["", "State::Other => {}", "State::Other => {},"] {
        let variants = if existing.is_empty() {
            "Idle, Val(u32), Pair { a: u32, b: u32 }"
        } else {
            "Other, Idle, Val(u32), Pair { a: u32, b: u32 }"
        };
        let text = format!(
            "edition \"2027\"\nenum State {{ {variants} }}\ns: State\nfn main() {{ match s {{ {existing} }} }}\n"
        );
        let result = fixed(&mut client, &text, "Add missing match arms");
        for arm in [
            "State::Idle => {}",
            "State::Val(_0) => {}",
            "State::Pair { a, b } => {}",
        ] {
            assert!(result.contains(arm), "{result}");
        }
    }
    client.close();
}

#[test]
fn quickfix_range_and_context_filters() {
    let text = "edition \"2027\"\nfn f(x: &u32) { x += 1 }\nfn main() {}\n";
    let mut client = Client::start();
    client.initialize();
    client.open(URI, text);
    let outside = ranged(URI, text, 0, 0);
    assert_eq!(
        client.result("textDocument/codeAction", outside),
        Json::Array(vec![])
    );
    let mut params = ranged(URI, text, 0, text.len());
    put(
        &mut params,
        "context",
        object([("only", Json::Array(vec![string("refactor")]))]),
    );
    assert_eq!(
        client.result("textDocument/codeAction", params),
        Json::Array(vec![])
    );
    client.close();
}

#[test]
fn hints_after_non_bmp_import_and_same_file_methods() {
    let library = "edition \"2027\"\nfn bump(value) { value += 1 }\n";
    let text = "edition \"2027\"\nimport \"🧪.rc\"; fn main() { local item = 0 { cant bump(&mut item); recant bump(&mut item) } delocal item = 0; local value = 0 { cant bump(&mut value) } delocal value = 0 }\n";
    recant_syntax::contracts::parse_file_with(
        std::path::Path::new("/ide-v2/main.rc"),
        text,
        &|_| Ok(library.into()),
    )
    .unwrap();
    let mut client = Client::start();
    client.initialize();
    client.open("file:///ide-v2/🧪.rc", library);
    client.open(URI, text);
    let result = hints(&mut client, URI, text);
    assert_eq!(result.len(), 4, "{result:?}");
    let at = text.find("&mut item").unwrap();
    let single = client.result("textDocument/inlayHint", ranged(URI, text, at, at));
    assert_eq!(single.array().unwrap().len(), 1);
    assert_eq!(
        field(&single.array().unwrap()[0], "position"),
        &position(text, at)
    );
    let local = "edition \"2027\"\nstruct P { delta: u32 }\np: P\nx: u32\nimpl P { fn add(&mut self, delta: &u32) { self.delta += delta } }\nfn main() { cant p.add(&x) }\n";
    recant_syntax::contracts::parse(local).unwrap();
    client.open(URI, local);
    assert_eq!(
        hints(&mut client, URI, local),
        vec![(local.find("&x").unwrap(), "delta:".into(), 2)]
    );
    client.close();
}

#[test]
fn imported_enum_match_edit_and_legacy_record_payload() {
    let library =
        "edition \"2027\"\nenum State { Idle, Pair { a: u32, b: u32 } }\nfn unused() {}\n";
    let text =
        "edition \"2027\"\nimport \"lib.rc\" as lib\ns: lib::State\nfn main() { match s {} }\n";
    let mut client = Client::start();
    client.initialize();
    client.open("file:///ide-v2/lib.rc", library);
    client.open(URI, text);
    let actions = client.result("textDocument/codeAction", ranged(URI, text, 0, text.len()));
    let action = actions
        .array()
        .unwrap()
        .iter()
        .find(|a| a.get("edit").is_some())
        .unwrap();
    let result = apply(text, field(field(field(action, "edit"), "changes"), URI));
    assert!(result.contains("lib::State::Pair { a, b }"));
    recant_syntax::contracts::parse_file_with(
        std::path::Path::new("/ide-v2/main.rc"),
        &result,
        &|_| Ok(library.into()),
    )
    .unwrap();
    let legacy = "enum State { Idle, Val(u32), Pair { u32 a, u32 b } }\nenum State s\nprocedure main match s { State::Idle => { skip } }\n";
    fixed(&mut client, legacy, "Add missing match arms");
    client.close();
}
