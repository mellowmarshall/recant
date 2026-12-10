#![doc = "Inlay hints for const destructuring patterns and wildcard const fn parameters over LSP stdio."]
#[path = "../src/json.rs"]
mod json;
#[allow(dead_code)]
#[path = "ide/support.rs"]
mod support;
use json::{Json, object};
use support::*;

const HEADER: &str = concat!(
    "edition \"2027\"\n",
    "struct Point { x: u32, y: u32 }\n",
    "const PAIRS: [(u32, u64); 2] = [(1, 2), (3, 4)]\n",
    "const PTS: [Point; 2] = [Point { x: 1, y: 2 }, Point { x: 3, y: 4 }]\n",
    "const ITEMS: [(Point, u64); 2] = [(Point { x: 1, y: 2 }, 7), (Point { x: 3, y: 4 }, 9)]\n",
    "const ROWS: [[u32; 2]; 2] = [[1, 2], [3, 4]]\n",
    "const XS: [u32; 3] = [5, 6, 7]\n",
);

#[doc = "One expected hint: byte offset, label, and LSP inlay hint kind."]
type Hint = (usize, String, usize);

#[doc = "Splits a marked body into plain source and the hints written inline as `⟦label⟧`."]
fn unmark(body: &str) -> (String, Vec<Hint>) {
    let mut source = HEADER.to_owned();
    let mut expected = Vec::new();
    let mut rest = body;
    while let Some(open) = rest.find('⟦') {
        source.push_str(&rest[..open]);
        let close = rest.find('⟧').unwrap();
        let label = &rest[open + '⟦'.len_utf8()..close];
        let kind = if label.ends_with(':') { 2 } else { 1 };
        expected.push((source.len(), label.to_owned(), kind));
        rest = &rest[close + '⟧'.len_utf8()..];
    }
    source.push_str(rest);
    (source, expected)
}

#[doc = "Requests hints for a byte range and returns the typed and parameter hints in order."]
fn request(client: &mut Client, uri: &str, source: &str, start: usize, end: usize) -> Vec<Hint> {
    let mut params = doc(uri);
    put(
        &mut params,
        "range",
        object([
            ("start", position(source, start)),
            ("end", position(source, end)),
        ]),
    );
    let hints = client.result("textDocument/inlayHint", params);
    let mut found: Vec<Hint> = hints
        .array()
        .unwrap()
        .iter()
        .filter_map(|hint| {
            let kind = hint.get("kind").and_then(Json::integer::<usize>)?;
            assert_eq!(field(hint, "paddingRight"), &Json::Bool(kind == 2));
            assert_eq!(field(hint, "paddingLeft"), &Json::Bool(false));
            Some((
                byte(source, field(hint, "position")),
                field(hint, "label").str().unwrap().to_owned(),
                kind,
            ))
        })
        .collect();
    found.sort();
    found
}

#[doc = "Opens the marked document and asserts clean diagnostics and the exact hint set."]
fn check(uri: &str, body: &str) {
    let (source, mut expected) = unmark(body);
    expected.sort();
    recant_syntax::parse_checked(&source).unwrap_or_else(|e| panic!("{source}\n{e:?}"));
    let mut client = Client::start();
    client.initialize();
    client.open(uri, &source);
    let found = request(&mut client, uri, &source, 0, source.len());
    assert!(
        client.diagnostics[uri].array().unwrap().is_empty(),
        "{:?}",
        client.diagnostics
    );
    assert_eq!(found, expected, "{source}");
    client.close();
}

const TUPLES: &str = concat!(
    "const fn tuples() -> u64 {\n",
    "let mut acc: u64 = 0\n",
    "for (a⟦: u32⟧, b⟦: u64⟧) in PAIRS {\nacc += b\n}\n",
    "for (mut c⟦: u32⟧, d⟦: u64⟧) in PAIRS {\nc += 1\nacc += d\n}\n",
    "for (e⟦: u32⟧, _) in PAIRS {\nacc += 1\n}\n",
    "acc\n}\n",
    "const RESULT = tuples()\n",
    "fn main() {}\n",
);

#[test]
fn for_tuple_patterns_hint_each_binding_and_skip_wildcards() {
    check("file:///inlay-const-patterns/tuples.rc", TUPLES);
}

#[test]
fn for_struct_and_nested_patterns_hint_scalar_and_record_bindings() {
    check(
        "file:///inlay-const-patterns/structs.rc",
        concat!(
            "const fn structs() -> u32 {\n",
            "let mut acc: u32 = 0\n",
            "for Point { x⟦: u32⟧, y⟦: u32⟧ } in PTS {\nacc += x + y\n}\n",
            "for Point { x: px⟦: u32⟧, y: mut py⟦: u32⟧ } in PTS {\npy += 1\nacc += px + py\n}\n",
            "for (p⟦: Point⟧, tag⟦: u64⟧) in ITEMS {\nacc += p.x\n}\n",
            "acc\n}\n",
            "const RESULT = structs()\n",
            "fn main() {}\n",
        ),
    );
}

#[test]
fn for_array_patterns_and_combinators_hint_known_element_types() {
    check(
        "file:///inlay-const-patterns/arrays.rc",
        concat!(
            "const fn arrays() -> u32 {\n",
            "let mut acc: u32 = 0\n",
            "for [r⟦: u32⟧, s⟦: u32⟧] in ROWS {\nacc += r + s\n}\n",
            "for (f⟦: u32⟧, g⟦: u64⟧) in PAIRS.rev() {\nacc += f\n}\n",
            "for Point { x: hx⟦: u32⟧, y: hy⟦: u32⟧ } in PTS.rev() {\nacc += hx + hy\n}\n",
            "for (i⟦: u32⟧, v⟦: u32⟧) in XS.enumerate() {\nacc += i * v\n}\n",
            "for (lhs⟦: u32⟧, rhs⟦: u32⟧) in XS.zip(XS) {\nacc += lhs * rhs\n}\n",
            "acc\n}\n",
            "const RESULT = arrays()\n",
            "fn main() {}\n",
        ),
    );
}

#[test]
fn comprehension_patterns_hint_each_binding() {
    check(
        "file:///inlay-const-patterns/comprehensions.rc",
        concat!(
            "const DUO: [(u32, u32); 2] = [(1, 2), (3, 4)]\n",
            "const SUMS: [u32; 2] = [a + b for (a⟦: u32⟧, b⟦: u32⟧) in DUO]\n",
            "const MIXED: [u64; 2] = [t for (n⟦: u32⟧, t⟦: u64⟧) in PAIRS]\n",
            "const FIELDS: [u32; 2] = [px + py for Point { x: px⟦: u32⟧, y: py⟦: u32⟧ } in PTS]\n",
            "const DOUBLED: [u32; 3] = [v * 2 for v⟦: u32⟧ in XS]\n",
            "const FIRSTS: [u32; 2] = [p.x for (p⟦: Point⟧, _) in ITEMS]\n",
            "fn main() {}\n",
        ),
    );
}

#[test]
fn let_tuple_pattern_hints_record_and_scalar_elements() {
    check(
        "file:///inlay-const-patterns/lets.rc",
        concat!(
            "const fn make() -> (Point, u64) { (Point { x: 1, y: 2 }, 3) }\n",
            "const fn lets() -> u64 {\nlet (p⟦: Point⟧, n⟦: u64⟧) = make()\nn\n}\n",
            "const RESULT = lets()\n",
            "fn main() {}\n",
        ),
    );
}

#[test]
fn wildcard_const_fn_parameters_emit_no_parameter_hint() {
    check(
        "file:///inlay-const-patterns/wildcards.rc",
        concat!(
            "const fn keep(_: u32, kept: u32) -> u32 { kept }\n",
            "const fn run(p: Point) -> u32 { p.keep(1, ⟦chosen:⟧2) + keep(1, ⟦kept:⟧2) }\n",
            "const FREE = keep(1, ⟦kept:⟧2)\n",
            "const METHOD = PTS[0].keep(1, ⟦chosen:⟧2)\n",
            "impl Point {\nconst fn keep(self, _: u32, chosen: u32) -> u32 { self.x + chosen }\n}\n",
            "fn main() {}\n",
        ),
    );
}

#[test]
fn narrow_range_returns_only_hints_inside_it() {
    let uri = "file:///inlay-const-patterns/range.rc";
    let (source, expected) = unmark(TUPLES);
    let mut client = Client::start();
    client.initialize();
    client.open(uri, &source);
    let start = source.find("for (mut c").unwrap();
    let end = start + source[start..].find('\n').unwrap();
    let inside: Vec<Hint> = expected
        .iter()
        .filter(|hint| start <= hint.0 && hint.0 <= end)
        .cloned()
        .collect();
    assert_eq!(inside.len(), 2, "{inside:?}");
    assert_eq!(request(&mut client, uri, &source, start, end), inside);
    let edge = inside[0].0;
    assert_eq!(
        request(&mut client, uri, &source, edge, edge),
        vec![inside[0].clone()]
    );
    assert!(request(&mut client, uri, &source, start, start).is_empty());
    assert!(client.diagnostics[uri].array().unwrap().is_empty());
    client.close();
}

#[test]
fn imported_and_transitive_record_patterns_spell_only_compilable_types() {
    let base = "file:///inlay-const-patterns-foreign";
    let leaf_uri = format!("{base}/leaf.rc");
    let mid_uri = format!("{base}/mid.rc");
    let lib_uri = format!("{base}/lib.rc");
    let main_uri = format!("{base}/main.rc");
    let leaf = "edition \"2027\"\nstruct Point { x: u32, y: u32 }\nconst P: Point = Point { x: 1, y: 2 }\n";
    let mid = "edition \"2027\"\nimport \"leaf.rc\" as leaf\nconst P: leaf::Point = leaf::P\n";
    let lib = "edition \"2027\"\nstruct Point { x: u32, y: u32 }\nconst LP: (Point, u64) = (Point { x: 1, y: 2 }, 4)\nconst ITEMS: [(Point, u64); 1] = [(Point { x: 5, y: 6 }, 7)]\n";
    let marked = concat!(
        "edition \"2027\"\n",
        "import \"lib.rc\" as lib\n",
        "import \"mid.rc\" as mid\n",
        "struct Point { x: u32, y: u32 }\n",
        "const fn f() -> u64 {\n",
        "  let (p⟦: lib::Point⟧, n⟦: u64⟧) = lib::LP\n",
        "  let (t, v⟦: u64⟧) = (mid::P, 3 as u64)\n",
        "  let mut s = n + v + p.x as u64 + t.x as u64\n",
        "  for (q⟦: lib::Point⟧, k⟦: u64⟧) in lib::ITEMS {\n",
        "    s += k + q.y as u64\n",
        "  }\n",
        "  s\n",
        "}\n",
        "const XS: [u32; 1] = [r.x for (r⟦: lib::Point⟧, _) in lib::ITEMS]\n",
        "const R = f()\n",
        "fn main() {}\n",
    );
    let mut source = String::new();
    let mut expected = Vec::new();
    let mut rest = marked;
    while let Some(open) = rest.find('⟦') {
        source.push_str(&rest[..open]);
        let close = rest.find('⟧').unwrap();
        let label = &rest[open + '⟦'.len_utf8()..close];
        expected.push((source.len(), label.to_owned(), 1));
        rest = &rest[close + '⟧'.len_utf8()..];
    }
    source.push_str(rest);
    let mut client = Client::start();
    client.initialize();
    client.open(&leaf_uri, leaf);
    client.open(&mid_uri, mid);
    client.open(&lib_uri, lib);
    client.open(&main_uri, &source);
    let got = request(&mut client, &main_uri, &source, 0, source.len());
    assert_eq!(client.diagnostics[&main_uri], Json::Array(vec![]));
    assert_eq!(got, expected);
    client.close();
}
