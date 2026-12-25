#![doc = "Core LSP outline, hover, definition, completion, and scoped variable navigation."]

use crate::json::{Json, object};
use crate::protocol::{Client, at, doc, example_source, field};
use crate::queries::range_between;

pub(crate) fn range(text: &str, offset: usize, width: usize) -> Json {
    range_between(text, offset, offset + width)
}

pub(crate) fn span(text: &str, needle: &str) -> usize {
    text.find(needle)
        .unwrap_or_else(|| panic!("Cannot find {needle:?} in source"))
}

pub(crate) fn labels(completions: &Json) -> Vec<&str> {
    completions
        .array()
        .unwrap()
        .iter()
        .map(|item| field(item, "label").str().unwrap())
        .collect()
}

pub(crate) fn hover_text(hover: &Json) -> &str {
    let contents = field(hover, "contents");
    assert_eq!(field(contents, "kind").str(), Some("markdown"));
    field(contents, "value").str().unwrap()
}

fn outline_entry<'a>(outline: &'a Json, name: &str) -> &'a Json {
    outline
        .array()
        .unwrap()
        .iter()
        .find(|symbol| field(symbol, "name").str() == Some(name))
        .unwrap()
}

pub(crate) fn diagnostic<'a>(diagnostics: &'a [Json], code: &str) -> &'a Json {
    diagnostics
        .iter()
        .find(|diagnostic| field(diagnostic, "code").str() == Some(code))
        .unwrap_or_else(|| panic!("Missing diagnostic {code} in {diagnostics:?}"))
}

pub(crate) fn expect_definition(result: &Json, uri: &str, text: &str, start: usize, width: usize) {
    assert_eq!(field(result, "uri").str(), Some(uri));
    assert_eq!(field(result, "range"), &range(text, start, width));
}

pub(crate) fn open_published(client: &mut Client, uri: &str, text: &str) -> Vec<Json> {
    client.open(uri, text);
    client.published(uri, Some(1))
}

pub(crate) fn change_published(
    client: &mut Client,
    uri: &str,
    text: &str,
    version: i32,
) -> Vec<Json> {
    client.did_change(uri, version, text);
    client.published(uri, Some(version))
}

pub(crate) fn close_doc(client: &mut Client, uri: &str) {
    client.did_close(uri);
    assert!(client.published(uri, None).is_empty());
}

pub(crate) fn query_at(
    client: &mut Client,
    method: &str,
    uri: &str,
    text: &str,
    offset: usize,
) -> Json {
    client.result(method, at(uri, text, offset))
}

#[test]
fn feistel_outline_hover_definition_and_completion() {
    let mut client = Client::start();
    let info = client.initialize();
    client.notify("initialized", object([]));
    let caps = field(&info, "capabilities");
    assert_eq!(field(caps, "textDocumentSync").integer::<u8>(), Some(2));
    assert_eq!(field(caps, "positionEncoding").str(), Some("utf-16"));
    for key in [
        "hoverProvider",
        "definitionProvider",
        "documentSymbolProvider",
        "codeActionProvider",
    ] {
        assert_eq!(field(caps, key), &Json::Bool(true));
    }
    assert!(caps.get("completionProvider").is_some());

    let (_, uri, text) = example_source("scoped/with_feistel.rc");
    assert!(open_published(&mut client, &uri, &text).is_empty());
    let outline = client.result("textDocument/documentSymbol", doc(&uri));
    assert_eq!(outline.array().unwrap().len(), 10);
    for (name, declaration, kind) in [
        ("ROT", "const ROT = 5", 14),
        ("Block", "struct Block { u32 l, u32 r }", 23),
        ("keys", "array u32 keys[4]", 18),
        ("b", "struct Block b", 13),
    ] {
        let item = outline_entry(&outline, name);
        let start = span(&text, declaration);
        assert_eq!(field(item, "kind").integer(), Some(kind));
        assert_eq!(
            field(item, "range"),
            &range(&text, start, declaration.len())
        );
        assert_eq!(
            field(item, "selectionRange"),
            &range(&text, start + declaration.rfind(name).unwrap(), name.len())
        );
    }
    let round = outline_entry(&outline, "round");
    let range_start = span(
        &text,
        "#[budget(erased_bits <= 0, data <= 38, control <= 45)]",
    );
    let start = span(&text, "procedure round(");
    let end = span(&text, "s.l <=> s.r") + "s.l <=> s.r".len();
    assert_eq!(
        field(round, "range"),
        &range(&text, range_start, end - range_start)
    );
    assert_eq!(field(round, "selectionRange"), &range(&text, start + 10, 5));

    let call = span(&text, "call round(b, kw)");
    let hover = query_at(&mut client, "textDocument/hover", &uri, &text, call + 5);
    let details = hover_text(&hover);
    assert!(
        details.contains("procedure round(struct Block s, u32 k)"),
        "{details}"
    );
    assert!(
        details.contains("Worst-case energy events: data:"),
        "{details}"
    );
    assert!(details.contains("R-NRG-001"), "{details}");
    let add = query_at(
        &mut client,
        "textDocument/hover",
        &uri,
        &text,
        span(&text, "call add_to(k, f)") + 5,
    );
    assert!(hover_text(&add).contains(
        "Worst-case energy events: data: 1, erased_bits: 0, fanouts: 1, parks: 0, memory: 0, control: 1, io: 0"
    ));
    let definition = query_at(
        &mut client,
        "textDocument/definition",
        &uri,
        &text,
        call + 5,
    );
    expect_definition(&definition, &uri, &text, start + 10, 5);
    let definition = query_at(
        &mut client,
        "textDocument/definition",
        &uri,
        &text,
        start + "procedure round(struct ".len(),
    );
    expect_definition(
        &definition,
        &uri,
        &text,
        span(&text, "struct Block {") + 7,
        5,
    );

    let use_p = span(&text, "f ^= p end") + "f ^= ".len();
    let let_p = span(&text, "let p = t * MUL") + 4;
    let definition = query_at(&mut client, "textDocument/definition", &uri, &text, use_p);
    expect_definition(&definition, &uri, &text, let_p, 1);
    let hover = query_at(&mut client, "textDocument/hover", &uri, &text, use_p);
    assert!(hover_text(&hover).contains("variable · u32"), "{hover:?}");
    let inside = query_at(&mut client, "textDocument/completion", &uri, &text, use_p);
    assert!(labels(&inside).contains(&"p"));
    let outside = query_at(&mut client, "textDocument/completion", &uri, &text, start);
    for expected in [
        "add_to", "round", "encrypt", "with", "let", "bool", "keys", "ROT",
    ] {
        assert!(labels(&outside).contains(&expected), "{outside:?}");
    }
    assert!(!labels(&outside).contains(&"p"));
    let prefix = query_at(
        &mut client,
        "textDocument/completion",
        &uri,
        &text,
        call + 7,
    );
    assert_eq!(labels(&prefix), vec!["round"]);
    close_doc(&mut client, &uri);
    client.close();
}

#[test]
fn secret_symbols_and_diagnostics_follow_full_buffer_changes() {
    let mut client = Client::start();
    client.initialize();
    client.notify("initialized", object([]));
    let (_, uri, text) = example_source("scoped/secret_arx_mac.rc");
    assert!(open_published(&mut client, &uri, &text).is_empty());
    let outline = client.result("textDocument/documentSymbol", doc(&uri));
    assert_eq!(outline.array().unwrap().len(), 14);
    for name in ["State", "keys", "st", "tag", "round", "release", "main"] {
        outline_entry(&outline, name);
    }
    let secret = query_at(
        &mut client,
        "textDocument/hover",
        &uri,
        &text,
        span(&text, "secret array u32 keys[4]") + "secret array u32 ".len(),
    );
    assert!(hover_text(&secret).contains("array · u32 · secret"));
    let variable = query_at(
        &mut client,
        "textDocument/hover",
        &uri,
        &text,
        span(&text, "st.a ^= n0") + 3,
    );
    assert!(hover_text(&variable).contains("field · u32 · secret"));
    let procedure = query_at(
        &mut client,
        "textDocument/hover",
        &uri,
        &text,
        span(&text, "call release(st, tag)") + 5,
    );
    assert!(hover_text(&procedure).contains("procedure release(secret struct State s, u32 out)"));
    assert!(hover_text(&procedure).contains("Worst-case energy events:"));
    let keyword = query_at(
        &mut client,
        "textDocument/hover",
        &uri,
        &text,
        text.rfind("declassify(").unwrap(),
    );
    assert!(hover_text(&keyword).contains("(L8)"));

    let broken = text.replace("out ^= declassify(s.a ^ s.b)", "out ^= s.a ^ s.b");
    let diagnostics = change_published(&mut client, &uri, &broken, 2);
    assert_eq!(diagnostics.len(), 1, "{diagnostics:?}");
    let leak = diagnostic(&diagnostics, "R-SEC-004");
    let begin = span(&broken, "s.a ^ s.b\n\nprocedure");
    assert_eq!(field(leak, "range"), &range(&broken, begin, "s.a".len()));
    assert!(field(leak, "message").str().unwrap().contains("L8"));
    assert!(change_published(&mut client, &uri, &text, 3).is_empty());
    close_doc(&mut client, &uri);
    client.close();
}

#[test]
fn loop_locals_and_parameters_resolve_in_their_scope() {
    let mut client = Client::start();
    client.initialize();
    client.notify("initialized", object([]));
    let (_, uri, text) = example_source("scoped/loop_inductive.rc");
    assert!(open_published(&mut client, &uri, &text).is_empty());
    let declaration = span(&text, "local i = 0 do") + 6;
    let reference = span(&text, "delocal i = n") + 8;
    let result = query_at(
        &mut client,
        "textDocument/definition",
        &uri,
        &text,
        reference,
    );
    expect_definition(&result, &uri, &text, declaration, 1);
    let parameter = span(&text, "procedure sum_to(n, acc)") + "procedure sum_to(".len();
    let result = query_at(
        &mut client,
        "textDocument/definition",
        &uri,
        &text,
        reference + 4,
    );
    expect_definition(&result, &uri, &text, parameter, 1);
    let scoped = query_at(
        &mut client,
        "textDocument/completion",
        &uri,
        &text,
        reference,
    );
    assert!(labels(&scoped).contains(&"i"));
    let other = query_at(
        &mut client,
        "textDocument/completion",
        &uri,
        &text,
        span(&text, "procedure main"),
    );
    assert!(!labels(&other).contains(&"i"));
    client.close();
}
