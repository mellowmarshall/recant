#![doc = "Call hierarchy and caller lenses follow call targets typed without an argument list, through receiver indexes and turbofish arguments, over stdio."]
#[path = "../src/json.rs"]
mod json;
#[allow(dead_code)]
#[path = "ide/support.rs"]
mod support;
use json::{Json, object};
use support::*;

const URI: &str = "file:///call-hierarchy-receivers/main.rc";
const HEAD: &str = "edition \"2027\"\nstruct P { x: u32 }\ni: u32\nj: u32\nt: u32\npts: [P; 2]\nimpl P { fn bump(&mut self) { self.x += 1 } }\n";
const NESTED: &str = "edition \"2027\"\nstruct Q { y: u32 }\nstruct P { x: u32, inner: Q }\nstruct S { pts: [P; 2] }\ni: u32\ns: S\nimpl Q { fn bump(&mut self) { self.y += 1 } }\nimpl P { fn bump(&mut self) { self.x += 1 } }\nfn main() {\n  cant s.pts[i].bump\n  cant s.pts[i].inner.bump\n}\n";
const BOXED: &str = "edition \"2027\"\nstruct Boxed<const N: u32> { x: u32 }\nb: Boxed<4>\nimpl<const N: u32> Boxed<N> { fn bump(&mut self) { self.x += N } }\nfn main() {\n  cant Boxed::<4>::bump(&mut b)\n  recant Boxed::<4>::bump\n}\n";
const GRID: &str = "edition \"2027\"\nstruct P { x: u32 }\ni: u32\nj: u32\ngrid: [[P; 2]; 2]\nimpl P { fn bump(&mut self) { self.x += 1 } }\nfn grid() { i += 1 }\nfn main() {\n  cant grid[i][j].bump\n  recant grid[i][j].bump()\n}\n";
const LEGACY: &str = "u32 x\nprocedure step\n x += 1\nprocedure main\n call step;\n uncall step\n";
const LIBRARY: &str = "edition \"2027\"\nstruct Point { x: u32 }\nimpl Point { fn bump(&mut self) { self.x += 1 } }\nfn helper<const N: u32>(out: &mut u32) { out += N }\nfn plain(out: &mut u32) { out += 1 }\n";
const IMPORTER: &str = "edition \"2027\"\nimport \"t.rc\" as t\ni: u32\npts: [t::Point; 2]\nfn near() { i += 1 }\nfn wide<const N: u32>() { i += N }\nfn main() {\n  cant near\n  cant wide::<4>\n  cant t::plain\n  cant t::helper::<4>\n  cant pts[i].bump\n}\n";
const IMPORTER_VALID: &str = "edition \"2027\"\nimport \"t.rc\" as t\ni: u32\npts: [t::Point; 2]\nfn near() { i += 1 }\nfn wide<const N: u32>() { i += N }\nfn main() {\n  cant near()\n  cant wide::<4>()\n  cant t::plain(&mut i)\n  cant t::helper::<4>(&mut i)\n  cant pts[i].bump()\n}\n";

#[doc = "The count of diagnostics the server published for the document."]
fn diagnostics(c: &mut Client, uri: &str) -> usize {
    c.result("textDocument/documentSymbol", doc(uri));
    c.diagnostics[uri].array().map(<[Json]>::len).unwrap()
}

#[doc = "A server with the text open, after it reported the expected count of diagnostics."]
fn opened(text: &str, expected: usize) -> Client {
    let mut c = Client::start();
    c.initialize();
    c.open(URI, text);
    assert_eq!(diagnostics(&mut c, URI), expected, "{text}");
    c
}

fn locate(text: &str, pre: &str, name: &str) -> usize {
    let needle = format!("{pre}{name}");
    text.find(&needle)
        .unwrap_or_else(|| panic!("Missing {needle:?}"))
        + pre.len()
}

fn prepare(c: &mut Client, uri: &str, text: &str, pre: &str, name: &str) -> Json {
    let result = c.result(
        "textDocument/prepareCallHierarchy",
        at(uri, text, locate(text, pre, name)),
    );
    let items = result
        .array()
        .unwrap_or_else(|| panic!("{pre}{name}: {result:?}"));
    assert_eq!(items.len(), 1);
    items[0].clone()
}

#[doc = "Each edge of the item as the name of the other end, its owner and the sorted byte offsets of its call ranges in `text`."]
fn calls(
    c: &mut Client,
    item: &Json,
    incoming: bool,
    text: &str,
) -> Vec<(String, String, Vec<usize>)> {
    let (method, end) = if incoming {
        ("callHierarchy/incomingCalls", "from")
    } else {
        ("callHierarchy/outgoingCalls", "to")
    };
    let mut found: Vec<_> = c
        .result(method, object([("item", item.clone())]))
        .array()
        .unwrap()
        .iter()
        .map(|edge| {
            let other = field(edge, end);
            let mut ranges: Vec<usize> = field(edge, "fromRanges")
                .array()
                .unwrap()
                .iter()
                .map(|range| byte(text, field(range, "start")))
                .collect();
            ranges.sort_unstable();
            (
                field(other, "name").str().unwrap().to_owned(),
                field(other, "detail").str().unwrap().to_owned(),
                ranges,
            )
        })
        .collect();
    found.sort();
    found
}

fn edge(name: &str, owner: &str, ranges: &[usize]) -> (String, String, Vec<usize>) {
    let mut ranges = ranges.to_vec();
    ranges.sort_unstable();
    (name.into(), owner.into(), ranges)
}

#[doc = "The caller count each lens of the document shows, in document order."]
fn lenses(c: &mut Client, uri: &str) -> Vec<String> {
    c.result("textDocument/codeLens", doc(uri))
        .array()
        .unwrap()
        .iter()
        .map(|lens| {
            let title = field(field(lens, "command"), "title").str().unwrap();
            title.rsplit(" · ").next().unwrap().to_owned()
        })
        .collect()
}

#[test]
fn indexed_receivers_without_parentheses_reach_the_method() {
    let text = format!("{HEAD}fn main() {{\n  cant pts[i].bump\n  recant pts[i].bump\n}}\n");
    let mut c = opened(&text, 1);
    let sites = [
        locate(&text, "  cant pts[i].", "bump"),
        locate(&text, "  recant pts[i].", "bump"),
    ];
    let bump = prepare(&mut c, URI, &text, "fn ", "bump");
    assert_eq!(field(field(&bump, "data"), "owner").str(), Some("P"));
    for pre in ["  cant pts[i].", "  recant pts[i]."] {
        assert_eq!(prepare(&mut c, URI, &text, pre, "bump"), bump);
    }
    assert_eq!(
        calls(&mut c, &bump, true, &text),
        [edge("main", "", &sites)]
    );
    let main = prepare(&mut c, URI, &text, "fn ", "main");
    assert_eq!(
        calls(&mut c, &main, false, &text),
        [edge("bump", "P", &sites)]
    );
    assert_eq!(lenses(&mut c, URI), ["1 callers", "0 callers"]);
    c.close();
    let valid = text.replace(".bump\n", ".bump()\n");
    let mut c = opened(&valid, 0);
    let bump = prepare(&mut c, URI, &valid, "fn ", "bump");
    let incoming = calls(&mut c, &bump, true, &valid);
    assert_eq!(incoming.len(), 1);
    assert_eq!(incoming[0].2.len(), 2);
    assert_eq!(lenses(&mut c, URI), ["1 callers", "0 callers"]);
    c.close();
}

#[test]
fn mixed_forms_yield_one_range_per_call() {
    let text = format!("{HEAD}fn main() {{\n  cant pts[i].bump\n  cant pts[j].bump()\n}}\n");
    let mut c = opened(&text, 1);
    let sites = [
        locate(&text, "pts[i].", "bump"),
        locate(&text, "pts[j].", "bump"),
    ];
    let bump = prepare(&mut c, URI, &text, "fn ", "bump");
    assert_eq!(
        calls(&mut c, &bump, true, &text),
        [edge("main", "", &sites)]
    );
    let main = prepare(&mut c, URI, &text, "fn ", "main");
    assert_eq!(
        calls(&mut c, &main, false, &text),
        [edge("bump", "P", &sites)]
    );
    assert_eq!(lenses(&mut c, URI), ["1 callers", "0 callers"]);
    c.close();
}

#[test]
fn nested_field_arrays_reach_the_method_of_the_last_member() {
    let mut c = opened(NESTED, 1);
    let outer = locate(NESTED, "cant s.pts[i].", "bump");
    let inner = locate(NESTED, "cant s.pts[i].inner.", "bump");
    let of_q = prepare(&mut c, URI, NESTED, "impl Q { fn ", "bump");
    let of_p = prepare(&mut c, URI, NESTED, "impl P { fn ", "bump");
    assert_eq!(
        calls(&mut c, &of_p, true, NESTED),
        [edge("main", "", &[outer])]
    );
    assert_eq!(
        calls(&mut c, &of_q, true, NESTED),
        [edge("main", "", &[inner])]
    );
    let main = prepare(&mut c, URI, NESTED, "fn ", "main");
    assert_eq!(
        calls(&mut c, &main, false, NESTED),
        [edge("bump", "P", &[outer]), edge("bump", "Q", &[inner])]
    );
    assert_eq!(lenses(&mut c, URI), ["1 callers", "1 callers", "0 callers"]);
    c.close();
    let valid = NESTED.replace(".bump\n", ".bump()\n");
    let mut c = opened(&valid, 0);
    assert_eq!(lenses(&mut c, URI), ["1 callers", "1 callers", "0 callers"]);
    c.close();
}

struct TempDir(std::path::PathBuf);

impl TempDir {
    fn new(tag: &str) -> Self {
        let dir =
            std::env::temp_dir().join(format!("recant-lsp-1756-{tag}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        Self(dir)
    }
}

impl Drop for TempDir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

#[test]
fn bare_paths_and_turbofish_resolve_across_files() {
    let temp = TempDir::new("receivers");
    std::fs::write(temp.0.join("t.rc"), LIBRARY).unwrap();
    let uri = |name: &str| format!("file://{}", temp.0.join(name).display());
    let (main, lib) = (uri("main.rc"), uri("t.rc"));
    let mut c = Client::start();
    c.initialize();
    c.open(&main, IMPORTER_VALID);
    assert_eq!(diagnostics(&mut c, &main), 0);
    c.open(&main, IMPORTER);
    assert_eq!(diagnostics(&mut c, &main), 1);
    let root = prepare(&mut c, &main, IMPORTER, "fn ", "main");
    let near = locate(IMPORTER, "cant ", "near");
    let wide = locate(IMPORTER, "cant ", "wide");
    let plain = locate(IMPORTER, "cant t::", "plain");
    let helper = locate(IMPORTER, "cant t::", "helper");
    let bump = locate(IMPORTER, "cant pts[i].", "bump");
    assert_eq!(
        calls(&mut c, &root, false, IMPORTER),
        [
            edge("bump", "Point", &[bump]),
            edge("helper", "", &[helper]),
            edge("near", "", &[near]),
            edge("plain", "", &[plain]),
            edge("wide", "", &[wide]),
        ]
    );
    assert_eq!(
        lenses(&mut c, &main),
        ["1 callers", "1 callers", "0 callers"]
    );
    c.open(&lib, LIBRARY);
    for (pre, name, site) in [
        ("impl Point { fn ", "bump", bump),
        ("fn ", "helper", helper),
        ("fn ", "plain", plain),
    ] {
        let item = prepare(&mut c, &lib, LIBRARY, pre, name);
        assert_eq!(field(&item, "uri").str(), Some(lib.as_str()));
        assert_eq!(
            calls(&mut c, &item, true, IMPORTER),
            [edge("main", "", &[site])],
            "{name}"
        );
    }
    assert_eq!(
        lenses(&mut c, &lib),
        ["1 callers", "1 callers", "1 callers"]
    );
    c.close();
}

#[test]
fn a_procedure_named_like_the_array_keeps_only_its_own_callers() {
    let text =
        format!("{HEAD}fn pts() {{ t += 1 }}\nfn main() {{\n  cant pts[0].bump\n  cant pts\n}}\n");
    let mut c = opened(&text, 1);
    let method = locate(&text, "cant pts[0].", "bump");
    let bare = locate(&text, "  cant ", "pts\n");
    let bump = prepare(&mut c, URI, &text, "fn ", "bump");
    let procedure = prepare(&mut c, URI, &text, "fn ", "pts");
    assert_eq!(
        calls(&mut c, &bump, true, &text),
        [edge("main", "", &[method])]
    );
    assert_eq!(
        calls(&mut c, &procedure, true, &text),
        [edge("main", "", &[bare])]
    );
    let main = prepare(&mut c, URI, &text, "fn ", "main");
    assert_eq!(
        calls(&mut c, &main, false, &text),
        [edge("bump", "P", &[method]), edge("pts", "", &[bare])]
    );
    assert_eq!(lenses(&mut c, URI), ["1 callers", "1 callers", "0 callers"]);
    c.close();
    let valid = text
        .replace(".bump\n", ".bump()\n")
        .replace("cant pts\n", "cant pts()\n");
    let mut c = opened(&valid, 0);
    assert_eq!(lenses(&mut c, URI), ["1 callers", "1 callers", "0 callers"]);
    c.close();
}

#[test]
fn turbofish_owners_and_legacy_calls_resolve() {
    let mut c = opened(BOXED, 1);
    let sites = [
        locate(BOXED, "  cant Boxed::<4>::", "bump"),
        locate(BOXED, "  recant Boxed::<4>::", "bump"),
    ];
    let bump = prepare(&mut c, URI, BOXED, "fn ", "bump");
    assert_eq!(
        calls(&mut c, &bump, true, BOXED),
        [edge("main", "", &sites)]
    );
    assert_eq!(lenses(&mut c, URI), ["1 callers", "0 callers"]);
    c.close();
    let mut c = opened(&BOXED.replace("::bump\n", "::bump(&mut b)\n"), 0);
    assert_eq!(lenses(&mut c, URI), ["1 callers", "0 callers"]);
    c.close();
    let mut c = opened(LEGACY, 0);
    let sites = [
        locate(LEGACY, " call ", "step"),
        locate(LEGACY, " uncall ", "step"),
    ];
    let step = prepare(&mut c, URI, LEGACY, "procedure ", "step");
    assert_eq!(
        calls(&mut c, &step, true, LEGACY),
        [edge("main", "", &sites)]
    );
    let main = prepare(&mut c, URI, LEGACY, "procedure ", "main");
    assert_eq!(
        calls(&mut c, &main, false, LEGACY),
        [edge("step", "", &sites)]
    );
    assert_eq!(lenses(&mut c, URI), ["1 callers", "0 callers"]);
    c.close();
}

#[test]
fn rejected_multi_dimensional_receivers_still_reach_the_method() {
    let mut c = opened(GRID, 1);
    let sites = [
        locate(GRID, "  cant grid[i][j].", "bump"),
        locate(GRID, "  recant grid[i][j].", "bump"),
    ];
    let bump = prepare(&mut c, URI, GRID, "impl P { fn ", "bump");
    assert_eq!(calls(&mut c, &bump, true, GRID), [edge("main", "", &sites)]);
    let procedure = prepare(&mut c, URI, GRID, "fn ", "grid");
    assert_eq!(calls(&mut c, &procedure, true, GRID), []);
    let main = prepare(&mut c, URI, GRID, "fn ", "main");
    assert_eq!(
        calls(&mut c, &main, false, GRID),
        [edge("bump", "P", &sites)]
    );
    assert_eq!(lenses(&mut c, URI), ["1 callers", "0 callers", "0 callers"]);
    c.close();
}

#[test]
fn incomplete_targets_add_no_edges_and_exit_cleanly() {
    const TAILS: [&str; 10] = [
        "cant",
        "cant pts[",
        "cant pts[(i",
        "cant pts[i]",
        "cant pts[i].",
        "cant pts[i].\n  t += 1",
        "cant pts[i]::<",
        "cant pts[i].<",
        "recant Boxed::<4",
        "recant Boxed::<pts[0]>>.",
    ];
    for tail in TAILS {
        for close in ["\n}\n", ""] {
            let text = format!("{HEAD}fn pts() {{ t += 1 }}\nfn main() {{\n  {tail}{close}");
            let mut c = Client::start();
            c.initialize();
            c.open(URI, &text);
            assert!(diagnostics(&mut c, URI) > 0, "{text}");
            let procedure = prepare(&mut c, URI, &text, "fn ", "pts");
            assert_eq!(calls(&mut c, &procedure, true, &text), [], "{text}");
            let bump = prepare(&mut c, URI, &text, "fn ", "bump");
            assert_eq!(calls(&mut c, &bump, true, &text), [], "{text}");
            assert!(
                lenses(&mut c, URI).iter().all(|title| title == "0 callers"),
                "{text}"
            );
            c.close();
        }
    }
}
