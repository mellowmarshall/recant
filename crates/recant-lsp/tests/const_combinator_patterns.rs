#![doc = "Const array combinator element types in destructuring patterns over LSP stdio."]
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
    "struct Holder { pts: [Point; 2] }\n",
    "const PTS: [Point; 2] = [Point { x: 1, y: 2 }, Point { x: 3, y: 4 }]\n",
    "const YS: [u8; 2] = [7, 9]\n",
    "const ROWS: [[u32; 2]; 2] = [[1, 2], [3, 4]]\n",
    "const XS: [u32; 4] = [5, 6, 7, 8]\n",
    "const fn make_pts() -> [Point; 2] { PTS }\n",
);

#[doc = "One expected hint: byte offset and label."]
type Hint = (usize, String);

#[doc = "Splits marked source into plain source and the hints written inline as `⟦label⟧`."]
fn unmark(marked: &str) -> (String, Vec<Hint>) {
    let mut source = String::new();
    let mut expected = Vec::new();
    let mut rest = marked;
    while let Some(open) = rest.find('⟦') {
        source.push_str(&rest[..open]);
        let close = rest.find('⟧').unwrap();
        expected.push((source.len(), rest[open + '⟦'.len_utf8()..close].to_owned()));
        rest = &rest[close + '⟧'.len_utf8()..];
    }
    source.push_str(rest);
    expected.sort();
    (source, expected)
}

#[doc = "Requests the type hints of the whole document in position order."]
fn hints(client: &mut Client, uri: &str, source: &str) -> Vec<Hint> {
    let mut params = doc(uri);
    put(
        &mut params,
        "range",
        object([
            ("start", position(source, 0)),
            ("end", position(source, source.len())),
        ]),
    );
    let found = client.result("textDocument/inlayHint", params);
    let mut found: Vec<Hint> = found
        .array()
        .unwrap()
        .iter()
        .filter(|hint| hint.get("kind").and_then(Json::integer::<usize>) == Some(1))
        .map(|hint| {
            (
                byte(source, field(hint, "position")),
                field(hint, "label").str().unwrap().to_owned(),
            )
        })
        .collect();
    found.sort();
    found
}

#[doc = "Opens a valid marked document and asserts clean diagnostics and the exact hint set."]
fn check(uri: &str, body: &str) {
    let (source, expected) = unmark(&format!("{HEADER}{body}"));
    recant_syntax::parse_checked(&source).unwrap_or_else(|e| panic!("{source}\n{e:?}"));
    let mut client = Client::start();
    client.initialize();
    client.open(uri, &source);
    let found = hints(&mut client, uri, &source);
    assert_eq!(client.diagnostics[uri], Json::Array(vec![]), "{source}");
    assert_eq!(found, expected, "{source}");
    client.close();
}

#[test]
fn scalar_array_combinators_hint_element_types() {
    check(
        "file:///const-combinator-patterns/scalars.rc",
        concat!(
            "const fn scalars() -> u32 {\n",
            "let mut acc: u32 = 0\n",
            "for (i⟦: u32⟧, v⟦: u32⟧) in XS.enumerate() {\nacc += i * v\n}\n",
            "for (a⟦: u32⟧, b⟦: u8⟧) in XS.take::<2>().zip(YS) {\nacc += a + b as u32\n}\n",
            "for [c⟦: u32⟧, d⟦: u32⟧] in XS.chunks::<2>() {\nacc += c + d\n}\n",
            "for [e⟦: u32⟧, f⟦: u32⟧] in XS.windows::<2>() {\nacc += e + f\n}\n",
            "for (g⟦: u32⟧, h⟦: u32⟧) in ROWS.flatten().enumerate() {\nacc += g + h\n}\n",
            "for (j⟦: u32⟧, [k⟦: u32⟧, l⟦: u32⟧]) in ROWS.transpose().enumerate() {\nacc += j + k + l\n}\n",
            "for (n⟦: u32⟧, o⟦: u32⟧) in XS.reverse().enumerate() {\nacc += n + o\n}\n",
            "for (p⟦: u32⟧, q⟦: u32⟧) in XS.rotate_left(1).enumerate() {\nacc += p + q\n}\n",
            "for (r⟦: u32⟧, s⟦: u32⟧) in XS.rotate_right(1).enumerate() {\nacc += r + s\n}\n",
            "for (t⟦: u32⟧, u⟦: u32⟧) in XS.take::<2>().enumerate() {\nacc += t + u\n}\n",
            "for (w⟦: u32⟧, x⟦: u32⟧) in XS.skip::<1>().enumerate() {\nacc += w + x\n}\n",
            "for (y⟦: u32⟧, z⟦: u32⟧) in XS.slice::<0, 2>().enumerate() {\nacc += y + z\n}\n",
            "for (aa⟦: u32⟧, ab⟦: u32⟧) in XS.repeat::<2>().enumerate() {\nacc += aa + ab\n}\n",
            "for (ac⟦: u32⟧, ad⟦: u32⟧) in XS.concat(XS).enumerate() {\nacc += ac + ad\n}\n",
            "acc\n}\n",
            "const RESULT = scalars()\n",
            "fn main() {}\n",
        ),
    );
}

#[test]
fn record_array_combinators_hint_record_types() {
    check(
        "file:///const-combinator-patterns/records.rc",
        concat!(
            "const fn records() -> u32 {\n",
            "let mut acc: u32 = 0\n",
            "for (i⟦: u32⟧, a⟦: Point⟧) in PTS.enumerate() {\nacc += i + a.x\n}\n",
            "for (b⟦: Point⟧, y⟦: u8⟧) in PTS.zip(YS) {\nacc += b.x + y as u32\n}\n",
            "for [c⟦: Point⟧, d⟦: Point⟧] in PTS.chunks::<2>() {\nacc += c.x + d.y\n}\n",
            "for [e⟦: Point⟧, f⟦: Point⟧] in PTS.windows::<2>() {\nacc += e.x + f.y\n}\n",
            "for (_, g⟦: Point⟧) in PTS.reverse().enumerate() {\nacc += g.x\n}\n",
            "for (_, h⟦: Point⟧) in PTS.rotate_left(1).enumerate() {\nacc += h.x\n}\n",
            "for (_, j⟦: Point⟧) in PTS.rotate_right(1).enumerate() {\nacc += j.x\n}\n",
            "for (_, k⟦: Point⟧) in PTS.take::<2>().enumerate() {\nacc += k.x\n}\n",
            "for (_, l⟦: Point⟧) in PTS.skip::<1>().enumerate() {\nacc += l.x\n}\n",
            "for (_, n⟦: Point⟧) in PTS.slice::<0, 2>().enumerate() {\nacc += n.x\n}\n",
            "for (_, o⟦: Point⟧) in PTS.repeat::<2>().enumerate() {\nacc += o.x\n}\n",
            "for (_, p⟦: Point⟧) in PTS.concat(PTS).enumerate() {\nacc += p.x\n}\n",
            "for (_, [q⟦: Point⟧, r⟦: Point⟧]) in PTS.chunks::<2>().enumerate() {\nacc += q.x + r.y\n}\n",
            "for (s⟦: Point⟧, t⟦: Point⟧) in PTS.zip(make_pts()) {\nacc += s.x + t.y\n}\n",
            "acc\n}\n",
            "const RESULT = records()\n",
            "fn main() {}\n",
        ),
    );
}

#[test]
fn chained_combinators_and_receiver_forms_hint_each_binding() {
    check(
        "file:///const-combinator-patterns/chains.rc",
        concat!(
            "const fn chains(holder: Holder) -> u32 {\n",
            "let mut acc: u32 = 0\n",
            "for (a⟦: u32⟧, [b⟦: u32⟧, c⟦: u32⟧]) in XS.chunks::<2>().enumerate() {\nacc += a + b + c\n}\n",
            "for (d⟦: u32⟧, e⟦: Point⟧) in PTS.reverse().enumerate() {\nacc += d + e.x\n}\n",
            "for (f⟦: u32⟧, g⟦: u32⟧) in ROWS.flatten().enumerate() {\nacc += f + g\n}\n",
            "for (h⟦: u32⟧, i⟦: Point⟧) in PTS.enumerate().rev() {\nacc += h + i.x\n}\n",
            "for (j⟦: Point⟧, k⟦: u8⟧) in PTS.take::<2>().zip(YS.take::<2>()) {\nacc += j.x + k as u32\n}\n",
            "for (l⟦: u32⟧, n⟦: u8⟧) in [1 as u8, 2 as u8].enumerate() {\nacc += l + n as u32\n}\n",
            "for (o⟦: u32⟧, p⟦: Point⟧) in (PTS).enumerate() {\nacc += o + p.x\n}\n",
            "for (q⟦: u32⟧, r⟦: Point⟧) in holder.pts.enumerate() {\nacc += q + r.x\n}\n",
            "for (s⟦: u32⟧, t⟦: u32⟧) in ROWS[0].enumerate() {\nacc += s + t\n}\n",
            "for (u⟦: u32⟧, v⟦: Point⟧) in make_pts().enumerate() {\nacc += u + v.x\n}\n",
            "acc\n}\n",
            "const RESULT = chains(Holder { pts: PTS })\n",
            "fn main() {}\n",
        ),
    );
}

#[test]
fn comprehension_patterns_over_combinators_hint_each_binding() {
    check(
        "file:///const-combinator-patterns/comprehensions.rc",
        concat!(
            "const SCALED: [u32; 4] = [i + v for (i⟦: u32⟧, v⟦: u32⟧) in XS.enumerate()]\n",
            "const MIXED: [u32; 2] = [p.x + y as u32 for (p⟦: Point⟧, y⟦: u8⟧) in PTS.zip(YS)]\n",
            "const SUMS: [u32; 2] = [a + b for [a⟦: u32⟧, b⟦: u32⟧] in XS.chunks::<2>()]\n",
            "fn main() {}\n",
        ),
    );
}

#[test]
fn record_bindings_from_combinators_hover_complete_and_reach_their_type() {
    let uri = "file:///const-combinator-patterns/records-ide.rc";
    let source = format!(
        "{HEADER}{}",
        concat!(
            "const fn ide() -> u32 {\n",
            "let mut acc: u32 = 0\n",
            "for (_, pe) in PTS.enumerate() {\nacc += pe.x\n}\n",
            "for (pz, _) in PTS.zip(YS) {\nacc += pz.x\n}\n",
            "for [pc, _] in PTS.chunks::<2>() {\nacc += pc.x\n}\n",
            "acc\n}\n",
            "const RESULT = ide()\n",
            "fn main() {}\n",
        )
    );
    recant_syntax::parse_checked(&source).unwrap_or_else(|e| panic!("{source}\n{e:?}"));
    let mut client = Client::start();
    client.initialize();
    client.open(uri, &source);
    assert_eq!(hints(&mut client, uri, &source).len(), 3);
    assert_eq!(client.diagnostics[uri], Json::Array(vec![]));
    let target = source.find("Point {").unwrap();
    for name in ["pe", "pz", "pc"] {
        let used = source.find(&format!("{name}.x")).unwrap();
        let hover = client.result("textDocument/hover", at(uri, &source, used));
        assert!(hover.encode().contains("Point"), "{name}: {hover:?}");
        let completion = client
            .result(
                "textDocument/completion",
                at(uri, &source, used + name.len() + 1),
            )
            .encode();
        for label in ["x", "y"] {
            assert!(
                completion.contains(&format!("\"label\":\"{label}\"")),
                "{name}: {completion}"
            );
        }
        let ty = client.result("textDocument/typeDefinition", at(uri, &source, used));
        let ty = ty.array().map_or(&ty, |all| &all[0]);
        assert_eq!(field(ty, "uri").str(), Some(uri), "{name}");
        assert_eq!(
            byte(&source, field(field(ty, "range"), "start")),
            target,
            "{name}"
        );
    }
    client.close();
}

#[test]
fn imported_record_arrays_spell_only_compilable_types() {
    let base = "file:///const-combinator-patterns-foreign";
    let leaf_uri = format!("{base}/leaf.rc");
    let mid_uri = format!("{base}/mid.rc");
    let lib_uri = format!("{base}/lib.rc");
    let main_uri = format!("{base}/main.rc");
    let leaf = "edition \"2027\"\nstruct Point { x: u32, y: u32 }\nconst PS: [Point; 2] = [Point { x: 1, y: 2 }, Point { x: 3, y: 4 }]\n";
    let mid =
        "edition \"2027\"\nimport \"leaf.rc\" as leaf\nconst PS: [leaf::Point; 2] = leaf::PS\n";
    let lib = "edition \"2027\"\nstruct Point { x: u32, y: u32 }\nconst ITEMS: [Point; 2] = [Point { x: 5, y: 6 }, Point { x: 7, y: 8 }]\n";
    let (source, expected) = unmark(concat!(
        "edition \"2027\"\n",
        "import \"lib.rc\" as lib\n",
        "import \"mid.rc\" as mid\n",
        "struct Point { x: u32, y: u32 }\n",
        "const PTS: [Point; 2] = [Point { x: 1, y: 2 }, Point { x: 3, y: 4 }]\n",
        "const fn f() -> u32 {\n",
        "  let mut s: u32 = 0\n",
        "  for (i⟦: u32⟧, q⟦: lib::Point⟧) in lib::ITEMS.enumerate() {\n",
        "    s += i + q.x\n",
        "  }\n",
        "  for (p⟦: Point⟧, r⟦: lib::Point⟧) in PTS.zip(lib::ITEMS) {\n",
        "    s += p.x + r.y\n",
        "  }\n",
        "  for (j⟦: u32⟧, t) in mid::PS.enumerate() {\n",
        "    s += j + t.x\n",
        "  }\n",
        "  s\n",
        "}\n",
        "const R = f()\n",
        "fn main() {}\n",
    ));
    let mut client = Client::start();
    client.initialize();
    client.open(&leaf_uri, leaf);
    client.open(&mid_uri, mid);
    client.open(&lib_uri, lib);
    client.open(&main_uri, &source);
    let found = hints(&mut client, &main_uri, &source);
    assert_eq!(client.diagnostics[&main_uri], Json::Array(vec![]));
    assert_eq!(found, expected);
    client.close();
}

#[test]
fn user_defined_method_wins_over_the_array_combinator() {
    check(
        "file:///const-combinator-patterns/precedence.rc",
        concat!(
            "struct Other { z: u32 }\n",
            "const fn precedence() -> u32 {\n",
            "let mut acc: u32 = 0\n",
            "for (i⟦: u32⟧, o⟦: Other⟧) in PTS[0].reverse().enumerate() {\nacc += i + o.z\n}\n",
            "for (j⟦: u32⟧, p⟦: Point⟧) in PTS.reverse().enumerate() {\nacc += j + p.x\n}\n",
            "acc\n}\n",
            "const RESULT = precedence()\n",
            "impl Point {\n",
            "const fn reverse(self) -> [Other; 2] { [Other { z: self.x }, Other { z: self.y }] }\n",
            "}\n",
            "fn main() {}\n",
        ),
    );
}

#[test]
fn non_arrays_byte_strings_and_wrong_arity_emit_no_hints() {
    let uri = "file:///const-combinator-patterns/guards.rc";
    let source = format!(
        "{HEADER}{}",
        concat!(
            "const N: u32 = 5\n",
            "const fn guards() -> u32 {\n",
            "let mut acc: u32 = 0\n",
            "for (a, b) in N.enumerate() {\nacc += a\n}\n",
            "for (c, d) in b\"ab\".enumerate() {\nacc += c\n}\n",
            "for (e, f) in XS.zip() {\nacc += e\n}\n",
            "for (g, h) in XS.zip(XS, XS) {\nacc += g\n}\n",
            "for (i, j) in XS.enumerate(1) {\nacc += i\n}\n",
            "for (k, l) in XS.zip(N) {\nacc += k\n}\n",
            "for (o, p) in XS.flatten().enumerate() {\nacc += o\n}\n",
            "for (q, r) in XS.concat(N).enumerate() {\nacc += q\n}\n",
            "acc\n}\n",
            "fn main() {}\n",
        )
    );
    let mut client = Client::start();
    client.initialize();
    client.open(uri, &source);
    assert_eq!(hints(&mut client, uri, &source), Vec::<Hint>::new());
    let used = source.find("acc += a").unwrap() + "acc += ".len();
    let hover = client.result("textDocument/hover", at(uri, &source, used));
    assert!(!hover.encode().contains("Point"), "{hover:?}");
    client.close();
}

#[test]
fn rectangular_transpose_and_resizing_combinators_omit_stale_lengths() {
    let uri = "file:///const-combinator-patterns/transpose-lengths.rc";
    let body = concat!(
        "const G: [[u32; 3]; 2] = [[1, 2, 3], [4, 5, 6]]\n",
        "const C: [[[u16; 2]; 3]; 4] = [\n",
        "  [[1, 2], [3, 4], [5, 6]],\n",
        "  [[7, 8], [9, 10], [11, 12]],\n",
        "  [[13, 14], [15, 16], [17, 18]],\n",
        "  [[19, 20], [21, 22], [23, 24]],\n",
        "]\n",
        "const fn shapes() -> u32 {\n",
        "let mut acc: u32 = 0\n",
        "for (i⟦: u32⟧, row) in G.transpose().enumerate() {\n",
        "  let ok_row: [u32; 2] = row\n",
        "  acc += i + ok_row[0] + ok_row[1]\n",
        "}\n",
        "for (j⟦: u32⟧, [a⟦: u32⟧, b⟦: u32⟧]) in G.transpose().enumerate() {\n",
        "  let ok_a: u32 = a\n",
        "  let ok_b: u32 = b\n",
        "  acc += j + ok_a + ok_b\n",
        "}\n",
        "for (k⟦: u32⟧, slab) in C.transpose().enumerate() {\n",
        "  let ok_slab: [[u16; 2]; 4] = slab\n",
        "  acc += k + ok_slab[0][0] as u32\n",
        "}\n",
        "for (n⟦: u32⟧, [p⟦: [u16;2]⟧, q⟦: [u16;2]⟧, r⟦: [u16;2]⟧, t⟦: [u16;2]⟧]) in C.transpose().enumerate() {\n",
        "  let ok_p: [u16; 2] = p\n",
        "  acc += n + ok_p[0] as u32 + q[0] as u32 + r[0] as u32 + t[0] as u32\n",
        "}\n",
        "for (u⟦: u32⟧, sub) in [XS.take::<2>()].enumerate() {\n",
        "  let ok_sub: [u32; 2] = sub\n",
        "  acc += u + ok_sub[0] + ok_sub[1]\n",
        "}\n",
        "acc\n}\n",
        "const RESULT = shapes()\n",
        "fn main() {}\n",
    );
    let (source, expected) = unmark(&format!("{HEADER}{body}"));
    recant_syntax::parse_checked(&source).unwrap();
    let mut client = Client::start();
    client.initialize();
    client.open(uri, &source);
    let found = hints(&mut client, uri, &source);
    assert_eq!(client.diagnostics[uri], Json::Array(vec![]));
    assert_eq!(found, expected);
    for (needle, forbidden) in [
        ("ok_row: [u32; 2] = row", "[u32; 3]"),
        ("ok_slab: [[u16; 2]; 4] = slab", "[[u16; 2]; 3]"),
        ("ok_sub: [u32; 2] = sub", "[u32; 4]"),
    ] {
        let offset = source.find(needle).unwrap() + needle.len() - 1;
        let hover = client.result("textDocument/hover", at(uri, &source, offset));
        let encoded = hover.encode();
        assert!(!encoded.contains(forbidden), "{needle}: {encoded}");
        assert!(
            !encoded.contains(&forbidden.replace("; ", ";")),
            "{needle}: {encoded}"
        );
    }
    client.close();
}
