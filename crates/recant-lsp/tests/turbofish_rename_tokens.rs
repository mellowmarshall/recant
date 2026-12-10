#![doc = "Turbofish callee lookup past comparisons, reserved rename names, and semantic token parity, over stdio."]
#[path = "../src/json.rs"]
mod json;
#[allow(dead_code)]
#[path = "ide/support.rs"]
mod support;
use json::{Json, object};
use support::*;

const LIB: &str = r#"edition "2027"
fn sum<const N: u32>(dst: &mut u32) { dst += N }
"#;

const SOURCE: &str = r#"edition "2027"
import "lib.rc" as lib
const ARR: [u32; 2] = [3, 4]
const YES: bool = true
const NO: bool = false
struct Point { x: u32 }
struct Ring<const N: u32> { head: u32 }
const fn pick(a: u32) -> u32 {
  let _ = a
  a
}
const fn at<const N: u32>(a: u32) -> u32 { a + N }
const A: u32 = at::<(ARR[(1 > 0) as u32])>(5)
const B: u32 = at::<((0 < 1) as u32)>(6)
const D: u32 = at::<at::<1>(2)>(7)
const P: Point = Point::new(3)
const V: u32 = P.value()
out: u32
r: Ring<4>
impl Point {
  const fn new(x: u32) -> Self { Self { x: x } }
  const fn value(self) -> u32 { self.x }
}
impl<const N: u32> Ring<N> {
  fn bump(&mut self, k: &u32) { self.head += k }
  fn make(dst: &mut u32) { dst += N }
}
fn add<const N: u32>(dst: &mut u32) { dst += N }
fn main() {
  cant add::<(ARR[(1 > 0) as u32])>(&mut out)
  cant add::<((0 < 1) as u32)>(&mut out)
  out += A + B + D + V
}
"#;

const LEGACY: &str = "true\nfalse\nplain\nprocedure main\n true += 1\n false += 1\n plain += 1\n";

const CONST_TAIL: &str = "out: u32\n";
const PROC_TAIL: &str = "  out += A + B + D + V\n";
const ADD: &str = "fn add<const N: u32>(dst: &mut u32)";
const AT: &str = "const fn at<const N: u32>(a: u32) -> u32";

struct Session {
    client: Client,
    uri: String,
    dir: std::path::PathBuf,
}

impl Session {
    fn start(name: &str) -> Self {
        let dir = std::env::temp_dir().join(format!("recant-1762-{name}-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join("lib.rc"), LIB).unwrap();
        let uri = format!("file://{}", dir.join("main.rc").display());
        let mut client = Client::start();
        client.initialize();
        client.open(&uri, SOURCE);
        Self { client, uri, dir }
    }

    fn edit(&mut self, tail: &str, line: &str) -> String {
        let text = SOURCE.replacen(tail, &format!("{line}\n{tail}"), 1);
        assert_ne!(text, SOURCE);
        self.client.open(&self.uri, &text);
        text
    }

    fn help(&mut self, tail: &str, typed: &str, rest: &str) -> Json {
        let text = self.edit(tail, &format!("{typed}{rest}"));
        let offset = text.find(typed).unwrap() + typed.len();
        self.client
            .result("textDocument/signatureHelp", at(&self.uri, &text, offset))
    }

    fn tokens(&mut self, text: &str) -> Vec<(usize, String, usize, usize)> {
        self.client.open(&self.uri, text);
        let result = self
            .client
            .result("textDocument/semanticTokens/full", doc(&self.uri));
        let data: Vec<usize> = field(&result, "data")
            .array()
            .unwrap()
            .iter()
            .map(|n| n.integer().unwrap())
            .collect();
        let lines: Vec<&str> = text.split('\n').collect();
        let (mut line, mut character) = (0, 0);
        data.chunks(5)
            .map(|item| {
                character = if item[0] == 0 {
                    character + item[1]
                } else {
                    item[1]
                };
                line += item[0];
                let word = lines[line][character..character + item[2]].to_owned();
                (line, word, item[3], item[4])
            })
            .collect()
    }

    fn finish(mut self) {
        self.client.close();
    }
}

impl Drop for Session {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.dir);
    }
}

fn label(help: &Json) -> String {
    assert_ne!(*help, Json::Null);
    field(&field(help, "signatures").array().unwrap()[0], "label")
        .str()
        .unwrap()
        .to_owned()
}

fn line_of(text: &str, marker: &str) -> usize {
    let offset = text.find(marker).unwrap();
    text[..offset].bytes().filter(|b| *b == b'\n').count()
}

fn whole(text: &str) -> Json {
    object([
        ("start", position(text, 0)),
        ("end", position(text, text.len())),
    ])
}

fn kinds(tokens: &[(usize, String, usize, usize)], line: usize, word: &str) -> Vec<(usize, usize)> {
    tokens
        .iter()
        .filter(|t| t.0 == line && t.1 == word)
        .map(|t| (t.2, t.3))
        .collect()
}

#[test]
fn signature_help_finds_the_callee_past_comparisons_in_a_turbofish() {
    let mut s = Session::start("signature");
    for (tail, typed, expected) in [
        (PROC_TAIL, "  cant add::<ARR[1 > 0]>(", ADD),
        (PROC_TAIL, "  cant add::<ARR[0 < 1]>(", ADD),
        (PROC_TAIL, "  cant add::<(1 > 0)>(", ADD),
        (PROC_TAIL, "  cant add::<{ 1 > 0 }>(", ADD),
        (PROC_TAIL, "  cant add::<at::<1>>(", ADD),
        (PROC_TAIL, "  cant add::<1 < 2>(", ADD),
        (
            PROC_TAIL,
            "  cant lib::sum::<ARR[1 > 0]>(",
            "fn sum<const N: u32>(dst: &mut u32)",
        ),
        (
            PROC_TAIL,
            "  cant Ring::<ARR[1 > 0]>::make(",
            "fn make(dst: &mut u32)",
        ),
        (CONST_TAIL, "const Z: u32 = at::<ARR[1 > 0]>(", AT),
        (CONST_TAIL, "const Z: u32 = at::<(1 > 0)>(", AT),
        (CONST_TAIL, "const Z: u32 = at::<{ 1 > 0 }>(", AT),
        (CONST_TAIL, "const Z: u32 = at::<at::<1>>(", AT),
        (CONST_TAIL, "const Z: u32 = at::<1 < 2>(", AT),
    ] {
        let help = s.help(tail, typed, "");
        assert_eq!(label(&help), expected, "{typed}");
        assert_eq!(
            field(&help, "activeParameter").integer::<usize>(),
            Some(0),
            "{typed}"
        );
    }
    s.finish();
}

#[test]
fn shifts_and_comparisons_are_not_mistaken_for_a_turbofish() {
    let mut s = Session::start("negative");
    for (tail, typed, rest) in [
        (PROC_TAIL, "  out += x >> (", "y + 1)"),
        (PROC_TAIL, "  out += a < b && c < d >> (", "y + 1)"),
        (CONST_TAIL, "const Z: u32 = ARR[0] >> (", "ARR[1] + 1)"),
        (
            CONST_TAIL,
            "const Z: bool = ARR[0] < A && B < D >> (",
            "ARR[1] + 1)",
        ),
        (CONST_TAIL, "const Z: u32 = at::<1>(2) >> (", "ARR[1] + 1)"),
    ] {
        assert_eq!(s.help(tail, typed, rest), Json::Null, "{typed}");
    }
    s.finish();
}

#[test]
fn inlay_hints_name_arguments_of_turbofish_calls_with_comparisons() {
    let mut s = Session::start("inlay");
    let mut params = doc(&s.uri);
    put(&mut params, "range", whole(SOURCE));
    let hints = s.client.result("textDocument/inlayHint", params);
    let shown: Vec<(usize, String, String)> = hints
        .array()
        .unwrap()
        .iter()
        .filter(|hint| hint.get("kind").and_then(Json::integer::<usize>) == Some(2))
        .map(|hint| {
            let position = field(hint, "position");
            let line: usize = field(position, "line").integer().unwrap();
            let offset = byte(SOURCE, position);
            let end = offset + SOURCE[offset..].find('\n').unwrap();
            (
                line,
                field(hint, "label").str().unwrap().to_owned(),
                SOURCE[offset..end].to_owned(),
            )
        })
        .collect();
    for (marker, name, rest) in [
        ("const A: u32", "a:", "5)"),
        ("const B: u32", "a:", "6)"),
        ("const D: u32", "a:", "2)>(7)"),
        ("const D: u32", "a:", "7)"),
        ("  cant add::<(ARR", "dst:", "&mut out)"),
        ("  cant add::<((0 < 1)", "dst:", "&mut out)"),
    ] {
        let expected = (line_of(SOURCE, marker), name.to_owned(), rest.to_owned());
        assert!(shown.contains(&expected), "{marker}: {shown:?}");
    }
    s.finish();
}

#[test]
fn call_hierarchy_and_code_lens_count_mid_edit_turbofish_calls() {
    let mut s = Session::start("calls");
    let lines = [
        "  cant add::<ARR[1 > 0]>(&mut out)",
        "  cant add::<at::<1>>(&mut out)",
        "  cant lib::sum::<ARR[0 < 1]>(&mut out)",
    ];
    let text = s.edit(PROC_TAIL, &lines.join("\n"));
    let uri = s.uri.clone();
    let offset = text.find("fn add<").unwrap() + 3;
    let items = s
        .client
        .result("textDocument/prepareCallHierarchy", at(&uri, &text, offset));
    let item = items.array().unwrap()[0].clone();
    let incoming = s
        .client
        .result("callHierarchy/incomingCalls", object([("item", item)]));
    let incoming = incoming.array().unwrap();
    assert_eq!(incoming.len(), 1);
    assert_eq!(
        field(field(&incoming[0], "from"), "name").str(),
        Some("main")
    );
    let ranges = |call: &Json| -> Vec<usize> {
        field(call, "fromRanges")
            .array()
            .unwrap()
            .iter()
            .map(|range| field(field(range, "start"), "line").integer().unwrap())
            .collect()
    };
    assert_eq!(
        ranges(&incoming[0]),
        [
            line_of(&text, "  cant add::<(ARR"),
            line_of(&text, "  cant add::<((0 < 1)"),
            line_of(&text, lines[0]),
            line_of(&text, lines[1]),
        ]
    );
    let offset = text.find("fn main").unwrap() + 3;
    let items = s
        .client
        .result("textDocument/prepareCallHierarchy", at(&uri, &text, offset));
    let item = items.array().unwrap()[0].clone();
    let outgoing = s
        .client
        .result("callHierarchy/outgoingCalls", object([("item", item)]));
    let sum = outgoing
        .array()
        .unwrap()
        .iter()
        .find(|call| field(field(call, "to"), "name").str() == Some("sum"))
        .unwrap();
    assert_eq!(ranges(sum), [line_of(&text, lines[2])]);
    let lenses = s.client.result("textDocument/codeLens", doc(&uri));
    let declared = line_of(&text, "fn add<");
    let lens = lenses
        .array()
        .unwrap()
        .iter()
        .find(|lens| {
            field(field(field(lens, "range"), "start"), "line").integer::<usize>() == Some(declared)
        })
        .unwrap();
    let title = field(field(lens, "command"), "title").str().unwrap();
    assert!(title.ends_with("1 callers"), "{title}");
    s.finish();
}

#[test]
fn definition_and_hover_resolve_turbofish_callees_with_comparisons() {
    let mut s = Session::start("definition");
    let uri = s.uri.clone();
    for (tail, line, name, declaration, signature, file) in [
        (
            PROC_TAIL,
            "  cant add::<ARR[1 > 0]>(&mut out)",
            "add::<ARR",
            "fn add<",
            ADD,
            "main.rc",
        ),
        (
            PROC_TAIL,
            "  cant add::<at::<1>>(&mut out)",
            "add::<at",
            "fn add<",
            ADD,
            "main.rc",
        ),
        (
            PROC_TAIL,
            "  cant Ring::<ARR[1 > 0]>::make(&mut out)",
            "make(&mut",
            "fn make(",
            "fn make(dst: &mut u32)",
            "main.rc",
        ),
        (
            PROC_TAIL,
            "  cant lib::sum::<ARR[1 > 0]>(&mut out)",
            "sum::<ARR",
            "fn sum<",
            "fn sum<const N: u32>(dst: &mut u32)",
            "lib.rc",
        ),
        (
            CONST_TAIL,
            "const Z: u32 = at::<ARR[1 > 0]>(5)",
            "at::<ARR[1 > 0]",
            "const fn at<",
            AT,
            "main.rc",
        ),
        (
            CONST_TAIL,
            "const Z: u32 = at::<at::<1>>(5)",
            "at::<at::<1>>",
            "const fn at<",
            AT,
            "main.rc",
        ),
    ] {
        let text = s.edit(tail, line);
        let offset = text.find(line).unwrap() + line.find(name).unwrap();
        let hover = s
            .client
            .result("textDocument/hover", at(&uri, &text, offset));
        let shown = field(field(&hover, "contents"), "value").str().unwrap();
        assert!(shown.contains(signature), "{line}: {shown}");
        let definition = s
            .client
            .result("textDocument/definition", at(&uri, &text, offset));
        assert!(
            field(&definition, "uri").str().unwrap().ends_with(file),
            "{line}: {definition:?}"
        );
        let declared = if file == "lib.rc" { LIB } else { text.as_str() };
        assert_eq!(
            field(field(field(&definition, "range"), "start"), "line").integer::<usize>(),
            Some(line_of(declared, declaration)),
            "{line}"
        );
    }
    s.finish();
}

#[test]
fn rename_rejects_boolean_literal_names() {
    let mut s = Session::start("rename");
    let uri = s.uri.clone();
    for marker in ["let _ = a", "true\n", "false\n"] {
        let offset = SOURCE.find(marker).unwrap() + marker.find(['_', 't', 'f']).unwrap();
        assert_eq!(
            s.client
                .result("textDocument/prepareRename", at(&uri, SOURCE, offset)),
            Json::Null,
            "{marker}"
        );
    }
    let offset = SOURCE.find("out: u32").unwrap();
    assert_ne!(
        s.client
            .result("textDocument/prepareRename", at(&uri, SOURCE, offset)),
        Json::Null
    );
    for name in ["true", "false"] {
        invalid(
            &s.client
                .request("textDocument/rename", rename(&uri, SOURCE, offset, name)),
        );
    }
    for name in ["_x", "true_val", "false_flag"] {
        let edit = s
            .client
            .result("textDocument/rename", rename(&uri, SOURCE, offset, name));
        let changed = apply(SOURCE, field(field(&edit, "changes"), &uri));
        assert_eq!(changed.matches(name).count(), 4, "{name}");
        assert!(changed.contains(&format!("{name}: u32\n")), "{name}");
    }
    s.client.open(&uri, LEGACY);
    for marker in ["true\n", "false\n", " true +=", " false +="] {
        let offset = LEGACY.find(marker).unwrap() + marker.find(['t', 'f']).unwrap();
        assert_eq!(
            s.client
                .result("textDocument/prepareRename", at(&uri, LEGACY, offset)),
            Json::Null,
            "{marker}"
        );
    }
    let offset = LEGACY.find("plain").unwrap();
    for name in ["true", "false"] {
        invalid(
            &s.client
                .request("textDocument/rename", rename(&uri, LEGACY, offset, name)),
        );
    }
    let edit = s.client.result(
        "textDocument/rename",
        rename(&uri, LEGACY, offset, "true_val"),
    );
    let changed = apply(LEGACY, field(field(&edit, "changes"), &uri));
    assert_eq!(changed.matches("true_val").count(), 2);
    s.finish();
}

#[test]
fn semantic_tokens_classify_impl_const_fns_and_boolean_literals() {
    let mut fresh = Client::start();
    let legend = fresh.initialize();
    fresh.close();
    let mut s = Session::start("tokens");
    let legend = field(
        field(field(&legend, "capabilities"), "semanticTokensProvider"),
        "legend",
    )
    .encode();
    assert_eq!(
        legend,
        r#"{"tokenModifiers":["declaration","readonly","secret"],"tokenTypes":["keyword","type","struct","enum","enumMember","function","method","variable","property","number","string","operator","comment"]}"#
    );
    let text = SOURCE.replacen(
        CONST_TAIL,
        &format!("const W: bool = P.true\n{CONST_TAIL}"),
        1,
    );
    let tokens = s.tokens(&text);
    for (marker, word, expected) in [
        ("  const fn new(", "new", vec![(6, 3)]),
        ("  const fn value(", "value", vec![(6, 3)]),
        ("const P: Point", "new", vec![(6, 2)]),
        ("const V: u32", "value", vec![(6, 2)]),
        ("const fn pick(", "pick", vec![(5, 3)]),
        ("const fn at<", "at", vec![(5, 3)]),
        ("const A: u32", "at", vec![(5, 2)]),
        ("const D: u32", "at", vec![(5, 2), (5, 2)]),
        ("  fn bump(", "bump", vec![(6, 1)]),
        ("fn add<", "add", vec![(5, 1)]),
        ("  cant add::<(ARR", "add", vec![(5, 0)]),
        ("const YES: bool", "true", vec![(0, 0)]),
        ("const NO: bool", "false", vec![(0, 0)]),
        ("const YES: bool", "YES", vec![(7, 3)]),
        ("const W: bool", "true", vec![]),
    ] {
        assert_eq!(
            kinds(&tokens, line_of(&text, marker), word),
            expected,
            "{marker} {word}"
        );
    }
    let tokens = s.tokens(LEGACY);
    for (line, word, expected) in [
        (0, "true", (7, 1)),
        (1, "false", (7, 1)),
        (2, "plain", (7, 1)),
        (4, "true", (7, 0)),
        (5, "false", (7, 0)),
        (6, "plain", (7, 0)),
    ] {
        assert_eq!(kinds(&tokens, line, word), [expected], "{line} {word}");
    }
    s.finish();
}
