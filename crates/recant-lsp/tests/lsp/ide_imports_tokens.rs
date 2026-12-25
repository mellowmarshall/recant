#![doc = "Imported symbol rename/references, parameter validation, and semantic tokens."]

use crate::ide_formatting_rename::{MODERN, URI, formatting};
use crate::json::{Json, number, object, string};
use crate::protocol::*;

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
