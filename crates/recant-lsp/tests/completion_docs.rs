#![doc = "Markdown documentation on completion items for doc comments, const built-ins and scalar items, over stdio."]
#[path = "../src/json.rs"]
mod json;
#[allow(dead_code)]
#[path = "ide/support.rs"]
mod support;
use json::Json;
use support::*;

const LIB: &str = r#"edition "2027"
/// Advance the counter by `k`.
fn step(dst: &mut u32, k: u32) { dst += k }
fn hop(dst: &mut u32) { dst += 1 }
"#;

const SOURCE: &str = "edition \"2027\"
import \"lib.rc\" as lib
/// A point.   \t
///   Indented tail.
struct Point {
    /// Horizontal.
    x: u32,
    y: u32,
}
struct Bare { v: u32 }
/// A tagged choice.
enum Choice {
    /// Nothing held.
    Empty,
    Full,
}
enum Mode { A, B }
/// Largest step.
const LIMIT = 4
const PLAIN_LIMIT = 5
/// Running total.
total: u32
/// Lookup table.
table: [u32; 4]
grid: [u32; 4]
pt: Point
mv: Mode
bare_global: u32
/// Squares a value.
const fn square(a: u32) -> u32 {
  let arr: [u32; 4] = [3, 1, 2, a]
  arr[0] * a
}
const fn cube(a: u32) -> u32 { a * a * a }
/// Add twice.
#[budget(erased_bits <= 0)]
fn add(x: &mut u32) { x += 2 }
// Plain remark.
fn remark(x: &mut u32) { x += 1 }
/// Detached.

fn detached(x: &mut u32) { x += 1 }
//// Ruler.
fn ruled(x: &mut u32) { x += 1 }
impl Point {
    /// Number of axes.
    const DIMS = 2
    const RANK = 1
    /// Bump the horizontal.
    fn bump(&mut self, k: &u32) { self.x += k }
    fn plain(&mut self) { self.y += 1 }
}
impl Bare {
    fn touch(&mut self) { self.v += 1 }
}
fn keep() {
  /// Saved copy.
  local copy = bare_global { total += 1 } delocal copy = bare_global
  with { let p: Point = pt } do { total += p.y }
}
fn main() {
  cant add(&mut total)
}
";

struct Session {
    client: Client,
    uri: String,
    dir: std::path::PathBuf,
}

impl Drop for Session {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.dir);
    }
}

impl Session {
    fn start(name: &str) -> Self {
        let dir = std::env::temp_dir().join(format!("recant-1711-{name}-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join("lib.rc"), LIB).unwrap();
        let uri = format!("file://{}", dir.join("main.rc").display());
        let mut client = Client::start();
        client.initialize();
        Self { client, uri, dir }
    }

    fn complete(&mut self, from: &str, to: &str) -> Vec<Json> {
        assert!(SOURCE.contains(from), "{from}");
        let text = SOURCE.replacen(from, to, 1);
        let offset = SOURCE.find(from).unwrap() + to.len();
        self.client.open(&self.uri, &text);
        let items = self
            .client
            .result("textDocument/completion", at(&self.uri, &text, offset));
        items.array().unwrap().to_vec()
    }

    fn hover(&mut self, marker: &str, skip: usize) -> String {
        self.client.open(&self.uri, SOURCE);
        let offset = SOURCE.find(marker).unwrap() + skip;
        let hover = self
            .client
            .result("textDocument/hover", at(&self.uri, SOURCE, offset));
        field(field(&hover, "contents"), "value")
            .str()
            .unwrap()
            .to_owned()
    }
}

fn item<'a>(items: &'a [Json], label: &str) -> &'a Json {
    items
        .iter()
        .find(|item| field(item, "label").str() == Some(label))
        .unwrap_or_else(|| panic!("{label} missing: {items:?}"))
}

fn documentation(items: &[Json], label: &str) -> Option<String> {
    let documentation = item(items, label).get("documentation")?;
    assert_eq!(field(documentation, "kind").str(), Some("markdown"));
    Some(field(documentation, "value").str().unwrap().to_owned())
}

fn expect(items: &[Json], cases: &[(&str, Option<&str>)]) {
    for (label, doc) in cases {
        assert_eq!(
            documentation(items, label).as_deref(),
            *doc,
            "{label}: {:?}",
            item(items, label)
        );
    }
}

#[test]
fn local_symbols_carry_their_doc_comments() {
    let mut s = Session::start("local");
    let items = s.complete(
        "  cant add(&mut total)",
        "  cant add(&mut total)\n  total += ",
    );
    expect(
        &items,
        &[
            ("Point", Some("A point.\n  Indented tail.")),
            ("Bare", None),
            ("Choice", Some("A tagged choice.")),
            ("Mode", None),
            ("LIMIT", Some("Largest step.")),
            ("PLAIN_LIMIT", None),
            ("total", Some("Running total.")),
            ("table", Some("Lookup table.")),
            ("grid", None),
            ("bare_global", None),
            ("square", Some("Squares a value.")),
            ("cube", None),
            ("add", Some("Add twice.")),
            ("remark", None),
            ("detached", None),
            ("ruled", None),
        ],
    );
    let keyword = items
        .iter()
        .find(|item| field(item, "kind").integer::<u8>() == Some(14))
        .expect("keyword item");
    assert!(keyword.get("documentation").is_none(), "{keyword:?}");
    let items = s.complete("total += 1", "total += c");
    expect(&items, &[("copy", Some("Saved copy.")), ("cube", None)]);
    let items = s.complete("total += p.y", "total += p");
    expect(&items, &[("p", None), ("pt", None)]);
}

#[test]
fn doc_comment_trailing_whitespace_is_trimmed_in_hover() {
    let mut s = Session::start("hover");
    let text = s.hover("struct Point", 7);
    assert!(text.contains("```\n\nA point.\n  Indented tail."), "{text}");
    assert!(!text.contains("A point. "), "{text}");
    assert!(!text.contains("tail. "), "{text}");
}

#[test]
fn qualified_and_member_completions_carry_doc_comments() {
    let mut s = Session::start("members");
    let main = "  cant add(&mut total)";
    for (to, cases) in [
        (
            "  cant lib::",
            &[("step", Some("Advance the counter by `k`.")), ("hop", None)][..],
        ),
        (
            "  total += Choice::",
            &[("Empty", Some("Nothing held.")), ("Full", None)],
        ),
        (
            "  total += Point::",
            &[
                ("DIMS", Some("Number of axes.")),
                ("RANK", None),
                ("bump", Some("Bump the horizontal.")),
                ("plain", None),
            ],
        ),
        ("  total += pt.", &[("x", Some("Horizontal.")), ("y", None)]),
        (
            "  cant pt.",
            &[("bump", Some("Bump the horizontal.")), ("plain", None)],
        ),
        ("  total += mv.", &[("tag", None)]),
    ] {
        let items = s.complete(main, &format!("{main}\n{to}"));
        expect(&items, cases);
    }
}

#[test]
fn self_completion_carries_the_impl_target_doc() {
    let mut s = Session::start("self");
    let items = s.complete("self.y += 1", "self.y += Sel");
    assert_eq!(
        field(item(&items, "Self"), "detail").str(),
        Some("impl Point")
    );
    expect(&items, &[("Self", Some("A point.\n  Indented tail."))]);
    let items = s.complete("self.v += 1", "self.v += Sel");
    expect(&items, &[("Self", None)]);
}

#[test]
fn const_builtin_methods_carry_markdown_documentation() {
    let mut s = Session::start("builtins");
    for (to, label) in [("  arr.ch", "chunks"), ("  a.leading", "leading_zeros")] {
        let items = s.complete("  arr[0] * a", to);
        let doc = documentation(&items, label).unwrap_or_else(|| panic!("{label}: {items:?}"));
        assert!(!doc.is_empty(), "{label}");
        for item in &items {
            assert!(item.get("documentation").is_some(), "{item:?}");
        }
    }
}

#[test]
fn scalar_associated_items_carry_markdown_documentation() {
    let mut s = Session::start("scalar");
    let items = s.complete("  arr[0] * a", "  u32::");
    expect(
        &items,
        &[
            (
                "MIN",
                Some("Smallest value of the 32-bit unsigned integer type `u32`."),
            ),
            (
                "MAX",
                Some("Largest value of the 32-bit unsigned integer type `u32`."),
            ),
            ("BITS", Some("Bit width of the integer type `u32`.")),
            ("BYTES", Some("Byte width of the integer type `u32`.")),
            (
                "from_le_bytes",
                Some(
                    "The `u32` from its little-endian bytes: the first byte is the least significant. \
                     `bytes` is a `[u8; 4]` array or a byte string of 4 byte(s).",
                ),
            ),
            (
                "from_be_bytes",
                Some(
                    "The `u32` from its big-endian bytes: the first byte is the most significant. \
                     `bytes` is a `[u8; 4]` array or a byte string of 4 byte(s).",
                ),
            ),
        ],
    );
    let items = s.complete("  arr[0] * a", "  i8::");
    expect(
        &items,
        &[
            (
                "MIN",
                Some("Smallest value of the 8-bit signed integer type `i8`."),
            ),
            (
                "MAX",
                Some("Largest value of the 8-bit signed integer type `i8`."),
            ),
            ("BYTES", Some("Byte width of the integer type `i8`.")),
        ],
    );
}
