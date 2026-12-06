#![doc = "IDE v4 endpoints exercised through the language server stdio transport."]
#[path = "../src/json.rs"]
mod json;
#[allow(dead_code)]
#[path = "ide/support.rs"]
mod support;

use json::{Json, number, object, string};
use support::*;

const URI: &str = "file:///ide-v4/main.rc";

fn prepare(client: &mut Client, uri: &str, text: &str, marker: &str) -> Json {
    let result = client.result(
        "textDocument/prepareCallHierarchy",
        at(uri, text, text.find(marker).unwrap()),
    );
    let items = result
        .array()
        .unwrap_or_else(|| panic!("{marker}: {result:?}"));
    assert_eq!(items.len(), 1);
    items[0].clone()
}

fn calls(client: &mut Client, item: &Json, incoming: bool) -> Vec<Json> {
    client
        .result(
            if incoming {
                "callHierarchy/incomingCalls"
            } else {
                "callHierarchy/outgoingCalls"
            },
            object([("item", item.clone())]),
        )
        .array()
        .unwrap()
        .to_vec()
}

fn location(
    client: &mut Client,
    uri: &str,
    text: &str,
    offset: usize,
    target_uri: &str,
    target_text: &str,
    target: &str,
) {
    let result = client.result("textDocument/typeDefinition", at(uri, text, offset));
    assert_ne!(result, Json::Null, "{}", &text[offset..]);
    assert_eq!(
        field(&result, "uri").str(),
        Some(target_uri),
        "{offset}: {result:?}"
    );
    let start = target_text.find(target).unwrap();
    assert_eq!(
        field(&result, "range"),
        &object([
            ("start", position(target_text, start)),
            (
                "end",
                position(
                    target_text,
                    start
                        + target
                            .split(|c: char| !c.is_alphanumeric() && c != '_')
                            .next()
                            .unwrap()
                            .len()
                )
            ),
        ])
    );
}

#[test]
fn capabilities_and_all_endpoints_survive_malformed_params() {
    let mut client = Client::start();
    let init = client.initialize();
    let caps = field(&init, "capabilities");
    assert_eq!(field(caps, "typeDefinitionProvider"), &Json::Bool(true));
    assert_eq!(field(caps, "callHierarchyProvider"), &Json::Bool(true));
    assert_eq!(
        field(caps, "codeLensProvider"),
        &object([("resolveProvider", Json::Bool(false))])
    );
    let text = "edition \"2027\"\nstruct P { x: u32 }\np: P\nfn main() {}\n";
    client.open(URI, text);
    for method in [
        "textDocument/typeDefinition",
        "textDocument/prepareCallHierarchy",
        "callHierarchy/incomingCalls",
        "callHierarchy/outgoingCalls",
        "textDocument/codeLens",
    ] {
        for params in [
            Json::Null,
            object([]),
            string("invalid"),
            number(-1),
            Json::Array(vec![]),
            object([("textDocument", Json::Null)]),
            object([("item", Json::Null)]),
            object([("item", object([("data", string("bad"))]))]),
        ] {
            let response = client.request(method, params);
            let expected = if matches!(
                method,
                "textDocument/typeDefinition" | "textDocument/prepareCallHierarchy"
            ) {
                Json::Null
            } else {
                Json::Array(Vec::new())
            };
            assert_eq!(field(&response, "result"), &expected, "{method}");
        }
    }
    for method in [
        "textDocument/typeDefinition",
        "textDocument/prepareCallHierarchy",
    ] {
        for pos in [
            Json::Null,
            object([]),
            object([("line", number(-1)), ("character", number(0))]),
            object([("line", number(999999)), ("character", number(0))]),
            object([("line", number(2)), ("character", number(999999))]),
        ] {
            let mut params = doc(URI);
            put(&mut params, "position", pos);
            assert_eq!(client.result(method, params), Json::Null);
        }
    }
    let main = prepare(&mut client, URI, text, "main()");
    for name in ["uri", "start", "name", "owner", "isConstFn"] {
        let mut item = main.clone();
        let mut data = field(&item, "data").clone();
        put(&mut data, name, Json::Array(vec![number(-1)]));
        put(&mut item, "data", data);
        assert!(calls(&mut client, &item, true).is_empty());
        assert!(calls(&mut client, &item, false).is_empty());
    }
    client.close();
}

#[test]
fn types_at_declarations_and_uses_in_all_binding_scopes() {
    let text = "edition \"2027\"\nstruct Point { x: u32 }\nenum Mode { Idle }\ntype Alias = Point\nstruct Box { inner: Point }\np: Point\npts: [Point; 4]\nmode: Mode\na: Alias\nb: Box\nconst ORIGIN: Point = Point { x: 0 }\nu: u32\nsigned: i64\nflag: bool\nconst fn read(arg: Point) -> u32 { arg.x }\nimpl Point { fn copy(&mut self, other: &Self) { self.x += other.x } }\nfn use_point(param: &Point) { u += param.x }\nfn main() {\n u += p.x + pts[0].x + mode.tag + a.x + b.inner.x + ORIGIN.x;\n with { let bound: Point = Point { x: 0 } } do { u += bound.x }\n local local_p: Point = Point { x: 0 } { u += local_p.x } delocal local_p = Point { x: 0 }\n}\n";
    let mut client = Client::start();
    client.initialize();
    client.open(URI, text);
    for (marker, ty) in [
        ("p: Point", "Point {"),
        ("p.x +", "Point {"),
        ("pts:", "Point {"),
        ("pts[0]", "Point {"),
        ("mode: Mode", "Mode {"),
        ("mode.tag", "Mode {"),
        ("a: Alias", "Alias ="),
        ("a.x", "Alias ="),
        ("inner: Point", "Point {"),
        ("inner.x", "Point {"),
        ("ORIGIN:", "Point {"),
        ("ORIGIN.x", "Point {"),
        ("other:", "Point {"),
        ("other.x", "Point {"),
        ("self.x", "Point {"),
        ("Self)", "Point {"),
        ("arg:", "Point {"),
        ("arg.x", "Point {"),
        ("param:", "Point {"),
        ("param.x", "Point {"),
        ("bound:", "Point {"),
        ("bound.x", "Point {"),
        ("local_p:", "Point {"),
        ("local_p.x", "Point {"),
    ] {
        location(
            &mut client,
            URI,
            text,
            text.find(marker).unwrap(),
            URI,
            text,
            ty,
        );
    }
    for marker in [
        "u: u32",
        "signed: i64",
        "flag: bool",
        "u += p",
        "2027",
        " += p",
    ] {
        assert_eq!(
            client.result(
                "textDocument/typeDefinition",
                at(URI, text, text.find(marker).unwrap())
            ),
            Json::Null,
            "{marker}"
        );
    }
    client.open(URI, "word value\nprocedure main\n value += 1\n");
    assert_eq!(
        client.result(
            "textDocument/typeDefinition",
            at(URI, "word value\nprocedure main\n value += 1\n", 5)
        ),
        Json::Null
    );
    client.close();
}

#[test]
fn type_definition_imports_aliases_and_utf16() {
    let types = "edition \"2027\"\nstruct Point { x: u32 }\ntype Alias = Point\n";
    let types_uri = "file:///ide-v4/types.rc";
    let mut client = Client::start();
    client.initialize();
    client.open(types_uri, types);
    for import in ["import \"types.rc\"", "import \"types.rc\" as t"] {
        let prefix = if import.ends_with("as t") { "t::" } else { "" };
        let text = format!(
            "edition \"2027\"\n{import}\np: {prefix}Point\na: {prefix}Alias\npts: [{prefix}Point; 4]\nx: u32\nfn main() {{ /* 🧪 */ x += p.x + a.x + pts[0].x }}\n"
        );
        client.open(URI, &text);
        for (marker, ty) in [
            ("p:", "Point {"),
            ("p.x", "Point {"),
            ("a:", "Alias ="),
            ("a.x", "Alias ="),
            ("pts:", "Point {"),
            ("pts[0]", "Point {"),
        ] {
            location(
                &mut client,
                URI,
                &text,
                text.find(marker).unwrap(),
                types_uri,
                types,
                ty,
            );
        }
        let mut params = doc(URI);
        let mut pos = position(&text, text.find('🧪').unwrap());
        let ch = field(&pos, "character").integer::<usize>().unwrap();
        put(&mut pos, "character", number(ch + 1));
        put(&mut params, "position", pos);
        assert_eq!(
            client.result("textDocument/typeDefinition", params),
            Json::Null
        );
    }
    client.close();
}

#[test]
fn call_hierarchy_methods_have_distinct_owners() {
    let text = "edition \"2027\"\nstruct A { x: u32 }\nstruct B { x: u32 }\na: A\nb: B\nimpl A { fn step(&mut self) { self.x += 1 } fn twice(&mut self) { cant self.step(); recant self.step() } }\nimpl B { fn step(&mut self) { self.x += 2 } }\nfn only_a() { cant a.step(); recant A::step(&mut a) }\nfn only_b() { cant b.step(); recant B::step(&mut b) }\nfn main() { cant only_a(); cant only_b() }\n";
    let mut client = Client::start();
    client.initialize();
    client.open(URI, text);
    let a = prepare(&mut client, URI, text, "step(&mut self) { self.x += 1");
    let b = prepare(&mut client, URI, text, "step(&mut self) { self.x += 2");
    for (target, owner, caller, count) in [(&a, "A", "only_a", 2), (&b, "B", "only_b", 1)] {
        assert_eq!(field(target, "kind").integer::<usize>(), Some(6));
        assert_eq!(field(field(target, "data"), "owner").str(), Some(owner));
        let incoming = calls(&mut client, target, true);
        assert_eq!(incoming.len(), count, "{incoming:?}");
        for edge in &incoming {
            let from = field(edge, "from");
            assert!([caller, "twice"].contains(&field(from, "name").str().unwrap()));
            assert_eq!(field(edge, "fromRanges").array().unwrap().len(), 2);
        }
        let from = prepare(&mut client, URI, text, &format!("{caller}()"));
        let outgoing = calls(&mut client, &from, false);
        assert_eq!(outgoing.len(), 1);
        assert_eq!(field(&outgoing[0], "to"), target);
        assert_eq!(field(&outgoing[0], "fromRanges").array().unwrap().len(), 2);
    }
    for (marker, target) in [
        ("step(); recant A", &a),
        ("step(&mut a)", &a),
        ("step(); recant B", &b),
        ("step(&mut b)", &b),
        ("step(); recant self", &a),
    ] {
        assert_eq!(prepare(&mut client, URI, text, marker), *target);
    }
    let lenses = client.result("textDocument/codeLens", doc(URI));
    assert_eq!(lenses.array().unwrap().len(), 6);
    client.close();
}

#[test]
fn const_function_edges_and_badges() {
    let text = "edition \"2027\"\nconst fn base(x: u32) -> u32 { x + 1 }\nconst fn twice(x: u32) -> u32 { base(x) + base(x) }\nout: u32\nfn main() { out += twice(2) + base(1) }\n";
    let mut client = Client::start();
    client.initialize();
    client.open(URI, text);
    let base = prepare(&mut client, URI, text, "base(x:");
    let twice = prepare(&mut client, URI, text, "twice(x:");
    assert_eq!(field(field(&base, "data"), "isConstFn"), &Json::Bool(true));
    assert_eq!(prepare(&mut client, URI, text, "base(x) +"), base);
    assert_eq!(prepare(&mut client, URI, text, "twice(2)"), twice);
    let incoming = calls(&mut client, &base, true);
    assert_eq!(incoming.len(), 2);
    assert_eq!(
        incoming
            .iter()
            .map(|edge| field(edge, "fromRanges").array().unwrap().len())
            .sum::<usize>(),
        3
    );
    let outgoing = calls(&mut client, &twice, false);
    assert_eq!(outgoing.len(), 1);
    assert_eq!(field(&outgoing[0], "to"), &base);
    assert_eq!(field(&outgoing[0], "fromRanges").array().unwrap().len(), 2);
    let lenses = client.result("textDocument/codeLens", doc(URI));
    let titles: Vec<_> = lenses
        .array()
        .unwrap()
        .iter()
        .map(|lens| field(field(lens, "command"), "title").str().unwrap())
        .collect();
    assert_eq!(titles[0], "const fn · compile-time · 2 callers");
    assert_eq!(titles[1], "const fn · compile-time · 1 callers");
    client.close();
}

#[test]
fn disk_diamond_imports_and_open_importers_are_deduplicated() {
    let temp = std::env::temp_dir()
        .join("recant-1303")
        .join(format!("modules-{}", std::process::id()));
    std::fs::create_dir_all(&temp).unwrap();
    let lib = "edition \"2027\"\nfn leaf() {}\nfn f() { cant leaf(); recant leaf() }\n";
    let left = "edition \"2027\"\nimport \"lib.rc\" as lib\nfn left() { cant lib::f() }\n";
    let right = "edition \"2027\"\nimport \"lib.rc\" as lib\nfn right() { cant lib::f() }\n";
    let main = "edition \"2027\"\nimport \"left.rc\"\nimport \"right.rc\"\nfn main() { cant left(); cant right() }\n";
    for (name, text) in [
        ("lib.rc", lib),
        ("left.rc", left),
        ("right.rc", right),
        ("main.rc", main),
    ] {
        std::fs::write(temp.join(name), text).unwrap();
    }
    let uri = |name: &str| format!("file://{}", temp.join(name).display());
    let mut client = Client::start();
    client.initialize();
    client.open(&uri("main.rc"), main);
    let root = prepare(&mut client, &uri("main.rc"), main, "main()");
    let branches = calls(&mut client, &root, false);
    assert_eq!(branches.len(), 2);
    let branch = field(&branches[0], "to");
    let f = field(&calls(&mut client, branch, false)[0], "to").clone();
    assert_eq!(field(&f, "name").str(), Some("f"));
    assert_eq!(field(&f, "uri").str(), Some(uri("lib.rc").as_str()));
    let incoming = calls(&mut client, &f, true);
    assert_eq!(incoming.len(), 2);
    assert!(
        incoming
            .iter()
            .all(|edge| field(edge, "fromRanges").array().unwrap().len() == 1)
    );
    let leaf = calls(&mut client, &f, false);
    assert_eq!(leaf.len(), 1);
    assert_eq!(field(&leaf[0], "fromRanges").array().unwrap().len(), 2);
    client.open(&uri("left.rc"), left);
    assert_eq!(prepare(&mut client, &uri("left.rc"), left, "f()"), f);
    assert_eq!(calls(&mut client, &f, true), incoming);
    let extra = "edition \"2027\"\nimport \"lib.rc\" as lib\nfn extra() { cant lib::f() }\n";
    client.open(&uri("extra.rc"), extra);
    assert_eq!(calls(&mut client, &f, true).len(), 3);
    client.close();
    std::fs::remove_dir_all(temp).unwrap();
}

fn titles(client: &mut Client, text: &str) -> Vec<String> {
    client.open(URI, text);
    let lenses = client.result("textDocument/codeLens", doc(URI));
    lenses
        .array()
        .unwrap()
        .iter()
        .map(|lens| {
            assert_eq!(field(field(lens, "command"), "command").str(), Some(""));
            let range = field(lens, "range");
            let start = byte(text, field(range, "start"));
            let end = byte(text, field(range, "end"));
            assert!(end > start);
            field(field(lens, "command"), "title")
                .str()
                .unwrap()
                .to_owned()
        })
        .collect()
}

#[test]
fn live_energy_lenses_modern_legacy_and_broken_buffers() {
    let mut client = Client::start();
    client.initialize();
    for text in [
        "edition \"2027\"\nx: u32\nfn step() { x += 1 }\nfn other() { cant step() }\nfn main() { cant step(); recant step() }\n",
        "u32 x\nprocedure step\n x += 1\nprocedure other\n call step\nprocedure main\n call step;\n uncall step\n",
    ] {
        let labels = titles(&mut client, text);
        assert_eq!(labels.len(), 3, "{text}: {labels:?}");
        assert_eq!(labels[0], "0 erased bits · 1 data · 2 callers");
        assert_eq!(labels[1], "0 erased bits · 1 data · 0 callers");
        assert_eq!(labels[2], "0 erased bits · 2 data · 0 callers");
        let step = prepare(&mut client, URI, text, "step");
        let incoming = calls(&mut client, &step, true);
        assert_eq!(incoming.len(), 2);
        assert_eq!(
            incoming
                .iter()
                .map(|e| field(e, "fromRanges").array().unwrap().len())
                .sum::<usize>(),
            3,
            "{text}: {incoming:?}"
        );
        let main = prepare(&mut client, URI, text, "main");
        assert_eq!(field(&calls(&mut client, &main, false)[0], "to"), &step);
    }
    let updated =
        "edition \"2027\"\nx: u32\nfn step() { x += 1; x += 2 }\nfn main() { cant step() }\n";
    assert_eq!(
        titles(&mut client, updated)[0],
        "0 erased bits · 2 data · 1 callers"
    );
    let broken =
        "edition \"2027\"\nx: u32\nfn step() { x += missing }\nfn main() { cant step() }\n";
    assert_eq!(titles(&mut client, broken), ["1 callers", "0 callers"]);
    let partial = "edition \"2027\"\nfn step() {}\nfn main() { cant step(); broken +";
    assert_eq!(titles(&mut client, partial), ["1 callers", "0 callers"]);
    client.close();
}

#[test]
fn lenses_refresh_after_edits_with_nonzero_erasure_and_method_costs() {
    let mut client = Client::start();
    client.initialize();
    let modern = "edition \"2027\"\nx: u32\nfn clear() { burn x }\nfn main() { cant clear() }\n";
    let legacy = "u32 x\nprocedure clear\n burn x\nprocedure main\n call clear\n";
    for text in [modern, legacy] {
        assert_eq!(
            titles(&mut client, text),
            [
                "32 erased bits · 0 data · 1 callers",
                "32 erased bits · 0 data · 0 callers"
            ]
        );
    }
    client.open(URI, modern);
    let updated = modern.replace("burn x", "x += 1; x += 2");
    change(&mut client, URI, &updated, 2);
    let lenses = client.result("textDocument/codeLens", doc(URI));
    assert_eq!(
        field(field(&lenses.array().unwrap()[0], "command"), "title").str(),
        Some("0 erased bits · 2 data · 1 callers")
    );
    change(
        &mut client,
        URI,
        &updated.replace("x += 2", "x += unknown"),
        3,
    );
    let lenses = client.result("textDocument/codeLens", doc(URI));
    assert_eq!(
        field(field(&lenses.array().unwrap()[0], "command"), "title").str(),
        Some("1 callers")
    );
    let methods = "edition \"2027\"\nstruct A { x: u32 }\nstruct B { x: u32 }\na: A\nb: B\nimpl A { fn step(&mut self) { self.x += 1 } }\nimpl B { fn step(&mut self) { self.x += 1; self.x += 2 } }\nfn main() { cant a.step(); recant b.step() }\n";
    assert_eq!(
        titles(&mut client, methods),
        [
            "0 erased bits · 1 data · 1 callers",
            "0 erased bits · 2 data · 1 callers",
            "0 erased bits · 3 data · 0 callers"
        ]
    );
    client.close();
}

#[test]
fn call_ranges_are_utf16_sorted_and_exclude_comments_and_strings() {
    let text = "edition \"2027\"\r\nx: u32\r\nfn step<const N: u32>() { x += N }\r\nfn main() { /* 🧪 */ cant step::<2>(); recant step::<2>(); // cant step::<2>()\r\n with { let bytes = b\"step()\" } do {}\r\n}\r\n";
    let mut client = Client::start();
    client.initialize();
    client.open(URI, text);
    let step = prepare(&mut client, URI, text, "step<const");
    let main = prepare(&mut client, URI, text, "main()");
    assert_eq!(prepare(&mut client, URI, text, "step::<2>()"), step);
    let outgoing = calls(&mut client, &main, false);
    assert_eq!(outgoing.len(), 1);
    let ranges = field(&outgoing[0], "fromRanges").array().unwrap();
    let expected: Vec<_> = text
        .match_indices("step::<2>")
        .take(2)
        .map(|(start, _)| {
            object([
                ("start", position(text, start)),
                ("end", position(text, start + 4)),
            ])
        })
        .collect();
    assert_eq!(ranges, expected);
    let incoming = calls(&mut client, &step, true);
    assert_eq!(incoming.len(), 1);
    assert_eq!(field(&incoming[0], "fromRanges").array().unwrap(), expected);
    assert_eq!(field(&incoming[0], "from"), &main);
    for offset in [
        text.find("// cant").unwrap() + 8,
        text.find("b\"step").unwrap() + 3,
        text.find("{}\r\n").unwrap(),
        text.len(),
    ] {
        assert_eq!(
            client.result("textDocument/prepareCallHierarchy", at(URI, text, offset)),
            Json::Null
        );
    }
    for (name, value) in [
        ("start", number(999999)),
        ("uri", string("file:///unknown.rc")),
        ("name", string("missing")),
    ] {
        let mut unknown = step.clone();
        let mut data = field(&unknown, "data").clone();
        put(&mut data, name, value);
        put(&mut unknown, "data", data);
        assert!(calls(&mut client, &unknown, true).is_empty());
        assert!(calls(&mut client, &unknown, false).is_empty());
    }
    client.close();
}

#[test]
fn scalar_alias_and_typed_constant_keep_the_alias_target() {
    let text = "edition \"2027\"\ntype Count = u32\nconst LIMIT: Count = 4\nvalue: Count\nfn main() { value += LIMIT }\n";
    let mut client = Client::start();
    client.initialize();
    client.open(URI, text);
    for marker in ["LIMIT:", "LIMIT }", "value:", "value +="] {
        location(
            &mut client,
            URI,
            text,
            text.find(marker).unwrap(),
            URI,
            text,
            "Count =",
        );
    }
    client.close();
}

fn change(client: &mut Client, uri: &str, text: &str, version: usize) {
    client.send(object([
        ("jsonrpc", string("2.0")),
        ("method", string("textDocument/didChange")),
        (
            "params",
            object([
                (
                    "textDocument",
                    object([("uri", string(uri)), ("version", number(version))]),
                ),
                (
                    "contentChanges",
                    Json::Array(vec![object([("text", string(text))])]),
                ),
            ]),
        ),
    ]));
}
