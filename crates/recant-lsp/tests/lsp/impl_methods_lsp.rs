#![doc = "Inherent method language server requests over stdio."]

use crate::protocol::{at, doc, field};
use crate::queries::{completion_labels, hover_markdown, started};
use std::collections::BTreeMap;

#[test]
fn impl_methods_stdio_features() {
    let uri = "file:///impl-methods.rc";
    let src = "edition \"2027\"\nstruct P { x: u32 }\nenum Mode { Idle }\np: P\nmode: Mode\ndelta: u32\ntotal: u32\nimpl P { fn add(&mut self, dx: &u32, out: &mut u32) { self.x += dx; out += dx } fn init(target: &mut P) {} }\nimpl Mode { fn step(&mut self) {} }\nfn main() { cant p.add(&delta, &mut total); cant P::add(&mut p, &delta, &mut total); cant mode.step(); cant Mode::step(&mut mode) }\n";
    let mut client = started();
    client.open(uri, src);
    let mut results = BTreeMap::new();
    for (id, method, marker) in [
        (2, "hover", "p.ad"),
        (3, "definition", "p.ad"),
        (4, "definition", "P::ad"),
        (5, "completion", "p."),
        (6, "completion", "mode."),
        (7, "signatureHelp", "p.add(&delta,"),
        (8, "signatureHelp", "P::add(&mut p, &delta,"),
        (11, "hover", "fn ad"),
        (12, "hover", "imp"),
        (13, "completion", "P::"),
        (14, "completion", "Mode::"),
        (15, "hover", "cant P::"),
        (16, "definition", "cant P::"),
        (17, "hover", "cant Mod"),
        (18, "definition", "cant Mod"),
        (19, "hover", "cant p."),
    ] {
        let end = match id {
            15 | 16 | 19 => src.find(marker).unwrap() + "cant ".len(),
            _ => src.find(marker).unwrap() + marker.len(),
        };
        let res = client.result(&format!("textDocument/{method}"), at(uri, src, end));
        results.insert(id, res);
    }
    let syms = client.result("textDocument/documentSymbol", doc(uri));
    client.close();

    let hover = field(field(&results[&2], "contents"), "value")
        .str()
        .unwrap();
    assert!(
        hover.contains("fn add(&mut self, dx: &u32, out: &mut u32)"),
        "{hover}"
    );
    for id in [3, 4] {
        assert_eq!(field(&results[&id], "uri").str(), Some(uri));
        let start = field(field(&results[&id], "range"), "start");
        assert_eq!(field(start, "line").integer(), Some(7));
        assert_eq!(field(start, "character").integer(), Some(12));
    }
    let labels: Vec<_> = results[&5]
        .array()
        .unwrap()
        .iter()
        .map(|x| field(x, "label").str().unwrap())
        .collect();
    assert!(
        labels.contains(&"add") && labels.contains(&"x") && !labels.contains(&"init"),
        "{labels:?}"
    );
    assert!(
        results[&6]
            .array()
            .unwrap()
            .iter()
            .any(|x| field(x, "label").str() == Some("step"))
    );
    for (id, count, active) in [(7, 2, 1), (8, 3, 2)] {
        let sig = &results[&id];
        assert_eq!(field(sig, "activeParameter").integer(), Some(active));
        let first = &field(sig, "signatures").array().unwrap()[0];
        assert_eq!(field(first, "parameters").array().unwrap().len(), count);
        assert_eq!(
            field(first, "label").str().unwrap().contains("self"),
            count == 3
        );
    }
    let block = syms
        .array()
        .unwrap()
        .iter()
        .find(|s| field(s, "name").str() == Some("impl P"))
        .unwrap();
    assert_eq!(field(block, "children").array().unwrap().len(), 2);
    let def_hover = field(field(&results[&11], "contents"), "value")
        .str()
        .unwrap();
    assert!(
        def_hover.contains("Worst-case energy events:"),
        "{def_hover}"
    );
    let kw_hover = field(field(&results[&12], "contents"), "value")
        .str()
        .unwrap();
    assert!(kw_hover.contains("**impl**"), "{kw_hover}");
    let struct_assoc: Vec<_> = results[&13]
        .array()
        .unwrap()
        .iter()
        .map(|x| field(x, "label").str().unwrap())
        .collect();
    assert!(
        struct_assoc.contains(&"add") && struct_assoc.contains(&"init"),
        "{struct_assoc:?}"
    );
    let enum_assoc: Vec<_> = results[&14]
        .array()
        .unwrap()
        .iter()
        .map(|x| field(x, "label").str().unwrap())
        .collect();
    assert!(
        enum_assoc.contains(&"Idle") && enum_assoc.contains(&"step"),
        "{enum_assoc:?}"
    );
    let p_hover = field(field(&results[&15], "contents"), "value")
        .str()
        .unwrap();
    assert!(p_hover.contains("struct P"), "{p_hover}");
    assert_eq!(
        field(field(field(&results[&16], "range"), "start"), "line").integer(),
        Some(1)
    );
    let mode_hover = field(field(&results[&17], "contents"), "value")
        .str()
        .unwrap();
    assert!(mode_hover.contains("enum Mode"), "{mode_hover}");
    assert_eq!(
        field(field(field(&results[&18], "range"), "start"), "line").integer(),
        Some(2)
    );
    let recv_hover = field(field(&results[&19], "contents"), "value")
        .str()
        .unwrap();
    assert!(recv_hover.contains("p: P"), "{recv_hover}");
}

#[test]
fn impl_methods_partial_block_self_completion() {
    let uri = "file:///partial-impl.rc";
    let mut client = started();
    for src in [
        "edition \"2027\"\nstruct Point { x: u32 }\nimpl Point {\n    fn bump(&mut self) { self.x += 1 }\n    fn work(&mut self) { cant self. }\n}\n",
        "edition \"2027\"\nstruct Point { x: u32 }\nimpl Point {\n    fn bump(&mut self) { self.x += 1 }\n    fn work(&mut self) { cant self.",
    ] {
        client.open(uri, src);
        let end = src.find("cant self.").unwrap() + "cant self.".len();
        let labels = completion_labels(&mut client, uri, src, end);
        assert!(
            labels.iter().any(|l| l == "x") && labels.iter().any(|l| l == "bump"),
            "{src}: {labels:?}"
        );
    }
    client.close();
}

#[test]
fn impl_keyword_hover_not_shadowed_by_impl_variable() {
    let uri = "file:///impl-shadow.rc";
    let src = "edition \"2027\"\nimpl: u32\nstruct P { x: u32 }\nimpl P { fn bump(&mut self) { self.x += 1 } }\nfn main() { impl += 1 }\n";
    let mut client = started();
    client.open(uri, src);
    let offset = src.find("impl P").unwrap() + 1;
    let value = hover_markdown(&mut client, uri, src, offset).unwrap();
    assert!(value.contains("**impl**"), "{value}");
    client.close();
}
