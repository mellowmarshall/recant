#![doc = "Live disk/unsaved import refresh and edition-header navigation over stdio."]

use crate::json::{Json, object};
use crate::protocol::{Client, doc, example_source, field};
use crate::protocol_navigation::{
    change_published, close_doc, diagnostic, expect_definition, hover_text, labels, open_published,
    query_at, range, span,
};

#[test]
fn disk_and_live_imports_update_definitions_and_diagnostics() {
    let mut client = Client::start();
    client.initialize();
    client.notify("initialized", object([]));
    let (_, uri, text) = example_source("scoped/q16_import.rc");
    let (path, imported_uri, imported) = example_source("scoped/q16_sat.rc");
    assert!(open_published(&mut client, &uri, &text).is_empty());
    let definition = query_at(
        &mut client,
        "textDocument/definition",
        &uri,
        &text,
        span(&text, "\"q16_sat.rc\"") + 2,
    );
    expect_definition(&definition, &imported_uri, &imported, 0, 0);
    let procedure = span(&text, "call q16_mul(") + 5;
    let structure = span(&text, "struct Sat ab") + 7;
    let call = query_at(
        &mut client,
        "textDocument/definition",
        &uri,
        &text,
        procedure,
    );
    expect_definition(
        &call,
        &imported_uri,
        &imported,
        span(&imported, "procedure q16_mul(") + 10,
        7,
    );
    let declaration = query_at(
        &mut client,
        "textDocument/definition",
        &uri,
        &text,
        structure,
    );
    let hover = query_at(&mut client, "textDocument/hover", &uri, &text, procedure);
    assert!(hover_text(&hover).contains("procedure q16_mul(a, b, struct Sat r)"));
    assert!(hover_text(&hover).contains("Worst-case energy events: data:"));
    expect_definition(
        &declaration,
        &imported_uri,
        &imported,
        imported.rfind("struct Sat {").unwrap() + 7,
        3,
    );
    let comp = query_at(
        &mut client,
        "textDocument/completion",
        &uri,
        &text,
        procedure + 4,
    );
    assert!(labels(&comp).contains(&"q16_add"));
    let top_comp = query_at(&mut client, "textDocument/completion", &uri, &text, 0);
    assert!(!labels(&top_comp).contains(&"sum"));

    let live = format!("// Unsaved offset shift 🧪\n{imported}");
    assert!(open_published(&mut client, &imported_uri, &live).is_empty());
    assert!(client.published(&uri, Some(1)).is_empty());
    let call = query_at(
        &mut client,
        "textDocument/definition",
        &uri,
        &text,
        procedure,
    );
    expect_definition(
        &call,
        &imported_uri,
        &live,
        span(&live, "procedure q16_mul(") + 10,
        7,
    );
    let bad = live
        .replace("procedure q16_mul(", "procedure q16_moved(")
        .replace("call q16_mul(", "call q16_moved(");
    assert!(change_published(&mut client, &imported_uri, &bad, 2).is_empty());
    let diagnostics = client.published(&uri, Some(1));
    let missing = diagnostic(&diagnostics, "R-WF-006");
    assert_eq!(
        field(missing, "range"),
        &range(&text, procedure, "q16_mul".len())
    );
    assert_eq!(
        query_at(
            &mut client,
            "textDocument/definition",
            &uri,
            &text,
            procedure,
        ),
        Json::Null
    );

    close_doc(&mut client, &imported_uri);
    assert!(client.published(&uri, Some(1)).is_empty());
    let call = query_at(
        &mut client,
        "textDocument/definition",
        &uri,
        &text,
        procedure,
    );
    expect_definition(
        &call,
        &imported_uri,
        &imported,
        span(&imported, "procedure q16_mul(") + 10,
        7,
    );
    assert_eq!(std::fs::read_to_string(path).unwrap(), imported);

    let name = "q16 unsaved 🧪.rc";
    let virtual_uri = imported_uri.replace("q16_sat.rc", "q16%20unsaved%20%F0%9F%A7%AA.rc");
    let virtual_root = text.replace("q16_sat.rc", name);
    assert!(
        change_published(&mut client, &uri, &virtual_root, 2)
            .iter()
            .any(|item| field(item, "message").str().unwrap().contains(name))
    );
    assert!(open_published(&mut client, &virtual_uri, &live).is_empty());
    assert!(client.published(&uri, Some(2)).is_empty());
    let suffix = virtual_root.rfind(name).unwrap() + name.len() - 2;
    let jump = query_at(
        &mut client,
        "textDocument/definition",
        &uri,
        &virtual_root,
        suffix,
    );
    expect_definition(&jump, &virtual_uri, &live, 0, 0);
    close_doc(&mut client, &virtual_uri);
    assert!(
        client
            .published(&uri, Some(2))
            .iter()
            .any(|item| field(item, "message").str().unwrap().contains(name))
    );
    client.close();
}

#[test]
fn edition_header_preserves_imports_outline_hover_and_diagnostics() {
    let mut client = Client::start();
    client.initialize();
    client.notify("initialized", object([]));
    let (_, uri, base) = example_source("scoped/q16_import.rc");
    let (_, imported_uri, imported) = example_source("scoped/q16_sat.rc");
    let text = format!("edition \"2026\"\n{base}");
    assert!(open_published(&mut client, &uri, &text).is_empty());

    let hover = query_at(&mut client, "textDocument/hover", &uri, &text, 0);
    assert!(hover_text(&hover).contains("**edition**"));
    assert!(hover_text(&hover).contains("L12"));

    let outline = client.result("textDocument/documentSymbol", doc(&uri));
    let names: Vec<&str> = outline
        .array()
        .unwrap()
        .iter()
        .map(|item| field(item, "name").str().unwrap())
        .collect();
    assert!(names.contains(&"ab"), "{names:?}");
    assert!(names.contains(&"main"), "{names:?}");

    let import_jump = query_at(
        &mut client,
        "textDocument/definition",
        &uri,
        &text,
        span(&text, "\"q16_sat.rc\"") + 2,
    );
    expect_definition(&import_jump, &imported_uri, &imported, 0, 0);

    let call = span(&text, "call q16_mul(") + 5;
    let jump = query_at(&mut client, "textDocument/definition", &uri, &text, call);
    expect_definition(
        &jump,
        &imported_uri,
        &imported,
        span(&imported, "procedure q16_mul(") + 10,
        7,
    );

    let bad = format!("edition \"2099\"\n{base}");
    let diagnostics = change_published(&mut client, &uri, &bad, 2);
    let unknown = diagnostic(&diagnostics, "R-EDT-001");
    assert!(field(unknown, "message").str().unwrap().contains("L12"));

    let shadowed = "edition \"2026\"\nedition\nprocedure main\n  edition += 1\n";
    assert!(change_published(&mut client, &uri, shadowed, 3).is_empty());
    let header_hover = query_at(&mut client, "textDocument/hover", &uri, shadowed, 0);
    assert!(hover_text(&header_hover).contains("**edition**"));
    assert!(hover_text(&header_hover).contains("L12"));
    assert_eq!(
        query_at(&mut client, "textDocument/definition", &uri, shadowed, 0),
        Json::Null
    );
    let var_use = span(shadowed, "edition += 1");
    let var_decl = span(shadowed, "\nedition\n") + 1;
    let var_jump = query_at(
        &mut client,
        "textDocument/definition",
        &uri,
        shadowed,
        var_use,
    );
    expect_definition(&var_jump, &uri, shadowed, var_decl, "edition".len());
    client.close();
}
