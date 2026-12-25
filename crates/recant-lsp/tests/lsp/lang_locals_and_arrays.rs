#![doc = "Local arrays, local records, multi-dimensional arrays, and record arrays over LSP stdio."]

use crate::json::Json;
use crate::protocol::{Client, at, field, file_uri};
use crate::queries::{completion_labels, started};
use std::collections::BTreeMap;
use std::path::Path;

#[test]
fn local_arrays_stdio_hover_definition_completion_closed_and_eof() {
    let uri = "file:///local-arrays.rc";
    let mut client = started();
    for body in [
        "local buf: [u32; 4] { out ^= buf[0] } delocal buf\n}",
        "local buf: [u32; 4] { out ^= buf",
        "with { let buf: [u32; 4]; buf[0] += 1 } do { out ^= buf[0] }\n}",
        "with { let buf: [u32; 4]; buf[0] += 1 } do { out ^= buf",
        "let buf: [u32; 4]; out ^= buf[0]\n}",
        "let buf: [u32; 4]; out ^= buf",
    ] {
        let source = format!("edition \"2027\"\nout: u32\nfn main() {{\n{body}");
        client.open(uri, &source);
        let offset = source.find("out ^= buf").unwrap() + "out ^= b".len();
        let hover = client.result("textDocument/hover", at(uri, &source, offset));
        let def = client.result("textDocument/definition", at(uri, &source, offset));
        let comp = completion_labels(&mut client, uri, &source, offset);
        assert!(
            hover.encode().contains("buf: [u32; 4]"),
            "{source}\n{hover:?}"
        );
        assert_eq!(
            field(field(field(&def, "range"), "start"), "line").integer(),
            Some(3),
            "{def:?}"
        );
        assert!(comp.iter().any(|l| l == "buf"), "{source}\n{comp:?}");
    }
    client.close();
}

#[test]
fn local_records_and_indexed_method_stdio_features() {
    let uri = "file:///local-records.rc";
    let source = "edition \"2027\"\nstruct Point { x: u32 }\npts: [Point; 4]\ni: u32\ndx: u32\nimpl Point { fn add(&mut self, delta: &u32) { self.x += delta } }\nfn main() { local tmp: Point { cant tmp.add(&dx); recant tmp.add(&dx) } delocal tmp; with { let value: Point } do { cant value.add(&dx); recant value.add(&dx) }; cant pts[i].add(&dx) }\n";
    let mut client = started();
    client.open(uri, source);
    let mut results = BTreeMap::new();
    for (id, method, marker) in [
        (2, "completion", "tmp."),
        (3, "completion", "value."),
        (4, "completion", "pts[i]."),
        (5, "hover", "tmp.ad"),
        (6, "hover", "pts[i].ad"),
        (7, "definition", "tmp.ad"),
        (8, "definition", "pts[i].ad"),
        (9, "signatureHelp", "pts[i].add("),
        (10, "signatureHelp", "tmp.add("),
    ] {
        let offset = source.find(marker).unwrap() + marker.len();
        let req = format!("textDocument/{method}");
        results.insert(id, client.result(&req, at(uri, source, offset)));
    }
    client.close();

    for id in [2, 3, 4] {
        let items = results[&id].array().unwrap();
        for label in ["x", "add"] {
            assert!(
                items.iter().any(|i| field(i, "label").str() == Some(label)),
                "{id}: {items:?}"
            );
        }
    }
    for id in [5, 6] {
        let text = results[&id].encode();
        assert!(
            text.contains("fn add(&mut self, delta: &u32)"),
            "{id}: {text}"
        );
    }
    for id in [7, 8] {
        assert_eq!(field(&results[&id], "uri").str(), Some(uri));
        assert_eq!(
            field(field(field(&results[&id], "range"), "start"), "line").integer(),
            Some(5)
        );
    }
    for id in [9, 10] {
        let sig = &field(&results[&id], "signatures").array().unwrap()[0];
        let label = field(sig, "label").str().unwrap();
        assert!(
            label.contains("delta: &u32") && !label.contains("self"),
            "{id}: {label}"
        );
    }
}

#[test]
fn local_records_completion_during_incomplete_typing() {
    let uri = "file:///partial-local.rc";
    let mut client = started();
    for (source, marker) in [
        (
            "edition \"2027\"\nstruct Point { x: u32 }\nimpl Point { fn add(&mut self, d: &u32) { self.x += d } }\nfn main() { local tmp: Point { tmp. } delocal tmp }\n",
            "tmp.",
        ),
        (
            "edition \"2027\"\nstruct Point { x: u32 }\nimpl Point { fn add(&mut self, d: &u32) { self.x += d } }\nfn main() { local tmp: Point { tmp.",
            "tmp.",
        ),
        (
            "edition \"2027\"\nstruct Point { x: u32 }\nimpl Point { fn add(&mut self, d: &u32) { self.x += d } }\nfn main() { with { let value: Point } do { value. } }\n",
            "value.",
        ),
        (
            "edition \"2027\"\nstruct Point { x: u32 }\nimpl Point { fn add(&mut self, d: &u32) { self.x += d } }\nfn main() { with { let value: Point } do { value.",
            "value.",
        ),
        (
            "edition \"2027\"\nstruct Point { x: u32 }\nimpl Point { fn add(&mut self, d: &u32) { self.x += d } }\nfn main() { let value: Point\n value.",
            "value.",
        ),
        (
            "edition \"2027\"\nstruct Point { x: u32 }\nimpl Point { fn add(&mut self, d: &u32) { self.x += d }\n fn work(&mut self) { local tmp: Point { tmp. } delocal tmp } }\n",
            "tmp.",
        ),
    ] {
        client.open(uri, source);
        let offset = source.rfind(marker).unwrap() + marker.len();
        let labels = completion_labels(&mut client, uri, source, offset);
        for label in ["x", "add"] {
            assert!(
                labels.iter().any(|l| l == label),
                "missing {label} for `{source}`: {labels:?}"
            );
        }
    }
    client.close();
}

#[test]
fn multi_dim_stdio_hover_definition_completion() {
    let uri = "file:///multi-dim/main.rc";
    let src = "edition \"2027\"\nconst M: [[u32; 2]; 2] = [[1, 2]; 2]\nstruct Frame { grid: [[u32; 2]; 2] }\nmat: [[u32; 2]; 2]\nf: Frame\nout: u32\nfn read(a: &[[u32; 2]; 2]) { out ^= a[0][1] }\nfn main() { local tmp: [[u32; 2]; 2] { out ^= tmp[0][1] } delocal tmp; out ^= mat[0][1]; out ^= f.grid[0][1]; out ^= M[0][1] }\n";
    let mut client = started();
    client.open(uri, src);
    for (marker, name) in [
        ("out ^= a", "a"),
        ("out ^= tmp", "tmp"),
        ("out ^= mat", "mat"),
        ("f.grid", "grid"),
        ("out ^= M", "M"),
    ] {
        for method in ["hover", "definition", "completion"] {
            let end =
                src.rfind(marker).unwrap() + marker.len() - usize::from(method != "completion");
            let req = format!("textDocument/{method}");
            let result = client.result(&req, at(uri, src, end));
            let text = result.encode();
            assert_ne!(text, "null", "{method} {marker}: {text}");
            if method == "hover" {
                assert!(text.contains("[[u32; 2]; 2]"), "{marker}: {text}");
            }
            if method == "definition" {
                assert!(text.contains("range"), "{text}");
            }
            if method == "completion" {
                assert!(
                    result
                        .array()
                        .unwrap()
                        .iter()
                        .any(|item| field(item, "label").str() == Some(name)),
                    "{marker}: {text}"
                );
            }
        }
    }
    client.close();
}

fn check_record_arrays(client: &mut Client, file: &str, markers: &[(&str, &str)]) {
    let path = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../spec/lang/ed2027")
        .join(file)
        .canonicalize()
        .unwrap();
    let source = std::fs::read_to_string(&path).unwrap();
    let uri = file_uri(&path);
    client.open(&uri, &source);
    for &(prefix, field_name) in markers {
        let end = source.find(prefix).unwrap() + prefix.len();
        for method in ["completion", "definition", "hover"] {
            let offset = if method == "completion" { end } else { end + 1 };
            let req = format!("textDocument/{method}");
            let res = client.result(&req, at(&uri, &source, offset));
            let text = res.encode();
            assert_ne!(text, "null", "{method} {field_name}: {text}");
            match method {
                "completion" => assert!(
                    text.contains(&format!(r#""label":"{field_name}""#)),
                    "{text}"
                ),
                "definition" => assert!(
                    text.contains(r#""uri":"file://"#) && text.contains(r#""range":{"#),
                    "{text}"
                ),
                "hover" => assert!(
                    (field_name == "tag" || text.contains(field_name)) && text.contains("field"),
                    "{text}"
                ),
                _ => unreachable!(),
            }
        }
    }
    assert_eq!(client.diagnostics[&uri], Json::Array(vec![]));
}

#[test]
fn record_array_fields_resolve_after_indexing_over_stdio() {
    let mut client = started();
    check_record_arrays(
        &mut client,
        "record_arrays.rc",
        &[
            ("pts[index].", "x"),
            ("segs[index].a.", "y"),
            ("scene.pts[index].", "x"),
            ("modes[index].", "tag"),
            ("points[0].", "x"),
        ],
    );
    check_record_arrays(
        &mut client,
        "qualified_record_arrays.rc",
        &[
            ("pts[0].", "wide"),
            ("other[0].", "x"),
            ("scene.pts[0].", "x"),
            ("modes[0].", "tag"),
            ("values[0].", "tag"),
        ],
    );
    client.close();
}
