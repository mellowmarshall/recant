#![doc = "IDE features through the compiled language server and real JSON-RPC frames."]
#[path = "../src/json.rs"]
mod json;
#[path = "ide/support.rs"]
mod support;

use json::{Json, number, object, string};
use support::*;

const URI: &str = "file:///ide-features.rc";
const MODERN: &str = "edition \"2027\"\nstruct P { x: u32, y: u32 }\nenum State { Idle, Active }\np: P\ns: State\ndelta: u32\nimpl P { fn add(&mut self, dx: &u32) { self.x += dx } fn other(&mut self) {} }\nimpl State { fn step(&mut self) { retag self: Self::Idle -> Self::Active } }\nfn main() { cant p.add(&delta); cant P::add(&mut p, &delta); retag s: State::Idle -> State::Active }\n";

fn formatting(uri: &str) -> Json {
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
fn imported_symbols_include_open_dependents_and_unsaved_buffers() {
    let library_uri = "file:///ide/lib.rc";
    let main_uri = "file:///ide/main.rc";
    let other_uri = "file:///ide/other.rc";
    let library = "edition \"2027\"\n// 🧪 unsaved\nfn increment(a: &mut u32) { a += 1 }\n";
    let main = "edition \"2027\"\nimport \"lib.rc\"\nx: u32\nfn main() { cant increment(&mut x); recant increment(&mut x) }\n";
    let other = "edition \"2027\"\nimport \"lib.rc\" as lib\nx: u32\nfn main() { cant lib::increment(&mut x) }\n";
    let mut client = Client::start();
    client.initialize();
    client.open(library_uri, library);
    client.open(main_uri, main);
    client.open(other_uri, other);
    for (uri, text, offset) in [
        (library_uri, library, library.find("increment").unwrap()),
        (main_uri, main, main.find("increment").unwrap()),
        (other_uri, other, other.find("increment").unwrap()),
    ] {
        for declaration in [true, false] {
            let mut params = at(uri, text, offset);
            put(
                &mut params,
                "context",
                object([("includeDeclaration", Json::Bool(declaration))]),
            );
            let refs = client.result("textDocument/references", params);
            let refs = refs.array().unwrap();
            assert_eq!(refs.len(), if declaration { 4 } else { 3 });
            let keys: Vec<_> = refs
                .iter()
                .map(|hit| {
                    (
                        field(hit, "uri").str().unwrap(),
                        field(field(field(hit, "range"), "start"), "line")
                            .integer::<usize>()
                            .unwrap(),
                        field(field(field(hit, "range"), "start"), "character")
                            .integer::<usize>()
                            .unwrap(),
                    )
                })
                .collect();
            assert!(keys.windows(2).all(|pair| pair[0] < pair[1]));
            assert_eq!(
                keys.iter().filter(|key| key.0 == library_uri).count(),
                usize::from(declaration)
            );
        }
        let result = client.result("textDocument/rename", rename(uri, text, offset, "advance"));
        let changes = field(&result, "changes");
        let Json::Object(files) = changes else {
            panic!()
        };
        assert_eq!(files.len(), 3);
        let new_library = apply(library, field(changes, library_uri));
        recant_syntax::parse::with_concrete(&new_library, |_, _| ()).unwrap();
        for (uri, text, path) in [
            (main_uri, main, "/ide/main.rc"),
            (other_uri, other, "/ide/other.rc"),
        ] {
            let changed = apply(text, field(changes, uri));
            recant_syntax::contracts::parse_file_with(
                std::path::Path::new(path),
                &changed,
                &|_| Ok(new_library.clone()),
            )
            .unwrap();
        }
    }
    client.close();
}

#[test]
fn methods_validate_params_and_handle_missing_documents_and_positions() {
    let mut client = Client::start();
    client.initialize();
    for method in [
        "formatting",
        "references",
        "prepareRename",
        "rename",
        "semanticTokens/full",
    ] {
        let method = format!("textDocument/{method}");
        for params in [Json::Null, object([]), Json::Array(vec![])] {
            invalid(&client.request(&method, params));
        }
    }
    for context in [
        Json::Null,
        Json::Bool(true),
        Json::Array(vec![]),
        object([("includeDeclaration", number(1))]),
    ] {
        let mut params = at(URI, "", 0);
        put(&mut params, "context", context);
        invalid(&client.request("textDocument/references", params));
    }
    for pos in [
        Json::Null,
        object([("line", number(-1)), ("character", number(0))]),
        object([("line", number(0)), ("character", string("0"))]),
    ] {
        for method in ["references", "prepareRename", "rename"] {
            let mut params = rename(URI, "", 0, "valid");
            put(&mut params, "position", pos.clone());
            invalid(&client.request(&format!("textDocument/{method}"), params));
        }
    }
    for options in [
        Json::Null,
        object([]),
        object([("tabSize", number(0)), ("insertSpaces", Json::Bool(true))]),
        object([("tabSize", number(2)), ("insertSpaces", string("true"))]),
    ] {
        let mut params = doc(URI);
        put(&mut params, "options", options);
        invalid(&client.request("textDocument/formatting", params));
    }
    for new_name in [Json::Null, number(7), Json::Bool(true)] {
        let mut params = at(URI, "", 0);
        put(&mut params, "newName", new_name);
        invalid(&client.request("textDocument/rename", params));
    }
    assert_eq!(
        client.result("textDocument/formatting", formatting(URI)),
        Json::Array(vec![])
    );
    assert_eq!(
        client.result("textDocument/references", at(URI, "", 0)),
        Json::Array(vec![])
    );
    assert_eq!(
        client.result("textDocument/prepareRename", at(URI, "", 0)),
        Json::Null
    );
    assert_eq!(
        client.result("textDocument/rename", rename(URI, "", 0, "valid")),
        object([("changes", object([]))])
    );
    assert_eq!(
        client.result("textDocument/semanticTokens/full", doc(URI)),
        object([("data", Json::Array(vec![]))])
    );
    client.open(URI, "// 🧪\nx\nprocedure main\n x += 1\n");
    for position in [
        object([("line", number(100)), ("character", number(0))]),
        object([("line", number(0)), ("character", number(4))]),
    ] {
        let mut params = doc(URI);
        put(&mut params, "position", position);
        assert_eq!(
            client.result("textDocument/references", params.clone()),
            Json::Array(vec![])
        );
        assert_eq!(
            client.result("textDocument/prepareRename", params),
            Json::Null
        );
    }
    client.close();
}

#[test]
fn semantic_tokens_have_exact_types_modifiers_and_utf16_deltas() {
    let base = MODERN.replacen("struct P", "const LIMIT = 7\nsecret key: u32\nstruct P", 1);
    let text = format!("{base}\n// é🧪 comment\n/* 🧪 multi\nsecond line */\n");
    let mut client = Client::start();
    client.initialize();
    client.open(URI, &text);
    let result = client.result("textDocument/semanticTokens/full", doc(URI));
    let decoded = decode(&text, &result);
    for (spelling, kind, modifiers) in [
        ("edition", 0, 0),
        ("\"2027\"", 10, 0),
        ("struct", 0, 0),
        ("P", 2, 1),
        ("State", 3, 1),
        ("Idle", 4, 1),
        ("u32", 1, 0),
        ("add", 6, 1),
        ("main", 5, 1),
        ("p", 7, 1),
        ("x", 8, 1),
        ("LIMIT", 7, 3),
        ("key", 7, 5),
        ("7", 9, 0),
        ("impl", 0, 0),
        ("retag", 0, 0),
        ("self", 0, 0),
        ("Self", 0, 0),
        ("->", 11, 0),
        ("+=", 11, 0),
        ("// é🧪 comment", 12, 0),
        ("/* 🧪 multi", 12, 0),
        ("second line */", 12, 0),
    ] {
        assert!(
            decoded
                .iter()
                .any(|item| item.0 == spelling && item.1 == kind && item.2 == modifiers),
            "Missing {spelling} {kind}/{modifiers}: {decoded:?}"
        );
    }
    assert!(
        !decoded
            .iter()
            .any(|item| ["(", ")", "[", "]", "{", "}", ",", ";"].contains(&item.0.as_str()))
    );
    let secret = "secret u32 key\nu32 out\nconst LIMIT = 3\nprocedure main\n key += LIMIT; out ^= declassify(key)\n";
    client.open(URI, secret);
    let result = client.result("textDocument/semanticTokens/full", doc(URI));
    let tokens = decode(secret, &result);
    assert_eq!(
        tokens
            .iter()
            .filter(|item| item.0 == "key" && item.2 == 4)
            .count(),
        2
    );
    assert_eq!(
        tokens
            .iter()
            .filter(|item| item.0 == "LIMIT" && item.2 == 2)
            .count(),
        1
    );
    client.close();
}

#[test]
fn semantic_comments_and_literals_do_not_overlap_and_split_at_line_ends() {
    let text = "edition \"2027\"\r\nimport \"not//a/*comment*/.rc\"\r\narray u8 bytes[2] = b\"// /* \\\" */\"\r\nx\r\nprocedure main\r\n x += '/' // 🧪\r\n/* first\r\n🧪second */ x += 2\r\n\"multi\n🧪line\"\n// last\n";
    let mut client = Client::start();
    client.initialize();
    client.open(URI, text);
    let result = client.result("textDocument/semanticTokens/full", doc(URI));
    let tokens = decode(text, &result);
    let comments: Vec<_> = tokens
        .iter()
        .filter(|item| item.1 == 12)
        .map(|item| item.0.as_str())
        .collect();
    assert_eq!(comments, ["// 🧪", "/* first", "🧪second */", "// last"]);
    for literal in [
        "\"not//a/*comment*/.rc\"",
        "b\"// /* \\\" */\"",
        "'/'",
        "\"multi",
        "🧪line\"",
    ] {
        assert!(
            tokens.iter().any(|item| item.0 == literal && item.1 == 10),
            "{literal}: {tokens:?}"
        );
    }
    client.close();
}

fn decode(text: &str, result: &Json) -> Vec<(String, usize, usize)> {
    let data = field(result, "data").array().unwrap();
    let (entries, remainder) = data.as_chunks::<5>();
    assert!(remainder.is_empty());
    let (mut line, mut character, mut previous_end) = (0, 0, 0);
    let mut tokens = Vec::new();
    for entry in entries {
        let row: Vec<usize> = entry.iter().map(|item| item.integer().unwrap()).collect();
        line += row[0];
        character = if row[0] == 0 {
            character + row[1]
        } else {
            row[1]
        };
        assert!(row[2] > 0 && row[3] < 13 && row[4] < 8);
        let start = byte(
            text,
            &object([("line", number(line)), ("character", number(character))]),
        );
        let end = byte(
            text,
            &object([
                ("line", number(line)),
                ("character", number(character + row[2])),
            ]),
        );
        assert!(start >= previous_end);
        previous_end = end;
        let spelling = &text[start..end];
        assert!(!spelling.contains(['\r', '\n']));
        assert_eq!(spelling.encode_utf16().count(), row[2]);
        tokens.push((spelling.into(), row[3], row[4]));
    }
    tokens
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
fn semantic_aliases_arrays_contextual_names_and_operators() {
    let text = "edition \"2027\"\ntype Word = u32\narray u32 values[2]\nretag: u32\nword: Word\nfn main() { retag += 1; word ^= values[0] }\n";
    recant_syntax::contracts::parse(text).unwrap();
    let mut client = Client::start();
    client.initialize();
    client.open(URI, text);
    let result = client.result("textDocument/semanticTokens/full", doc(URI));
    let tokens = decode(text, &result);
    for (spelling, kind, modifiers) in [
        ("Word", 1, 1),
        ("Word", 1, 0),
        ("values", 7, 1),
        ("values", 7, 0),
        ("retag", 7, 1),
        ("retag", 7, 0),
    ] {
        assert!(
            tokens.contains(&(spelling.into(), kind, modifiers)),
            "{tokens:?}"
        );
    }
    let operators = [
        "+=", "-=", "^=", "<=>", "->", "=>", "::", "..", "..=", "==", "!=", "<=", ">=", "+", "-",
        "*", "/", "%", "&", "|", "^", "<<", ">>",
    ];
    let source = format!("edition \"2027\"\n{}\n", operators.join(" "));
    client.open(URI, &source);
    let result = client.result("textDocument/semanticTokens/full", doc(URI));
    let tokens = decode(&source, &result);
    for operator in operators {
        assert!(
            tokens.contains(&(operator.into(), 11, 0)),
            "{operator}: {tokens:?}"
        );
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
