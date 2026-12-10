#![doc = "documentSymbol struct/enum children and workspace/symbol variant and Owner::Member search through live stdio."]
#[path = "../src/json.rs"]
mod json;
#[allow(dead_code)]
#[path = "ide/support.rs"]
mod support;

use json::{Json, object, string};
use support::*;

const URI: &str = "file:///outline-1722/main.rc";

fn point(value: &Json) -> (u64, u64) {
    (
        field(value, "line").integer().unwrap(),
        field(value, "character").integer().unwrap(),
    )
}

fn inside(inner: &Json, outer: &Json) -> bool {
    point(field(outer, "start")) <= point(field(inner, "start"))
        && point(field(inner, "end")) <= point(field(outer, "end"))
}

fn check(symbol: &Json) {
    let range = field(symbol, "range");
    assert!(inside(field(symbol, "selectionRange"), range), "{symbol:?}");
    for child in children(symbol) {
        assert!(inside(field(child, "range"), range), "{child:?}");
        check(child);
    }
}

fn children(symbol: &Json) -> &[Json] {
    symbol
        .get("children")
        .and_then(Json::array)
        .unwrap_or_default()
}

fn outline(client: &mut Client, text: &str) -> Vec<Json> {
    client.open(URI, text);
    let result = client.result("textDocument/documentSymbol", doc(URI));
    let symbols = result.array().unwrap().to_vec();
    symbols.iter().for_each(check);
    symbols
}

fn kids(symbols: &[Json], name: &str) -> Vec<(String, u64)> {
    let symbol = symbols
        .iter()
        .find(|s| field(s, "name").str() == Some(name))
        .unwrap_or_else(|| panic!("{name}: {symbols:?}"));
    children(symbol)
        .iter()
        .map(|c| {
            (
                field(c, "name").str().unwrap().to_owned(),
                field(c, "kind").integer().unwrap(),
            )
        })
        .collect()
}

fn named(pairs: &[(&str, u64)]) -> Vec<(String, u64)> {
    pairs.iter().map(|(n, k)| ((*n).to_owned(), *k)).collect()
}

#[test]
fn document_symbols_nest_fields_variants_and_members() {
    let mut client = Client::start();
    client.initialize();
    let text = "edition \"2027\"\nstruct Point { x: u32, y: u32 }\nstruct Ring<const N: u32> { head: u32, data: [u32; N] }\nenum Mode { Idle, Busy }\nenum Shape { Empty, Add(u32), Rect { w: u32, h: u32 } }\nenum Choice<const N: u32> { Empty, Ready }\nimpl Point { const ZERO = 0; fn shift(&mut self, dst: &mut u32) { dst += self.x } }\nfn main() {}\n";
    let symbols = outline(&mut client, text);
    assert_eq!(kids(&symbols, "Point"), named(&[("x", 8), ("y", 8)]));
    assert_eq!(
        kids(&symbols, "Ring"),
        named(&[("N", 14), ("head", 8), ("data", 18)])
    );
    assert_eq!(kids(&symbols, "Mode"), named(&[("Idle", 22), ("Busy", 22)]));
    assert_eq!(
        kids(&symbols, "Shape"),
        named(&[("Empty", 22), ("Add", 22), ("Rect", 22)])
    );
    assert_eq!(
        kids(&symbols, "Choice"),
        named(&[("N", 14), ("Empty", 22), ("Ready", 22)])
    );
    let impls: Vec<_> = symbols
        .iter()
        .filter(|s| field(s, "kind").integer::<u64>() == Some(5))
        .collect();
    assert_eq!(impls.len(), 1);
    let methods: Vec<_> = children(impls[0])
        .iter()
        .map(|c| field(c, "name").str().unwrap())
        .collect();
    assert_eq!(methods, ["ZERO", "shift"]);
    assert!(kids(&symbols, "main").is_empty());
    client.close();
}

#[test]
fn document_symbols_survive_duplicates_and_incomplete_files() {
    let mut client = Client::start();
    client.initialize();
    let text =
        "edition \"2027\"\nstruct Dup { a: u32 }\nstruct Dup { b: u32, c: u32 }\nfn main() {}\n";
    let symbols = outline(&mut client, text);
    let dups: Vec<_> = symbols
        .iter()
        .filter(|s| field(s, "name").str() == Some("Dup"))
        .map(|s| {
            children(s)
                .iter()
                .map(|c| field(c, "name").str().unwrap())
                .collect::<Vec<_>>()
        })
        .collect();
    assert_eq!(dups, [vec!["a"], vec!["b", "c"]]);
    for text in [
        "",
        "edition \"2027\"\n",
        "edition \"2027\"\nstruct Half { x: u32,",
        "edition \"2027\"\nenum Open { A, B",
        "edition \"2027\"\nstruct",
    ] {
        outline(&mut client, text);
    }
    client.close();
}

struct Workspace(std::path::PathBuf);

impl Drop for Workspace {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn hits(client: &mut Client, query: &str) -> Vec<(String, u64, String, String)> {
    let result = client.result("workspace/symbol", object([("query", string(query))]));
    result
        .array()
        .unwrap()
        .iter()
        .map(|s| {
            (
                field(s, "name").str().unwrap().to_owned(),
                field(s, "kind").integer().unwrap(),
                s.get("containerName")
                    .and_then(Json::str)
                    .unwrap_or_default()
                    .to_owned(),
                field(field(s, "location"), "uri").str().unwrap().to_owned(),
            )
        })
        .collect()
}

#[test]
fn workspace_symbols_find_variants_and_qualified_members() {
    let dir = Workspace(
        std::env::temp_dir().join(format!("recant-1722/workspace-{}", std::process::id())),
    );
    std::fs::create_dir_all(&dir.0).unwrap();
    let lib = "edition \"2027\"\nenum Choice { Ready, Later }\nfn library() {}\n";
    std::fs::write(dir.0.join("lib.rc"), lib).unwrap();
    std::fs::write(
        dir.0.join("mid.rc"),
        "edition \"2027\"\nimport \"lib.rc\"\nfn middle() {}\n",
    )
    .unwrap();
    let uri = format!("file://{}", dir.0.join("main.rc").display());
    let lib_uri = format!("file://{}", dir.0.join("lib.rc").display());
    let text = "edition \"2027\"\nimport \"mid.rc\"\nstruct Point { x: u32 }\nenum Mode { Idle, Busy }\nimpl Point { const ZERO = 0; fn shift(&mut self, dst: &mut u32) { dst += self.x } }\nfn main() {}\n";
    let mut client = Client::start();
    client.initialize();
    client.open(&uri, text);
    let idle = (String::from("Idle"), 22, String::from("Mode"), uri.clone());
    assert_eq!(hits(&mut client, "Idle"), std::slice::from_ref(&idle));
    assert_eq!(hits(&mut client, "Mode::Idle"), std::slice::from_ref(&idle));
    assert_eq!(hits(&mut client, "mode::i"), [idle]);
    let ready = (
        String::from("Ready"),
        22,
        String::from("Choice"),
        lib_uri.clone(),
    );
    assert_eq!(hits(&mut client, "Ready"), std::slice::from_ref(&ready));
    assert_eq!(
        hits(&mut client, "choice::ready"),
        std::slice::from_ref(&ready)
    );
    for query in ["Point::shift", "point::SHIFT", "::sh"] {
        let found = hits(&mut client, query);
        assert_eq!(found.len(), 1, "{query}: {found:?}");
        assert_eq!((found[0].0.as_str(), found[0].1), ("shift", 12));
        assert_eq!(found[0].2, "Point");
    }
    let zero = hits(&mut client, "POINT::ZERO");
    assert_eq!(zero.len(), 1);
    assert_eq!((zero[0].0.as_str(), zero[0].1), ("ZERO", 14));
    for query in ["Wrong::Idle", "Mode::Ready", "Choice::Idle"] {
        assert!(hits(&mut client, query).is_empty(), "{query}");
    }
    assert!(
        !hits(&mut client, "")
            .iter()
            .any(|(name, ..)| name == "tag" || name.starts_with('$'))
    );
    client.open(&lib_uri, lib);
    assert_eq!(hits(&mut client, "choice::ready"), [ready]);
    let all = hits(&mut client, "");
    let mut unique = all.clone();
    unique.sort();
    unique.dedup();
    assert_eq!(unique.len(), all.len());
    client.close();
}
