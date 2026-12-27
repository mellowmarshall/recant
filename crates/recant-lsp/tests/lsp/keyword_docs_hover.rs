#![doc = "Keyword documentation in hover and completion for underscored, contextual and boolean keywords, over stdio."]

use crate::json::Json;
use crate::protocol::*;

const URI: &str = "file:///keyword-docs.rc";
const FALLBACK: &str = "Recant keyword.";
const IMPL_DOC: &str = "Defines inherent or trait methods on a type in edition 2027.";
const EXCHANGE: &str = "Exchanges a zeroed public word with the next input stream word.";
const END: &str = "XORs 1 into a word when no input stream word is left, else 0.";
const COMMIT: &str = "Commits a public word to the output stream.";
const STRIDE: &str = "Steps a range or const array loop by a positive constant stride.";
const TRUE_DOC: &str = "Boolean literal with value 1.";
const FALSE_DOC: &str = "Boolean literal with value 0.";

const MODERN: &str = "edition \"2027\"
impl: u32
struct Point { x: u32 }
struct Ring<const N: u32> { x: u32, buf: [u32; N] }
type Ring4 = Ring<4>
x: u32
impl Point { fn bump(&mut self) { self.x += 1 } }
impl<const N: u32> Ring<N> { fn poke(&mut self) { self.x += 1 } }
const fn count() -> u32 {
  let mut n: u32 = 0
  while n < 4 {
    n += 1
    if n == 2 { continue }
    if n == 3 { break }
  }
  return n
}
const YES: bool = true
const NO: bool = false
fn main() {
  for i in (0..4).rev().step_by(2) { x += i }
  in_exch x; in_end x; out_commit x
  impl += 1
}
";

const LEGACY: &str = "edition \"2026\"
true
false
mut
while
x
procedure main
  true += 1
  false += 1
  mut += 1
  while += 1
  in_exch x
  in_end x
  out_commit x
";

struct Session {
    client: Client,
}

impl Session {
    fn start() -> Self {
        let mut client = Client::start();
        client.initialize();
        Self { client }
    }

    fn hover_at(&mut self, text: &str, offset: usize) -> String {
        self.client.open(URI, text);
        let hover = self
            .client
            .result("textDocument/hover", at(URI, text, offset));
        hover
            .get("contents")
            .map(|contents| field(contents, "value").str().unwrap().to_owned())
            .unwrap_or_default()
    }

    fn hover(&mut self, text: &str, marker: &str, skip: usize) -> String {
        let offset = text
            .find(marker)
            .unwrap_or_else(|| panic!("{marker} missing"))
            + skip;
        self.hover_at(text, offset)
    }

    fn complete(&mut self, text: &str, from: &str, to: &str) -> Vec<Json> {
        assert!(text.contains(from), "{from}");
        let edited = text.replacen(from, to, 1);
        let offset = text.find(from).unwrap() + to.len();
        self.client.open(URI, &edited);
        let items = self
            .client
            .result("textDocument/completion", at(URI, &edited, offset));
        items.array().unwrap().to_vec()
    }
}

fn keyword_doc(word: &str, detail: &str) -> String {
    format!("**{word}**\n\n{detail}")
}

fn find<'a>(items: &'a [Json], label: &str) -> Option<&'a Json> {
    items
        .iter()
        .find(|item| field(item, "label").str() == Some(label))
}

fn detail(items: &[Json], label: &str) -> String {
    let item = find(items, label).unwrap_or_else(|| panic!("{label} missing: {items:?}"));
    field(item, "detail").str().unwrap().to_owned()
}

fn keyword_items(items: &[Json]) -> Vec<&Json> {
    items
        .iter()
        .filter(|item| matches!(field(item, "kind").integer::<u8>(), Some(14 | 25)))
        .collect()
}

fn documented(items: &[Json]) {
    let keywords = keyword_items(items);
    assert!(!keywords.is_empty(), "{items:?}");
    for item in keywords {
        assert_ne!(field(item, "detail").str(), Some(FALLBACK), "{item:?}");
        assert!(item.get("documentation").is_none(), "{item:?}");
    }
}

#[test]
fn underscored_keywords_have_hover_and_completion() {
    let mut s = Session::start();
    for (text, marker, word, doc) in [
        (MODERN, "in_exch x", "in_exch", EXCHANGE),
        (MODERN, "in_end x", "in_end", END),
        (MODERN, "out_commit x", "out_commit", COMMIT),
        (MODERN, "step_by(2)", "step_by", STRIDE),
        (LEGACY, "in_exch x", "in_exch", EXCHANGE),
        (LEGACY, "in_end x", "in_end", END),
        (LEGACY, "out_commit x", "out_commit", COMMIT),
    ] {
        let hover = s.hover(text, marker, 3);
        assert_eq!(hover, keyword_doc(word, doc), "{marker}");
    }
    let modern = s.complete(MODERN, "  impl += 1", "  impl += 1\n  ");
    assert_eq!(detail(&modern, "in_exch"), EXCHANGE);
    assert_eq!(detail(&modern, "in_end"), END);
    assert_eq!(detail(&modern, "out_commit"), COMMIT);
    assert_eq!(detail(&modern, "step_by"), STRIDE);
    let legacy = s.complete(LEGACY, "  out_commit x", "  out_commit x\n  ");
    assert_eq!(detail(&legacy, "in_exch"), EXCHANGE);
    assert_eq!(detail(&legacy, "in_end"), END);
    assert_eq!(detail(&legacy, "out_commit"), COMMIT);
    assert!(find(&legacy, "step_by").is_none(), "{legacy:?}");
    for (prefix, label) in [
        ("in_", "in_exch"),
        ("out_", "out_commit"),
        ("st", "step_by"),
    ] {
        let to = format!("  impl += 1\n  {prefix}");
        let items = s.complete(MODERN, "  impl += 1", &to);
        assert!(find(&items, label).is_some(), "{prefix}: {items:?}");
    }
    for (prefix, label) in [("in_", "in_exch"), ("out_", "out_commit")] {
        let to = format!("  out_commit x\n  {prefix}");
        let items = s.complete(LEGACY, "  out_commit x", &to);
        assert!(find(&items, label).is_some(), "{prefix}: {items:?}");
    }
    let items = s.complete(LEGACY, "  out_commit x", "  out_commit x\n  st");
    assert!(find(&items, "step_by").is_none(), "{items:?}");
    s.client.close();
}

#[test]
fn every_keyword_completion_item_has_a_dedicated_detail() {
    let mut s = Session::start();
    let modern = s.complete(MODERN, "  impl += 1", "  impl += 1\n  ");
    documented(&modern);
    assert_eq!(detail(&modern, "true"), TRUE_DOC);
    assert_eq!(detail(&modern, "false"), FALSE_DOC);
    for label in [
        "type", "mut", "rev", "step_by", "return", "while", "break", "continue",
    ] {
        assert!(find(&modern, label).is_some(), "{label}: {modern:?}");
    }
    for prefix in ["t", "f", "s", "r", "w", "b", "c", "m", "i", "o"] {
        let to = format!("  impl += 1\n  {prefix}");
        documented(&s.complete(MODERN, "  impl += 1", &to));
    }
    let legacy = s.complete(LEGACY, "  out_commit x", "  out_commit x\n  ");
    documented(&legacy);
    let spatial = s.complete(
        "edition \"2028\"\nfn main() {}",
        "fn main() {",
        "fn main() {\n  ",
    );
    documented(&spatial);
    for word in [
        "region", "at", "2lal", "channel", "Stream", "via", "send", "recv", "commit",
    ] {
        assert!(find(&modern, word).is_none(), "{word}");
        assert!(find(&legacy, word).is_none(), "{word}");
        assert!(find(&spatial, word).is_some(), "{word}");
    }
    for label in ["step_by", "type", "rev", "return", "break", "continue"] {
        assert!(find(&legacy, label).is_none(), "{label}: {legacy:?}");
    }
    for label in ["true", "false", "while"] {
        let keyword = keyword_items(&legacy)
            .into_iter()
            .any(|item| field(item, "label").str() == Some(label));
        assert!(!keyword, "{label}: {legacy:?}");
    }
    for prefix in ["t", "f", "s", "w", "p", "c", "m", "i", "o"] {
        let to = format!("  out_commit x\n  {prefix}");
        documented(&s.complete(LEGACY, "  out_commit x", &to));
    }
    s.client.close();
}

#[test]
fn impl_keyword_hover_covers_generic_and_qualified_headers() {
    let mut s = Session::start();
    let expected = keyword_doc("impl", IMPL_DOC);
    for marker in ["impl Point {", "impl<const N: u32> Ring<N> {"] {
        assert_eq!(s.hover(MODERN, marker, 1), expected, "{marker}");
    }
    for header in [
        "impl Ring<4> {",
        "impl geo::Point {",
        "impl geo::ring::Ring<4> {",
    ] {
        for global in ["", "impl: u32\n"] {
            let text = format!("edition \"2027\"\n{global}{header} fn bump(&mut self) {{ }} }}\n");
            assert_eq!(s.hover(&text, header, 1), expected, "{text}");
        }
    }
    let variable = s.hover(MODERN, "impl += 1", 1);
    assert!(variable.contains("impl"), "{variable}");
    assert!(variable.contains("u32"), "{variable}");
    assert!(!variable.contains(IMPL_DOC), "{variable}");
    let declared = s.hover(MODERN, "impl: u32", 1);
    assert!(declared.contains("u32"), "{declared}");
    assert!(!declared.contains(IMPL_DOC), "{declared}");
    for (text, marker) in [
        (
            "edition \"2027\"\nimpl: u32\nx: u32\nfn main() { impl <=> x }\n",
            "impl <=>",
        ),
        (
            "edition \"2027\"\nimpl: u32\nfn main() { if impl < 4 { impl += 1 } fi impl > 0 }\n",
            "impl < 4",
        ),
    ] {
        let hover = s.hover(text, marker, 1);
        assert!(hover.contains("u32"), "{text}: {hover}");
        assert!(!hover.contains(IMPL_DOC), "{text}: {hover}");
    }
    s.client.close();
}

#[test]
fn contextual_keywords_and_boolean_literals_have_hover() {
    let mut s = Session::start();
    for (marker, skip, word, doc) in [
        (
            "type Ring4",
            1,
            "type",
            "Defines a type alias in edition 2027.",
        ),
        (
            "&mut self) { self.x += 1 } }\nimpl<",
            2,
            "mut",
            "Marks a borrow (&mut) or compile-time binding (let mut) as mutable.",
        ),
        (
            "let mut n",
            5,
            "mut",
            "Marks a borrow (&mut) or compile-time binding (let mut) as mutable.",
        ),
        (
            "rev()",
            1,
            "rev",
            "Reverses the iteration order of a range or const array loop.",
        ),
        ("step_by(2)", 5, "step_by", STRIDE),
        (
            "return n",
            1,
            "return",
            "Returns a value from a compile-time const fn.",
        ),
        (
            "while n < 4",
            1,
            "while",
            "Repeats a compile-time const fn loop while a condition or pattern holds.",
        ),
        (
            "break }",
            1,
            "break",
            "Exits the enclosing compile-time const fn loop.",
        ),
        (
            "continue }",
            1,
            "continue",
            "Skips to the next iteration of the enclosing compile-time const fn loop.",
        ),
        ("true\n", 1, "true", TRUE_DOC),
        ("false\n", 1, "false", FALSE_DOC),
    ] {
        assert_eq!(
            s.hover(MODERN, marker, skip),
            keyword_doc(word, doc),
            "{marker}"
        );
    }
    s.client.close();
}

#[test]
fn member_names_and_legacy_variables_do_not_show_keyword_docs() {
    let mut s = Session::start();
    let members = "edition \"2027\"\nstruct S { x: u32 }\ns: S\nfn main() { s.true += 1; s.mut += 1; cant S::false(&mut s); cant S::while(&mut s) }\n";
    for marker in ["true +=", "mut +=", "false(", "while("] {
        let hover = s.hover(members, marker, 1);
        assert!(!hover.contains("**"), "{marker}: {hover}");
        assert!(!hover.contains("Boolean literal"), "{marker}: {hover}");
    }
    for word in ["true", "false", "mut", "while"] {
        for marker in [format!("{word}\n"), format!("{word} += 1")] {
            let hover = s.hover(LEGACY, &marker, 1);
            assert!(!hover.contains(&format!("**{word}**")), "{marker}: {hover}");
            assert!(!hover.contains("Boolean literal"), "{marker}: {hover}");
            assert!(!hover.contains("Marks a borrow"), "{marker}: {hover}");
            assert!(!hover.contains("Repeats a"), "{marker}: {hover}");
        }
    }
    s.client.close();
}

#[test]
fn impl_variable_compared_with_less_than_is_not_treated_as_impl_header() {
    let mut s = Session::start();
    let compared = "edition \"2027\"\nimpl: u32\na: u32\nb: u32\nc: u32\nfn main() {\n  if impl < a { c += 1 }\n  if a > b { c += 1 }\n}\n";
    let hover = s.hover(compared, "if impl < a", 4);
    assert!(
        hover.contains("variable") && hover.contains("u32"),
        "{hover}"
    );
    assert!(!hover.contains(IMPL_DOC), "{hover}");
    let use_offset = compared.find("if impl < a").unwrap() + 4;
    let def = s
        .client
        .result("textDocument/definition", at(URI, compared, use_offset));
    assert_ne!(def, Json::Null, "{def:?}");
    let decl_offset = compared.find("impl: u32").unwrap() + 1;
    let mut refs_params = at(URI, compared, decl_offset);
    put(
        &mut refs_params,
        "context",
        crate::json::object([("includeDeclaration", Json::Bool(true))]),
    );
    let refs = s.client.result("textDocument/references", refs_params);
    assert_eq!(refs.array().unwrap().len(), 2, "{refs:?}");
    for bad in [
        "edition \"2027\"\nimpl < 1 > y {}\n",
        "edition \"2027\"\nconst fn f() -> u32 { while impl < x > y { break }; 0 }\n",
    ] {
        let hover = s.hover(bad, "impl <", 1);
        assert!(!hover.contains(IMPL_DOC), "{bad}: {hover}");
    }
    s.client.close();
}
