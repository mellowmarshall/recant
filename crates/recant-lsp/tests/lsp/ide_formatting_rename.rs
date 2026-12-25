#![doc = "Full-document formatting, references, and rename validation over LSP stdio."]

use crate::json::{Json, number, object, string};
use crate::protocol::*;

pub(crate) const URI: &str = "file:///ide-features.rc";

pub(crate) const MODERN: &str = "edition \"2027\"\nstruct P { x: u32, y: u32 }\nenum State { Idle, Active }\np: P\ns: State\ndelta: u32\nimpl P { fn add(&mut self, dx: &u32) { self.x += dx } fn other(&mut self) {} }\nimpl State { fn step(&mut self) { retag self: Self::Idle -> Self::Active } }\nfn main() { cant p.add(&delta); cant P::add(&mut p, &delta); retag s: State::Idle -> State::Active }\n";

pub(crate) fn formatting(uri: &str) -> Json {
    let mut params = doc(uri);
    put(
        &mut params,
        "options",
        object([("tabSize", number(2)), ("insertSpaces", Json::Bool(true))]),
    );
    params
}

#[test]
fn capabilities_and_full_document_formatting() {
    let mut client = Client::start();
    let init = client.initialize();
    let capabilities = field(&init, "capabilities");
    for name in ["documentFormattingProvider", "referencesProvider"] {
        assert_eq!(field(capabilities, name), &Json::Bool(true));
    }
    assert_eq!(
        field(field(capabilities, "renameProvider"), "prepareProvider"),
        &Json::Bool(true)
    );
    let semantic = field(capabilities, "semanticTokensProvider");
    assert_eq!(
        field(semantic, "full"),
        &object([("delta", Json::Bool(true))])
    );
    let legend = field(semantic, "legend");
    assert_eq!(
        field(legend, "tokenTypes"),
        &Json::Array(
            [
                "keyword",
                "type",
                "struct",
                "enum",
                "enumMember",
                "function",
                "method",
                "variable",
                "property",
                "number",
                "string",
                "operator",
                "comment",
            ]
            .into_iter()
            .map(string)
            .collect()
        )
    );
    assert_eq!(
        field(legend, "tokenModifiers"),
        &Json::Array(
            ["declaration", "readonly", "secret"]
                .into_iter()
                .map(string)
                .collect()
        )
    );
    for text in [
        "x\nprocedure main\n x+=1",
        "x\r\nprocedure main\r\n x+=1 // é🧪",
        "x\nprocedure main\n x+=1\n",
    ] {
        client.open(URI, text);
        let edits = client.result("textDocument/formatting", formatting(URI));
        assert_eq!(edits.array().unwrap().len(), 1);
        let edit = &edits.array().unwrap()[0];
        assert_eq!(
            field(field(edit, "range"), "end"),
            &position(text, text.len())
        );
        let formatted = apply(text, &edits);
        assert_eq!(formatted, recant_fmt::format_str(text).unwrap());
        client.open(URI, &formatted);
        assert_eq!(
            client.result("textDocument/formatting", formatting(URI)),
            Json::Array(vec![])
        );
    }
    for text in ["", "procedure main\n x +="] {
        client.open(URI, text);
        assert_eq!(
            client.result("textDocument/formatting", formatting(URI)),
            Json::Array(vec![])
        );
    }
    client.close();
}

#[test]
fn references_and_rename_cover_members_and_preserve_self() {
    recant_syntax::contracts::parse(MODERN).unwrap();
    let mut client = Client::start();
    client.initialize();
    client.open(URI, MODERN);
    for (marker, skip, name, count) in [
        ("struct P", 7, "P", 4),
        ("enum State", 5, "State", 5),
        ("{ Idle", 2, "Idle", 3),
        ("fn add", 3, "add", 3),
        ("{ x:", 2, "x", 2),
    ] {
        let offset = MODERN.find(marker).unwrap() + skip;
        let params = at(URI, MODERN, offset);
        let prepared = client.result("textDocument/prepareRename", params.clone());
        assert_eq!(field(&prepared, "placeholder").str(), Some(name));
        assert_eq!(
            field(field(&prepared, "range"), "start"),
            &position(MODERN, offset)
        );
        let references = client.result("textDocument/references", params.clone());
        assert_eq!(
            references.array().unwrap().len(),
            count,
            "{name}: {references:?}"
        );
        let mut no_decl = params;
        put(
            &mut no_decl,
            "context",
            object([("includeDeclaration", Json::Bool(false))]),
        );
        let references = client.result("textDocument/references", no_decl);
        assert_eq!(references.array().unwrap().len(), count - 1, "{name}");
        let new_name = format!("{name}_renamed");
        let edits = client.result(
            "textDocument/rename",
            rename(URI, MODERN, offset, &new_name),
        );
        let edits = field(field(&edits, "changes"), URI);
        assert_eq!(edits.array().unwrap().len(), count, "{name}");
        let changed = apply(MODERN, edits);
        assert!(changed.contains("self.x") || name == "x");
        assert!(changed.contains("Self::"));
        recant_syntax::contracts::parse(&changed)
            .unwrap_or_else(|errors| panic!("{name}: {errors:?}\n{changed}"));
    }
    let no_op = client.result(
        "textDocument/rename",
        rename(URI, MODERN, MODERN.find("delta:").unwrap(), "delta"),
    );
    assert_eq!(no_op, object([("changes", object([]))]));
    client.close();
}

#[test]
fn rename_rejects_reserved_names_targets_and_collisions() {
    let mut client = Client::start();
    client.initialize();
    client.open(URI, MODERN);
    let offset = MODERN.find("delta:").unwrap();
    for name in [
        "",
        "1bad",
        "a-b",
        "é",
        "a b",
        "fn",
        "let",
        "impl",
        "for",
        "in",
        "retag",
        "cant",
        "recant",
        "burn",
        "park",
        "wake",
        "with",
        "do",
        "match",
        "if",
        "else",
        "fi",
        "from",
        "until",
        "local",
        "delocal",
        "struct",
        "enum",
        "type",
        "const",
        "secret",
        "pub",
        "use",
        "import",
        "edition",
        "len",
        "self",
        "Self",
        "m",
        "skip",
        "call",
        "uncall",
        "procedure",
        "assert",
        "declassify",
        "bool",
        "u8",
        "u16",
        "u32",
        "u64",
        "i8",
        "i16",
        "i32",
        "i64",
    ] {
        invalid(&client.request("textDocument/rename", rename(URI, MODERN, offset, name)));
    }
    for marker in ["self,", "Self::", "fn main", "u32", "retag self", "+="] {
        let offset = MODERN.find(marker).unwrap();
        assert_eq!(
            client.result("textDocument/prepareRename", at(URI, MODERN, offset)),
            Json::Null,
            "{marker}"
        );
        invalid(&client.request(
            "textDocument/rename",
            rename(URI, MODERN, offset, "new_name"),
        ));
    }
    for (marker, replacement) in [
        ("delta:", "p"),
        ("main()", "delta"),
        ("x: u32", "y"),
        ("Idle,", "Active"),
        ("add(&mut", "other"),
    ] {
        invalid(&client.request(
            "textDocument/rename",
            rename(URI, MODERN, MODERN.find(marker).unwrap(), replacement),
        ));
    }
    let locals = "edition \"2027\"\nfn f(a: &mut u32, b: &u32) { let c = 0; a += b; c += b }\nfn main() {}\n";
    client.open(URI, locals);
    for (marker, name) in [("a:", "b"), ("c =", "a"), ("a:", "c")] {
        invalid(&client.request(
            "textDocument/rename",
            rename(URI, locals, locals.find(marker).unwrap(), name),
        ));
    }
    let invalid_target = "import \"missing.rc\"\nx\nprocedure main\n x += missing\n";
    client.open(URI, invalid_target);
    for offset in [
        invalid_target.find('"').unwrap() + 2,
        invalid_target.rfind("missing").unwrap(),
    ] {
        assert_eq!(
            client.result(
                "textDocument/prepareRename",
                at(URI, invalid_target, offset)
            ),
            Json::Null
        );
        assert_eq!(
            client.result("textDocument/references", at(URI, invalid_target, offset)),
            Json::Array(vec![])
        );
        invalid(&client.request(
            "textDocument/rename",
            rename(URI, invalid_target, offset, "new_name"),
        ));
    }
    client.close();
}

#[test]
fn rename_keeps_distinct_scopes_and_owners_separate() {
    let text = "edition \"2027\"\nstruct Left { a: u32 }\nstruct Right { z: u32 }\nleft: Left\nright: Right\nfn one(x: &mut u32) { x += 1 }\nfn two(z: &mut u32) { z += 1 }\nfn main() { cant one(&mut left.a); cant two(&mut right.z) }\n";
    recant_syntax::contracts::parse(text).unwrap();
    let mut client = Client::start();
    client.initialize();
    client.open(URI, text);
    for (marker, count) in [("a: u32", 2), ("x: &mut", 2)] {
        let offset = text.find(marker).unwrap();
        let refs = client.result("textDocument/references", at(URI, text, offset));
        assert_eq!(refs.array().unwrap().len(), count);
        let result = client.result("textDocument/rename", rename(URI, text, offset, "z"));
        let edits = field(field(&result, "changes"), URI);
        assert_eq!(edits.array().unwrap().len(), count);
        let changed = apply(text, edits);
        recant_syntax::contracts::parse(&changed).unwrap();
    }
    invalid(&client.request(
        "textDocument/rename",
        rename(URI, text, text.find("one(").unwrap(), "two"),
    ));
    for name in ["_valid2", "Valid_2", "_"] {
        let result = client.result(
            "textDocument/rename",
            rename(URI, text, text.find("x: &mut").unwrap(), name),
        );
        let changed = apply(text, field(field(&result, "changes"), URI));
        recant_syntax::contracts::parse(&changed).unwrap();
    }
    client.close();
}

#[test]
fn rename_rejects_lexical_shadowing_and_cross_file_capture() {
    let single = "edition \"2027\"\nx: u32\nfn f(y: &mut u32) {\n  local z: u32 = 0 {\n    x += y + z\n  } delocal z = 0\n}\nfn main() {}\n";
    recant_syntax::contracts::parse(single).unwrap();
    let mut client = Client::start();
    client.initialize();
    client.open(URI, single);
    for (marker, target) in [
        ("x: u32", "y"),
        ("x: u32", "z"),
        ("y: &mut", "x"),
        ("y: &mut", "z"),
        ("z: u32", "x"),
        ("z: u32", "y"),
    ] {
        invalid(&client.request(
            "textDocument/rename",
            rename(URI, single, single.find(marker).unwrap(), target),
        ));
    }
    let library_uri = "file:///capture/lib.rc";
    let main_uri = "file:///capture/main.rc";
    let library = "edition \"2027\"\nfn increment(a: &mut u32) { a += 1 }\n";
    let main = "edition \"2027\"\nimport \"lib.rc\"\nfn other() {}\nfn caller(y: &mut u32) { cant increment(y) }\nfn main() {}\n";
    client.open(library_uri, library);
    client.open(main_uri, main);
    for bad in ["y", "other"] {
        invalid(&client.request(
            "textDocument/rename",
            rename(
                library_uri,
                library,
                library.find("increment").unwrap(),
                bad,
            ),
        ));
        invalid(&client.request(
            "textDocument/rename",
            rename(main_uri, main, main.find("increment").unwrap(), bad),
        ));
    }
    client.close();
}
