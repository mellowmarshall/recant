#![doc = "Code action ranges past the end of the text, and the self-swap, contract `=` and misplaced `old` quick fixes, each verified against the full check pipeline, through LSP stdio."]
#[path = "../src/json.rs"]
mod json;
#[allow(dead_code)]
#[path = "ide/support.rs"]
mod support;
use json::{Json, number, object, string};
use support::*;

const URI: &str = "file:///codeaction-range-contract/main.rc";

const MODERN: &str = "edition \"2027\"\n";

const SWAP: &str = "Remove self-swap";
const EQ: &str = "Replace `=` with `==`";
const OLD: &str = "Remove `old(...)` wrapper";

fn codes(c: &mut Client, text: &str) -> Vec<String> {
    c.open(URI, text);
    c.result("textDocument/documentSymbol", doc(URI));
    c.diagnostics[URI]
        .array()
        .unwrap()
        .iter()
        .map(|d| field(d, "code").str().unwrap_or("").to_owned())
        .collect()
}

fn pos(line: usize, character: usize) -> Json {
    object([("line", number(line)), ("character", number(character))])
}

fn send(c: &mut Client, range: (Json, Json), only: Option<&str>) -> Json {
    let mut params = doc(URI);
    put(
        &mut params,
        "range",
        object([("start", range.0), ("end", range.1)]),
    );
    let only = only.map_or(Json::Null, |kind| Json::Array(vec![string(kind)]));
    let context = object([("diagnostics", Json::Array(vec![])), ("only", only)]);
    put(&mut params, "context", context);
    c.request("textDocument/codeAction", params)
}

fn request(c: &mut Client, range: (Json, Json), only: Option<&str>) -> Json {
    field(&send(c, range, only), "result").clone()
}

fn edits(text: &str, result: &Json) -> Vec<(String, String)> {
    let mut found = Vec::new();
    for action in result.array().unwrap() {
        let edited = if let Some(edit) = action.get("edit") {
            apply(text, field(field(edit, "changes"), URI))
        } else {
            continue;
        };
        found.push((field(action, "title").str().unwrap().to_owned(), edited));
    }
    found
}

fn offered(c: &mut Client, text: &str) -> Vec<(String, String)> {
    assert!(!codes(c, text).is_empty(), "{text}");
    let range = (position(text, 0), position(text, text.len()));
    let result = request(c, range, Some("quickfix"));
    edits(text, &result)
}

fn titles(c: &mut Client, text: &str) -> Vec<String> {
    offered(c, text).into_iter().map(|(t, _)| t).collect()
}

fn take(c: &mut Client, text: &str, title: &str) -> String {
    let found = offered(c, text);
    let hit = found.iter().find(|(t, _)| t == title);
    hit.unwrap_or_else(|| panic!("{title}: {found:?}"))
        .1
        .clone()
}

fn chain(c: &mut Client, text: &str, steps: &[&str]) -> String {
    let mut text = text.to_owned();
    for title in steps {
        text = take(c, &text, title);
    }
    assert_eq!(codes(c, &text), Vec::<String>::new(), "{text}");
    text
}

fn only(c: &mut Client, text: &str, code: &str, title: &str) -> String {
    assert_eq!(codes(c, text), [code], "{text}");
    assert_eq!(titles(c, text), [title], "{text}");
    chain(c, text, &[title])
}

fn withheld(c: &mut Client, text: &str, code: &str) {
    assert_eq!(codes(c, text), [code], "{text}");
    assert_eq!(titles(c, text), Vec::<String>::new(), "{text}");
}

#[test]
fn code_action_ranges_past_the_end_clamp_to_the_text() {
    let mut c = Client::start();
    c.initialize();
    let swap = format!("{MODERN}x: u32\nfn main() {{ x <=> x }}\n");
    assert_eq!(codes(&mut c, &swap), ["R-WF-005"]);
    let whole = (pos(0, 0), pos(999, 0));
    let result = request(&mut c, whole, Some("quickfix"));
    let found = edits(&swap, &result);
    assert_eq!(
        found,
        [(
            SWAP.to_owned(),
            format!("{MODERN}x: u32\nfn main() {{ }}\n")
        )]
    );
    let line_tail = (pos(0, 0), pos(2, 999));
    let found = edits(&swap, &request(&mut c, line_tail, Some("quickfix")));
    assert_eq!(found.len(), 1, "{found:?}");
    let beyond = (pos(999, 0), pos(1000, 0));
    let result = request(&mut c, beyond, Some("quickfix"));
    assert_eq!(result, Json::Array(vec![]));
    invalid(&send(&mut c, (pos(1000, 0), pos(999, 0)), None));

    let convert = format!(
        "{MODERN}enum Opt {{ None, Some(u32) }}\nconst fn a(o: Opt) -> u32 {{\n  if let Opt::Some(v) = o {{ v + 1 }} else {{ 0 }}\n}}\nx: u32\nfn main() {{ x += a(Opt::None) }}\n"
    );
    assert_eq!(codes(&mut c, &convert), Vec::<String>::new());
    let result = request(&mut c, (pos(0, 0), pos(999, 0)), None);
    let titles: Vec<String> = edits(&convert, &result)
        .into_iter()
        .map(|(t, _)| t)
        .collect();
    assert!(
        titles.iter().any(|t| t == "Convert if let to match"),
        "{titles:?}"
    );
    let beyond = (pos(999, 0), pos(1000, 0));
    assert_eq!(request(&mut c, beyond, None), Json::Array(vec![]));

    let extract = format!("{MODERN}x: u32\nfn main() {{\n  x += 1\n  x += 2\n}}\n");
    assert_eq!(codes(&mut c, &extract), Vec::<String>::new());
    let start = extract.find("x += 1").unwrap();
    let result = request(
        &mut c,
        (position(&extract, start), pos(999, 0)),
        Some("refactor.extract"),
    );
    assert!(result.array().unwrap().len() <= 1, "{result:?}");
    let result = request(
        &mut c,
        (pos(999, 0), pos(1000, 0)),
        Some("refactor.extract"),
    );
    assert_eq!(result, Json::Array(vec![]));
    let inner = (position(&extract, start), pos(4, 999));
    let result = request(&mut c, inner, Some("refactor.extract"));
    let found = edits(&extract, &result);
    assert_eq!(found.len(), 1, "{found:?}");
    assert_eq!(found[0].0, "Extract to reversible procedure");

    let mut params = doc(URI);
    put(
        &mut params,
        "range",
        object([("start", pos(999, 0)), ("end", pos(1000, 0))]),
    );
    put(
        &mut params,
        "options",
        object([("tabSize", number(2)), ("insertSpaces", Json::Bool(true))]),
    );
    invalid(&c.request("textDocument/rangeFormatting", params));
    c.close();
}

#[test]
fn self_swap_is_removed_in_every_statement_position() {
    let mut c = Client::start();
    c.initialize();
    let decls = "x: u32\ny: u32\nstruct P { x: u32 }\np: P\n";
    for (body, done) in [
        ("{\n  y += 1\n  x <=> x\n}", "{\n  y += 1\n}"),
        ("{ y += 1; x <=> x }", "{ y += 1 }"),
        ("{ x <=> x; y += 1 }", "{ y += 1 }"),
        ("{ x <=> x }", "{ }"),
        ("{ p.x <=> p.x }", "{ }"),
    ] {
        let text = format!("{MODERN}{decls}fn main() {body}\n");
        let fixed = only(&mut c, &text, "R-WF-005", SWAP);
        assert_eq!(fixed, format!("{MODERN}{decls}fn main() {done}\n"));
    }
    let legacy = only(&mut c, "x\n\nprocedure main\n  x <=> x\n", "R-WF-005", SWAP);
    assert_eq!(legacy, "x\n\nprocedure main\n  skip\n");
    for body in ["{\n  x <=> x // keep\n}", "{\n  y += 1; x <=> x // keep\n}"] {
        let text = format!("{MODERN}{decls}fn main() {body}\n");
        withheld(&mut c, &text, "R-WF-005");
    }
    c.close();
}

#[test]
fn contract_assignment_becomes_equality() {
    let mut c = Client::start();
    c.initialize();
    for (clause, done) in [
        ("requires x = 0", "requires x == 0"),
        ("ensures x = old(x) + 1", "ensures x == old(x) + 1"),
    ] {
        let text = format!("{MODERN}x: u32\nfn main()\n  {clause}\n{{ x += 1 }}\n");
        let fixed = only(&mut c, &text, "R-WF-022", EQ);
        assert_eq!(fixed, text.replacen(clause, done, 1));
    }
    let legacy = "x\n\nprocedure main\n  requires x = 0\n  x += 1\n";
    let fixed = only(&mut c, legacy, "R-WF-022", EQ);
    assert_eq!(fixed, legacy.replacen("x = 0", "x == 0", 1));
    for clause in ["requires x += 1", "ensures x <=> y"] {
        let text = format!("{MODERN}x: u32\ny: u32\nfn main()\n  {clause}\n{{ x += 1 }}\n");
        withheld(&mut c, &text, "R-WF-022");
    }
    c.close();
}

#[test]
fn misplaced_old_unwraps_to_its_place() {
    let mut c = Client::start();
    c.initialize();
    let decls =
        "const N: u32 = 3\nx: u32\ny: u32\ni: u32\na: [u32; 4]\nstruct P { x: u32 }\np: P\n";
    for (from, to) in [
        ("requires old(x) > 0", "requires x > 0"),
        ("requires old(a[i + 1]) == 0", "requires a[i + 1] == 0"),
        ("requires old(p.x) == 0", "requires p.x == 0"),
        ("ensures x == old(N) + 1", "ensures x == N + 1"),
    ] {
        let text = format!("{MODERN}{decls}fn main()\n  {from}\n{{ x += 1 }}\n");
        let fixed = only(&mut c, &text, "R-WF-023", OLD);
        assert_eq!(fixed, text.replacen(from, to, 1));
    }
    let text = format!("{MODERN}{decls}fn main() {{ y += old(x) }}\n");
    let fixed = only(&mut c, &text, "R-WF-023", OLD);
    assert_eq!(fixed, text.replacen("old(x)", "x", 1));
    let text = format!("{MODERN}{decls}fn main() {{ x += old(x) }}\n");
    withheld(&mut c, &text, "R-WF-023");
    let both =
        format!("{MODERN}{decls}fn main()\n  requires old(x) > 0\n  ensures x = 1\n{{ x += 1 }}\n");
    let mut found = codes(&mut c, &both);
    found.sort();
    assert_eq!(found, ["R-WF-022", "R-WF-023"]);
    let fixed = chain(&mut c, &both, &[EQ, OLD]);
    assert_eq!(
        fixed,
        both.replacen("old(x) > 0\n  ensures x = 1", "x > 0\n  ensures x == 1", 1)
    );
    c.close();
}
