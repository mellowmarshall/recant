#![doc = "Edition 2027 folding ranges and open-buffer document links through LSP stdio."]
#[path = "../src/json.rs"]
mod json;
#[allow(dead_code)]
#[path = "ide/support.rs"]
mod support;
use json::{Json, object};
use std::path::PathBuf;
use support::*;

const FOLDING: &str = "textDocument/foldingRange";
const LINKS: &str = "textDocument/documentLink";
const LIB: &str = "edition \"2027\"\nconst BASE = 1 + 2\n";
const HELPER: &str = "edition \"2027\"\nconst STEP = 4\n";

const SOURCE: &str = "edition \"2027\"
import \"a.rc\"
import \"b.rc\" as b
/// Doc line one.
/// Doc line two.
struct Grid<const N: u32>
{
  cells: [u32; N],
  total: u32,
}
enum Mode
{
  Idle,
  Add(u32),
}
enum Opt { None, Some(u32) }
const LIMIT =
  1 +
  2
const fn pick(o: Opt, n: u32) -> u32 {
  let base =
    n +
    1
  assert base
    > n
  let got = if let Opt::Some(v) = o {
    v + base
  } else {
    0
  }
  match got {
    0 => {
      let t = 1
      t
    },
    _ => got,
  }
}
const assert pick(Opt::Some(1), 1)
  == 3
mode: Mode
out: u32
acc: u32
#[budget(erased_bits <= 0)]
fn bump(
  a: &u32,
  b: &mut u32,
)
  requires a < 100
  ensures a == old(a)
{
  b += a
}
fn main() {
  match mode {
    Mode::Add(v) => {
      out += v
    },
    _ => {},
  }
  if let Mode::Add(w) = mode {
    acc += w
  } else {
    acc += 1
  }
  cant bump(&acc, &mut out)
}
";

struct TempDir(PathBuf);

impl TempDir {
    fn new(name: &str) -> Self {
        let dir = std::env::temp_dir().join(format!("recant-lsp-{name}-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        Self(dir)
    }

    fn uri(&self, name: &str) -> String {
        format!("file://{}", self.0.join(name).display())
    }
}

impl Drop for TempDir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn clean(client: &mut Client, uri: &str) {
    client.result("textDocument/documentSymbol", doc(uri));
    assert_eq!(
        client.diagnostics.get(uri),
        Some(&Json::Array(vec![])),
        "{uri}"
    );
}

fn line(text: &str, needle: &str) -> usize {
    let offset = text
        .find(needle)
        .unwrap_or_else(|| panic!("Missing {needle}"));
    text[..offset].bytes().filter(|b| *b == b'\n').count()
}

fn after(text: &str, from: &str, needle: &str) -> usize {
    let start = text.find(from).unwrap_or_else(|| panic!("Missing {from}"));
    let offset = start
        + text[start..]
            .find(needle)
            .unwrap_or_else(|| panic!("Missing {needle}"));
    text[..offset].bytes().filter(|b| *b == b'\n').count()
}

fn folds(value: &Json, text: &str) -> Vec<(usize, usize, Option<String>)> {
    let count = text.split('\n').count();
    let list: Vec<_> = value
        .array()
        .unwrap()
        .iter()
        .map(|fold| {
            (
                field(fold, "startLine").integer::<usize>().unwrap(),
                field(fold, "endLine").integer::<usize>().unwrap(),
                fold.get("kind").and_then(Json::str).map(str::to_owned),
            )
        })
        .collect();
    for (start, end, _) in &list {
        assert!(start < end && *end < count, "{start}..{end} of {count}");
    }
    assert!(list.windows(2).all(|pair| pair[0] < pair[1]), "{list:?}");
    list
}

fn link(text: &str, value: &Json) -> (String, String) {
    let range = field(value, "range");
    (
        text[byte(text, field(range, "start"))..byte(text, field(range, "end"))].to_owned(),
        field(value, "target").str().unwrap().to_owned(),
    )
}

fn links(client: &mut Client, uri: &str, text: &str) -> Vec<(String, String)> {
    client
        .result(LINKS, doc(uri))
        .array()
        .unwrap()
        .iter()
        .map(|value| link(text, value))
        .collect()
}

#[test]
fn modern_constructs_fold_from_header_line_to_final_line() {
    let uri = "file:///folding-v2/main.rc";
    let mut client = Client::start();
    client.initialize();
    client.open("file:///folding-v2/a.rc", LIB);
    client.open("file:///folding-v2/b.rc", HELPER);
    client.open(uri, SOURCE);
    clean(&mut client, uri);
    let result = client.result(FOLDING, doc(uri));
    let list = folds(&result, SOURCE);
    let whole = |start: &str, end: usize| (line(SOURCE, start), end, None);
    let main = line(SOURCE, "fn main()");
    let expected = [
        (
            line(SOURCE, "import \"a.rc\""),
            line(SOURCE, "import \"b.rc\" as b"),
            Some("imports".to_owned()),
        ),
        (
            line(SOURCE, "/// Doc line one."),
            line(SOURCE, "/// Doc line two."),
            Some("comment".to_owned()),
        ),
        whole("struct Grid", line(SOURCE, "  total: u32,") + 1),
        whole("enum Mode", line(SOURCE, "  Add(u32),") + 1),
        whole("const LIMIT =", line(SOURCE, "const LIMIT =") + 2),
        whole("const fn pick", line(SOURCE, "const assert") - 1),
        whole("  let base =", line(SOURCE, "  let base =") + 2),
        whole("  assert base", line(SOURCE, "    > n")),
        whole("  let got = if let", line(SOURCE, "  match got {") - 1),
        whole("  match got {", line(SOURCE, "    _ => got,") + 1),
        whole("    0 => {", line(SOURCE, "      t\n") + 1),
        whole("const assert pick", line(SOURCE, "  == 3")),
        whole("#[budget(", main - 1),
        whole("fn bump(", line(SOURCE, "  b: &mut u32,") + 1),
        whole("fn main()", SOURCE.split('\n').count() - 2),
        whole("  match mode {", line(SOURCE, "    _ => {},") + 1),
        whole("    Mode::Add(v) => {", line(SOURCE, "      out += v") + 1),
        whole(
            "  if let Mode::Add(w) = mode {",
            line(SOURCE, "    acc += 1") + 1,
        ),
        (
            after(SOURCE, "fn main()", "  } else {"),
            line(SOURCE, "    acc += 1") + 1,
            None,
        ),
    ];
    for fold in &expected {
        assert!(list.contains(fold), "{fold:?} in {list:?}");
    }
    assert_eq!(line(SOURCE, "#[budget(") + 1, line(SOURCE, "fn bump("));
    assert!(!list.iter().any(|fold| fold.0 == line(SOURCE, "enum Opt")));
    client.close();
}

#[test]
fn open_buffer_imports_link_to_their_buffer_uri() {
    let uri = "file:///virtual-links/main.rc";
    let text = "edition \"2027\"\nimport \"lib.rc\"\nimport \"sub/helper.rc\" as h\nimport \"std/bits.rc\"\nout: u32\nfn main() { out += BASE + h::STEP }\n";
    for main_first in [false, true] {
        let mut client = Client::start();
        client.initialize();
        if main_first {
            client.open(uri, text);
        }
        client.open("file:///virtual-links/lib.rc", LIB);
        client.open("file:///virtual-links/sub/helper.rc", HELPER);
        if !main_first {
            client.open(uri, text);
        }
        clean(&mut client, uri);
        let found = links(&mut client, uri, text);
        assert_eq!(found.len(), 3, "{found:?}");
        assert_eq!(
            found[0],
            (
                "\"lib.rc\"".to_owned(),
                "file:///virtual-links/lib.rc".to_owned()
            )
        );
        assert_eq!(
            found[1],
            (
                "\"sub/helper.rc\"".to_owned(),
                "file:///virtual-links/sub/helper.rc".to_owned()
            )
        );
        assert_eq!(found[2].0, "\"std/bits.rc\"");
        assert!(
            found[2].1.starts_with("file:///") && found[2].1.ends_with("/bits.rc"),
            "{found:?}"
        );
        assert!(!found[2].1.contains("virtual-links"), "{found:?}");
        let first = client.result(LINKS, doc(uri));
        assert_eq!(
            field(&first.array().unwrap()[0], "range"),
            &object([
                ("start", position(text, text.find("\"lib.rc\"").unwrap())),
                (
                    "end",
                    position(text, text.find("\"lib.rc\"").unwrap() + "\"lib.rc\"".len())
                ),
            ])
        );
        client.close();
    }
}

#[test]
fn disk_imports_canonicalize_beside_open_buffers_and_missing_imports_stay_unlinked() {
    let dir = TempDir::new("folding-links-v2-disk");
    std::fs::write(dir.0.join("lib.rc"), LIB).unwrap();
    let uri = dir.uri("main.rc");
    let memory = dir.uri("memory.rc");
    let text = "edition \"2027\"\nimport \"lib.rc\"\nimport \"memory.rc\" as h\nout: u32\nfn main() { out += BASE + h::STEP }\n";
    let mut client = Client::start();
    client.initialize();
    client.open(&memory, HELPER);
    client.open(&uri, text);
    clean(&mut client, &uri);
    let disk = format!(
        "file://{}",
        dir.0.join("lib.rc").canonicalize().unwrap().display()
    );
    assert_eq!(
        links(&mut client, &uri, text),
        [
            ("\"lib.rc\"".to_owned(), disk),
            ("\"memory.rc\"".to_owned(), memory.clone()),
        ]
    );
    assert!(!dir.0.join("memory.rc").exists());
    let missing = "edition \"2027\"\nimport \"missing.rc\"\nfn main() {}\n";
    client.open(&uri, missing);
    assert_eq!(client.result(LINKS, doc(&uri)), Json::Array(vec![]));
    let mixed =
        "edition \"2027\"\nimport \"missing.rc\"\nimport \"memory.rc\" as h\nfn main() {}\n";
    client.open(&uri, mixed);
    assert_eq!(
        links(&mut client, &uri, mixed),
        [("\"memory.rc\"".to_owned(), memory)]
    );
    client.close();
    let path = dir.0.clone();
    drop(dir);
    assert!(!path.exists());
}

#[test]
fn incomplete_modern_files_return_arrays_and_exit_cleanly() {
    let uri = "file:///broken-v2/main.rc";
    let mut client = Client::start();
    client.initialize();
    client.open("file:///broken-v2/lib.rc", LIB);
    for text in [
        "edition \"2027\"\nimport \"lib.rc\"\nimport \"nope.rc\nstruct S {\n  a: u32,\nfn f(\n  a: &u32,\n {\n  match a {\n    0 => {\n",
        "edition \"2027\"\nimport \"lib.rc\"\nconst fn pick(o: Opt) -> u32 {\n  let got = if let Opt::Some(v) = o {\n    v\n  } else\n  match got {\n    0 =>\n",
        "edition \"2027\"\nimport \"lib.rc\"\n#[budget(\nfn bump(\n  a: &u32,\n)\n  requires\n{\n  b +=\n}\nconst assert\n  ==\nenum Mode\n{\n  Idle,\n",
        "edition \"2027\"\nimport\nimport \"lib.rc\" as\n}\n)\n]\n",
    ] {
        client.open(uri, text);
        folds(&client.result(FOLDING, doc(uri)), text);
        for (literal, target) in links(&mut client, uri, text) {
            assert_eq!(
                (literal.as_str(), target.as_str()),
                ("\"lib.rc\"", "file:///broken-v2/lib.rc")
            );
        }
    }
    client.close();
}
