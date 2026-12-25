#![doc = "Indexed method receivers such as `cant pts[i].bump()` resolve to the value, never to a same-named procedure, over stdio."]

use crate::json::{Json, object};
use crate::protocol::*;
use std::collections::BTreeMap;

const URI: &str = "file:///indexed-receivers/main.rc";
const HEAD: &str = "edition \"2027\"\nstruct P { x: u32 }\ni: u32\nt: u32\np: P\npts: [P; 2]\nimpl P {\n  fn bump(&mut self) { self.x += 1 }\n  fn peek(&self, out: &mut u32) { out += self.x }\n}\n";
const PROCS: &str = "fn pts() { t += 1 }\nfn p() { t += 2 }\n";
const BODY: &str = "fn main() {\n  cant pts[i].bump()\n  recant pts[i].peek(&mut t)\n  cant p.bump()\n  t += pts[i].x\n  t += p.x\n";
const CALLS: &str = "  cant pts()\n  cant p()\n";
const LOCAL: &str = "edition \"2027\"\nstruct P { x: u32 }\nstruct A { pts: [P; 2] }\ni: u32\na: A\nall: [P; 2]\nimpl P { fn bump(&mut self) { self.x += 1 } }\nfn f(pts: &mut [P; 2]) { cant pts[0].bump() }\nfn main() {\n  cant a.pts[i].bump()\n  cant f(&mut all)\n}\n";

#[doc = "The fixture, with or without the free procedures `pts` and `p` that share the names of the globals."]
fn source(shadowed: bool) -> String {
    if shadowed {
        format!("{HEAD}{PROCS}{BODY}{CALLS}}}\n")
    } else {
        format!("{HEAD}{BODY}}}\n")
    }
}

#[doc = "Opens the text on the server and asserts it reported zero diagnostics."]
fn open_clean(c: &mut Client, text: &str) {
    c.open(URI, text);
    c.result("textDocument/documentSymbol", doc(URI));
    assert_eq!(c.diagnostics[URI].array().map(<[Json]>::len), Some(0));
}

fn locate(text: &str, pre: &str, name: &str) -> usize {
    let needle = format!("{pre}{name}");
    text.find(&needle)
        .unwrap_or_else(|| panic!("Missing {needle:?}"))
        + pre.len()
}

fn offsets(text: &str, wants: &[(&str, &str)]) -> Vec<usize> {
    let mut found: Vec<usize> = wants
        .iter()
        .map(|(pre, name)| locate(text, pre, name))
        .collect();
    found.sort_unstable();
    found
}

fn hover(c: &mut Client, text: &str, offset: usize) -> String {
    let hit = c.result("textDocument/hover", at(URI, text, offset));
    field(field(&hit, "contents"), "value")
        .str()
        .unwrap()
        .into()
}

fn jump(c: &mut Client, method: &str, text: &str, offset: usize) -> usize {
    let hit = c.result(method, at(URI, text, offset));
    assert_eq!(field(&hit, "uri").str(), Some(URI));
    byte(text, field(field(&hit, "range"), "start"))
}

fn references(c: &mut Client, text: &str, offset: usize) -> Vec<usize> {
    let mut params = at(URI, text, offset);
    put(
        &mut params,
        "context",
        object([("includeDeclaration", Json::Bool(true))]),
    );
    let mut found: Vec<usize> = c
        .result("textDocument/references", params)
        .array()
        .unwrap()
        .iter()
        .map(|hit| byte(text, field(field(hit, "range"), "start")))
        .collect();
    found.sort_unstable();
    found
}

fn renamed(c: &mut Client, text: &str, offset: usize, name: &str) -> String {
    let edit = c.result("textDocument/rename", rename(URI, text, offset, name));
    apply(text, field(field(&edit, "changes"), URI))
}

fn kinds(c: &mut Client, text: &str, offset: usize) -> BTreeMap<usize, usize> {
    c.result("textDocument/documentHighlight", at(URI, text, offset))
        .array()
        .unwrap()
        .iter()
        .map(|mark| {
            (
                byte(text, field(field(mark, "range"), "start")),
                field(mark, "kind").integer().unwrap(),
            )
        })
        .collect()
}

fn marks(text: &str, wants: &[(&str, &str, usize)]) -> BTreeMap<usize, usize> {
    wants
        .iter()
        .map(|(pre, name, kind)| (locate(text, pre, name), *kind))
        .collect()
}

fn compiles(text: &str) -> bool {
    recant_syntax::contracts::parse_file_with(
        std::path::Path::new("/indexed-receivers/main.rc"),
        text,
        &|_| Err(std::io::ErrorKind::NotFound.into()),
    )
    .is_ok()
}

const ARRAY_USES: [(&str, &str); 4] = [
    ("p: P\n", "pts"),
    ("  cant ", "pts[i].bump"),
    ("  recant ", "pts[i].peek"),
    ("t += ", "pts[i].x"),
];
const RECORD_USES: [(&str, &str); 3] =
    [("t: u32\n", "p: P"), ("cant ", "p.bump"), ("t += ", "p.x")];

#[test]
fn hover_shows_the_array_and_the_method() {
    let mut c = Client::start();
    c.initialize();
    for shadowed in [false, true] {
        let text = source(shadowed);
        open_clean(&mut c, &text);
        for pre in ["  cant ", "  recant ", "t += "] {
            let shown = hover(&mut c, &text, locate(&text, pre, "pts[i]"));
            assert!(shown.contains("pts: [P; 2]"), "{pre:?}: {shown}");
            assert!(!shown.contains("fn pts"), "{pre:?}: {shown}");
        }
        for pre in ["cant ", "t += "] {
            let shown = hover(&mut c, &text, locate(&text, pre, "p."));
            assert!(shown.contains("p: P"), "{pre:?}: {shown}");
            assert!(!shown.contains("fn p"), "{pre:?}: {shown}");
        }
        let shown = hover(&mut c, &text, locate(&text, "cant pts[i].", "bump"));
        assert!(shown.contains("fn bump(&mut self)"), "{shown}");
        assert!(shown.contains("procedure · P"), "{shown}");
        let shown = hover(&mut c, &text, locate(&text, "recant pts[i].", "peek"));
        assert!(shown.contains("fn peek(&self, out: &mut u32)"), "{shown}");
        if shadowed {
            let shown = hover(&mut c, &text, locate(&text, "  cant ", "pts()"));
            assert!(shown.contains("fn pts()"), "{shown}");
        }
        c.did_close(URI);
    }
    c.close();
}

#[test]
fn definition_and_type_definition_jump_to_the_value() {
    const DEFINITION: &str = "textDocument/definition";
    const TYPE: &str = "textDocument/typeDefinition";
    let mut c = Client::start();
    c.initialize();
    for shadowed in [false, true] {
        let text = source(shadowed);
        open_clean(&mut c, &text);
        let array = locate(&text, "p: P\n", "pts");
        let record = locate(&text, "t: u32\n", "p: P");
        let owner = locate(&text, "struct ", "P {");
        for pre in ["  cant ", "  recant ", "t += "] {
            let cursor = locate(&text, pre, "pts[i]");
            assert_eq!(jump(&mut c, DEFINITION, &text, cursor), array, "{pre:?}");
            assert_eq!(jump(&mut c, TYPE, &text, cursor), owner, "{pre:?}");
        }
        for pre in ["cant ", "t += "] {
            let cursor = locate(&text, pre, "p.");
            assert_eq!(jump(&mut c, DEFINITION, &text, cursor), record, "{pre:?}");
            assert_eq!(jump(&mut c, TYPE, &text, cursor), owner, "{pre:?}");
        }
        assert_eq!(
            jump(
                &mut c,
                DEFINITION,
                &text,
                locate(&text, "cant pts[i].", "bump")
            ),
            locate(&text, "fn ", "bump")
        );
        assert_eq!(
            jump(
                &mut c,
                DEFINITION,
                &text,
                locate(&text, "recant pts[i].", "peek")
            ),
            locate(&text, "fn ", "peek")
        );
        if shadowed {
            assert_eq!(
                jump(&mut c, DEFINITION, &text, locate(&text, "  cant ", "pts()")),
                locate(&text, "fn ", "pts()")
            );
            assert_eq!(
                jump(&mut c, DEFINITION, &text, locate(&text, "  cant ", "p()")),
                locate(&text, "fn ", "p()")
            );
        }
        c.did_close(URI);
    }
    c.close();
}

#[test]
fn references_and_rename_keep_values_and_procedures_apart() {
    let mut c = Client::start();
    c.initialize();
    for shadowed in [false, true] {
        let text = source(shadowed);
        open_clean(&mut c, &text);
        let cursor = locate(&text, "  cant ", "pts[i]");
        assert_eq!(
            references(&mut c, &text, cursor),
            offsets(&text, &ARRAY_USES)
        );
        assert_eq!(
            references(&mut c, &text, locate(&text, "cant ", "p.bump")),
            offsets(&text, &RECORD_USES)
        );
        let edited = renamed(&mut c, &text, cursor, "items");
        assert_eq!(
            edited,
            text.replace("pts: [P; 2]", "items: [P; 2]")
                .replace("pts[i]", "items[i]")
        );
        assert!(edited.contains("  cant items[i].bump()\n  recant items[i].peek(&mut t)\n"));
        assert!(compiles(&edited));
        if shadowed {
            assert!(edited.contains("fn pts() {") && edited.contains("  cant pts()\n"));
            let procedure = locate(&text, "fn ", "pts()");
            let uses = offsets(&text, &[("fn ", "pts()"), ("  cant ", "pts()")]);
            assert_eq!(references(&mut c, &text, procedure), uses);
            let edited = renamed(&mut c, &text, procedure, "go");
            assert_eq!(edited, text.replace("pts()", "go()"));
            assert!(compiles(&edited));
            assert_eq!(
                references(&mut c, &text, locate(&text, "  cant ", "p()")),
                offsets(&text, &[("fn ", "p()"), ("  cant ", "p()")])
            );
        }
        c.did_close(URI);
    }
    c.close();
}

#[test]
fn highlight_marks_receiver_writes_and_reads() {
    let mut c = Client::start();
    c.initialize();
    for shadowed in [false, true] {
        let text = source(shadowed);
        open_clean(&mut c, &text);
        let array = marks(
            &text,
            &[
                ("p: P\n", "pts", 3),
                ("  cant ", "pts[i].bump", 3),
                ("  recant ", "pts[i].peek", 2),
                ("t += ", "pts[i].x", 2),
            ],
        );
        for (pre, name) in ARRAY_USES {
            assert_eq!(kinds(&mut c, &text, locate(&text, pre, name)), array);
        }
        let record = marks(
            &text,
            &[
                ("t: u32\n", "p: P", 3),
                ("cant ", "p.bump", 3),
                ("t += ", "p.x", 2),
            ],
        );
        for (pre, name) in RECORD_USES {
            assert_eq!(kinds(&mut c, &text, locate(&text, pre, name)), record);
        }
        if shadowed {
            for name in ["pts()", "p()"] {
                let procedure = marks(&text, &[("fn ", name, 3), ("  cant ", name, 2)]);
                for pre in ["fn ", "  cant "] {
                    assert_eq!(kinds(&mut c, &text, locate(&text, pre, name)), procedure);
                }
            }
        }
        c.did_close(URI);
    }
    c.close();
}

#[test]
fn completion_and_signature_help_follow_the_indexed_receiver() {
    let mut c = Client::start();
    c.initialize();
    for shadowed in [false, true] {
        let text = source(shadowed);
        open_clean(&mut c, &text);
        let help = c.result(
            "textDocument/signatureHelp",
            at(URI, &text, locate(&text, "cant pts[i].bump(", "")),
        );
        let label = field(&field(&help, "signatures").array().unwrap()[0], "label");
        assert!(label.str().unwrap().starts_with("fn bump("), "{label:?}");
        let help = c.result(
            "textDocument/signatureHelp",
            at(URI, &text, locate(&text, "recant pts[i].peek(", "")),
        );
        let label = field(&field(&help, "signatures").array().unwrap()[0], "label");
        assert!(label.str().unwrap().starts_with("fn peek("), "{label:?}");
        c.did_close(URI);
        let partial = text.replace("  cant pts[i].bump()\n", "  cant pts[i].\n");
        c.open(URI, &partial);
        let list = c.result(
            "textDocument/completion",
            at(URI, &partial, locate(&partial, "  cant pts[i].", "")),
        );
        let items = list.get("items").unwrap_or(&list).array().unwrap();
        let labels: Vec<&str> = items
            .iter()
            .map(|item| field(item, "label").str().unwrap())
            .collect();
        assert_eq!(labels, ["x", "bump", "peek"]);
        c.did_close(URI);
    }
    c.close();
}

#[test]
fn parameter_and_nested_field_arrays_resolve() {
    const DEFINITION: &str = "textDocument/definition";
    const TYPE: &str = "textDocument/typeDefinition";
    let mut c = Client::start();
    c.initialize();
    open_clean(&mut c, LOCAL);
    let owner = locate(LOCAL, "struct ", "P {");
    let method = locate(LOCAL, "fn ", "bump");
    let parameter = locate(LOCAL, "fn f(", "pts");
    let cursor = locate(LOCAL, "{ cant ", "pts[0]");
    let shown = hover(&mut c, LOCAL, cursor);
    assert!(shown.contains("pts: &mut [P; 2]"), "{shown}");
    assert_eq!(jump(&mut c, DEFINITION, LOCAL, cursor), parameter);
    assert_eq!(jump(&mut c, TYPE, LOCAL, cursor), owner);
    assert_eq!(
        jump(&mut c, DEFINITION, LOCAL, locate(LOCAL, "pts[0].", "bump")),
        method
    );
    assert_eq!(
        kinds(&mut c, LOCAL, cursor),
        marks(LOCAL, &[("fn f(", "pts", 3), ("{ cant ", "pts[0]", 3)])
    );
    let member = locate(LOCAL, "struct A { ", "pts");
    let cursor = locate(LOCAL, "cant a.", "pts[i]");
    let shown = hover(&mut c, LOCAL, cursor);
    assert!(shown.contains("pts: [P; 2]"), "{shown}");
    assert_eq!(jump(&mut c, DEFINITION, LOCAL, cursor), member);
    assert_eq!(jump(&mut c, TYPE, LOCAL, cursor), owner);
    assert_eq!(
        jump(
            &mut c,
            DEFINITION,
            LOCAL,
            locate(LOCAL, "a.pts[i].", "bump")
        ),
        method
    );
    assert_eq!(
        kinds(&mut c, LOCAL, cursor),
        marks(
            LOCAL,
            &[("struct A { ", "pts", 3), ("cant a.", "pts[i]", 3)]
        )
    );
    assert_eq!(
        kinds(&mut c, LOCAL, locate(LOCAL, "cant ", "a.pts")),
        marks(LOCAL, &[("i: u32\n", "a: A", 3), ("cant ", "a.pts", 3)])
    );
    c.close();
}
