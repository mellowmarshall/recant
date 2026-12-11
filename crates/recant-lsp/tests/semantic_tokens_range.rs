#![doc = "`textDocument/semanticTokens/range` against the compiled server over stdio: capability, parity with the full request, half-open UTF-16 boundaries, multi-line spans, invalid params, and live edits."]
#[path = "../src/json.rs"]
mod json;
#[allow(dead_code)]
#[path = "ide/support.rs"]
mod support;
use json::{Json, number, object, string};
use support::*;

const URI: &str = "file:///semantic-tokens-range.rc";

const RICH: &str = r#"edition "2027"
// header comment
const LIMIT = 7
secret key: u32
struct P { x: u32, y: u32 }
enum State { Idle, Active }
p: P
s: State
delta: u32
const fn twice(a: u32) -> u32 { a + a }
const D: u32 = twice(3)
impl P { fn add(&mut self, dx: &u32) { self.x += dx } fn other(&mut self) {} }
impl State { fn step(&mut self) { retag self: Self::Idle -> Self::Active } }
/* block 😀
comment */
fn main() { cant p.add(&delta); retag s: State::Idle -> State::Active; key += LIMIT + D }
"#;

const LEGACY: &str = "secret u32 key\nu32 out\nconst LIMIT = 3\n// note 😀\nprocedure main\n key += LIMIT; out ^= declassify(key)\n";

const COLUMNS: &str = "edition \"2027\"\nalpha: u32\nbeta: u32\nfn main() { alpha += beta }\n";

const EMOJI: &str = "edition \"2027\"\nx: u32\nfn main() { x += 1 } /* 😀 */ // 😀\n";

const SPANS: &str = "edition \"2027\"\nx: u32\n/* first\n😀second */\nfn main() { x += 2 }\n\"multi\n😀line\"\n// last\n";

type Token = (usize, usize, usize, usize, usize);
type Point = (usize, usize);

fn point(at: Point) -> Json {
    object([("line", number(at.0)), ("character", number(at.1))])
}

fn ranged(start: Point, end: Point) -> Json {
    let mut params = doc(URI);
    put(
        &mut params,
        "range",
        object([("start", point(start)), ("end", point(end))]),
    );
    params
}

fn data(result: &Json) -> Vec<usize> {
    field(result, "data")
        .array()
        .unwrap()
        .iter()
        .map(|item| item.integer().unwrap())
        .collect()
}

fn decode(data: &[usize]) -> Vec<Token> {
    let (rows, remainder) = data.as_chunks::<5>();
    assert!(remainder.is_empty());
    let (mut line, mut character) = (0, 0);
    rows.iter()
        .map(|row| {
            character = if row[0] == 0 {
                character + row[1]
            } else {
                row[1]
            };
            line += row[0];
            assert!(row[2] > 0);
            (line, character, row[2], row[3], row[4])
        })
        .collect()
}

fn encode(tokens: &[Token]) -> Vec<usize> {
    let (mut line, mut character) = (0, 0);
    let mut data = Vec::new();
    for token in tokens {
        let delta = token.0 - line;
        let column = if delta == 0 {
            token.1 - character
        } else {
            token.1
        };
        data.extend([delta, column, token.2, token.3, token.4]);
        (line, character) = (token.0, token.1);
    }
    data
}

fn subset(full: &[Token], start: Point, end: Point) -> Vec<Token> {
    full.iter()
        .copied()
        .filter(|token| (token.0, token.1 + token.2) > start && (token.0, token.1) < end)
        .collect()
}

fn spelled(text: &str, tokens: &[Token]) -> Vec<(String, usize, usize)> {
    let lines: Vec<Vec<u16>> = text
        .split('\n')
        .map(|line| line.encode_utf16().collect())
        .collect();
    tokens
        .iter()
        .map(|token| {
            let units = &lines[token.0][token.1..token.1 + token.2];
            (String::from_utf16(units).unwrap(), token.3, token.4)
        })
        .collect()
}

fn words(text: &str, tokens: &[Token]) -> Vec<String> {
    spelled(text, tokens)
        .into_iter()
        .map(|item| item.0)
        .collect()
}

fn opened(text: &str) -> Client {
    let mut client = Client::start();
    client.initialize();
    client.open(URI, text);
    client
}

fn full(client: &mut Client) -> Vec<usize> {
    data(&client.result("textDocument/semanticTokens/full", doc(URI)))
}

fn range(client: &mut Client, start: Point, end: Point) -> Vec<usize> {
    data(&client.result("textDocument/semanticTokens/range", ranged(start, end)))
}

fn column(text: &str, line: usize, needle: &str) -> usize {
    let line = text.split('\n').nth(line).unwrap();
    line[..line.find(needle).unwrap()].encode_utf16().count()
}

#[test]
fn initialize_advertises_range_beside_full_with_the_same_legend() {
    let mut client = Client::start();
    let init = client.initialize();
    let semantic = field(field(&init, "capabilities"), "semanticTokensProvider");
    assert_eq!(field(semantic, "range"), &Json::Bool(true));
    assert_eq!(
        field(semantic, "full"),
        &object([("delta", Json::Bool(true))])
    );
    assert_eq!(
        field(semantic, "legend").encode(),
        r#"{"tokenModifiers":["declaration","readonly","secret"],"tokenTypes":["keyword","type","struct","enum","enumMember","function","method","variable","property","number","string","operator","comment"]}"#
    );
    client.close();
}

#[test]
fn whole_document_and_past_eof_ranges_equal_the_full_request() {
    for text in [RICH, LEGACY] {
        let mut client = opened(text);
        let whole = full(&mut client);
        assert!(!whole.is_empty());
        let last = text.matches('\n').count();
        for end in [(last, 0), (last + 1, 0), (10_000, 10_000), (last, 9_999)] {
            assert_eq!(range(&mut client, (0, 0), end), whole, "{end:?}");
        }
        client.close();
    }
    let mut client = opened(RICH);
    let items = spelled(RICH, &decode(&full(&mut client)));
    for (spelling, kind, modifiers) in [
        ("edition", 0, 0),
        ("\"2027\"", 10, 0),
        ("// header comment", 12, 0),
        ("LIMIT", 7, 3),
        ("7", 9, 0),
        ("key", 7, 5),
        ("P", 2, 1),
        ("State", 3, 1),
        ("Idle", 4, 1),
        ("twice", 5, 3),
        ("add", 6, 1),
        ("x", 8, 1),
        ("u32", 1, 0),
        ("main", 5, 1),
        ("/* block 😀", 12, 0),
        ("comment */", 12, 0),
        ("+=", 11, 0),
    ] {
        assert!(
            items.contains(&(spelling.to_owned(), kind, modifiers)),
            "Missing {spelling} {kind}/{modifiers}: {items:?}"
        );
    }
    client.close();
    let mut client = opened(LEGACY);
    let items = spelled(LEGACY, &decode(&full(&mut client)));
    for expected in [("key", 7, 5), ("// note 😀", 12, 0), ("3", 9, 0)] {
        assert!(items.contains(&(expected.0.to_owned(), expected.1, expected.2)));
    }
    client.close();
}

#[test]
fn multi_line_sub_ranges_return_the_exact_subset_with_deltas_from_the_origin() {
    let mut client = opened(RICH);
    let whole = decode(&full(&mut client));
    let secret = column(RICH, 3, "key");
    for (start, end) in [
        ((4, 0), (8, 0)),
        ((3, secret), (5, 1)),
        ((9, 0), (15, 0)),
        ((13, 3), (14, 2)),
        ((15, 0), (99, 0)),
    ] {
        let expected = subset(&whole, start, end);
        assert!(!expected.is_empty() && expected.len() < whole.len());
        let raw = range(&mut client, start, end);
        assert_eq!(raw, encode(&expected), "{start:?} {end:?}");
        assert_eq!(decode(&raw), expected);
        assert_eq!((raw[0], raw[1]), (expected[0].0, expected[0].1));
    }
    let raw = range(&mut client, (4, 0), (6, 0));
    assert_eq!(raw[..5], [4, 0, 6, 0, 0]);
    assert_eq!(
        words(RICH, &decode(&raw)),
        [
            "struct", "P", "x", ":", "u32", "y", ":", "u32", "enum", "State", "Idle", "Active"
        ]
    );
    let raw = range(&mut client, (3, secret), (5, 1));
    assert_eq!(raw[..5], [3, secret, 3, 7, 5]);
    assert_eq!(
        words(RICH, &decode(&raw)),
        [
            "key", ":", "u32", "struct", "P", "x", ":", "u32", "y", ":", "u32", "enum"
        ]
    );
    assert_eq!(
        words(RICH, &decode(&range(&mut client, (13, 3), (14, 2)))),
        ["/* block 😀", "comment */"]
    );
    client.close();
}

#[test]
fn single_line_column_ranges_are_half_open_and_never_clip_tokens() {
    let mut client = opened(COLUMNS);
    let whole = decode(&full(&mut client));
    let alpha = column(COLUMNS, 3, "alpha");
    let plus = column(COLUMNS, 3, "+=");
    let main = column(COLUMNS, 3, "main");
    for (start, end, expected) in [
        (alpha, alpha + 5, vec!["alpha"]),
        (main + 4, alpha, vec![]),
        (alpha + 5, plus, vec![]),
        (alpha + 2, plus, vec!["alpha"]),
        (main + 4, alpha + 1, vec!["alpha"]),
        (alpha + 4, plus + 1, vec!["alpha", "+="]),
        (alpha + 5, plus + 1, vec!["+="]),
        (main + 3, alpha, vec!["main"]),
        (plus + 2, 999, vec!["beta"]),
        (0, 1, vec!["fn"]),
    ] {
        let raw = range(&mut client, (3, start), (3, end));
        let tokens = decode(&raw);
        assert_eq!(words(COLUMNS, &tokens), expected, "{start}..{end}");
        assert_eq!(tokens, subset(&whole, (3, start), (3, end)));
        assert_eq!(raw, encode(&tokens));
    }
    let raw = range(&mut client, (3, alpha + 2), (3, alpha + 3));
    assert_eq!(raw, [3, alpha, 5, 7, 0]);
    client.close();
}

#[test]
fn surrogate_pair_boundaries_keep_whole_tokens() {
    let mut client = opened(EMOJI);
    let whole = decode(&full(&mut client));
    let block = column(EMOJI, 2, "/*");
    let line = column(EMOJI, 2, "//");
    assert_eq!((block, line), (21, 30));
    let (first, second) = (block + 3, line + 3);
    let both = vec!["/* 😀 */", "// 😀"];
    for (start, end, expected) in [
        (block, first, vec!["/* 😀 */"]),
        (first, first + 1, vec!["/* 😀 */"]),
        (first + 1, first + 2, vec!["/* 😀 */"]),
        (first + 1, second + 1, both.clone()),
        (first + 2, second, both.clone()),
        (block + 8, line, vec![]),
        (block + 7, line + 1, both),
        (second, second + 1, vec!["// 😀"]),
        (second + 1, second + 2, vec!["// 😀"]),
        (second + 1, 999, vec!["// 😀"]),
        (second + 2, 999, vec![]),
    ] {
        let raw = range(&mut client, (2, start), (2, end));
        let tokens = decode(&raw);
        assert_eq!(words(EMOJI, &tokens), expected, "{start}..{end}");
        assert_eq!(tokens, subset(&whole, (2, start), (2, end)));
        assert_eq!(raw, encode(&tokens));
    }
    assert_eq!(
        range(&mut client, (2, second + 1), (2, second + 2)),
        [2, line, 5, 12, 0]
    );
    client.close();
    let mut client = opened(SPANS);
    for end in [1, 2, 3] {
        assert_eq!(range(&mut client, (3, 0), (3, end)), [3, 0, 11, 12, 0]);
        assert_eq!(range(&mut client, (6, 0), (6, end)), [6, 0, 7, 10, 0]);
    }
    assert_eq!(range(&mut client, (3, 1), (3, 2)), [3, 0, 11, 12, 0]);
    assert_eq!(range(&mut client, (6, 1), (6, 2)), [6, 0, 7, 10, 0]);
    client.close();
}

#[test]
fn one_line_of_a_multi_line_comment_or_string_emits_only_that_segment() {
    let mut client = opened(SPANS);
    let whole = decode(&full(&mut client));
    for (start, end, expected) in [
        ((2, 0), (3, 0), vec![(2, 0, 8, 12, 0)]),
        ((3, 0), (4, 0), vec![(3, 0, 11, 12, 0)]),
        ((3, 4), (3, 5), vec![(3, 0, 11, 12, 0)]),
        ((5, 0), (6, 0), vec![(5, 0, 6, 10, 0)]),
        ((6, 0), (7, 0), vec![(6, 0, 7, 10, 0)]),
        ((6, 3), (6, 4), vec![(6, 0, 7, 10, 0)]),
        ((5, 6), (6, 0), vec![]),
        ((2, 3), (3, 1), vec![(2, 0, 8, 12, 0), (3, 0, 11, 12, 0)]),
        ((5, 5), (6, 1), vec![(5, 0, 6, 10, 0), (6, 0, 7, 10, 0)]),
    ] {
        let raw = range(&mut client, start, end);
        assert_eq!(decode(&raw), expected, "{start:?} {end:?}");
        assert_eq!(expected, subset(&whole, start, end));
        assert_eq!(raw, encode(&expected));
    }
    assert_eq!(
        words(SPANS, &decode(&range(&mut client, (2, 0), (4, 0)))),
        ["/* first", "😀second */"]
    );
    assert_eq!(
        words(SPANS, &decode(&range(&mut client, (5, 0), (7, 0)))),
        ["\"multi", "😀line\""]
    );
    client.close();
}

#[test]
fn empty_and_inverted_ranges_return_no_tokens() {
    let mut client = opened(RICH);
    for (start, end) in [
        ((0, 0), (0, 0)),
        ((4, 7), (4, 7)),
        ((4, 9), (4, 2)),
        ((6, 0), (4, 0)),
        ((9_999, 0), (9_999, 0)),
        ((9_999, 5), (0, 0)),
    ] {
        assert_eq!(
            client.result("textDocument/semanticTokens/range", ranged(start, end)),
            object([("data", Json::Array(vec![]))]),
            "{start:?} {end:?}"
        );
    }
    assert!(!range(&mut client, (4, 0), (4, 7)).is_empty());
    client.close();
}

#[test]
fn unopened_documents_are_empty_and_malformed_params_are_invalid() {
    let mut client = Client::start();
    client.initialize();
    let good = ranged((0, 0), (1, 0));
    assert_eq!(
        client.result("textDocument/semanticTokens/range", good.clone()),
        object([("data", Json::Array(vec![]))])
    );
    client.open(URI, RICH);
    let whole = object([("start", point((0, 0))), ("end", point((1, 0)))]);
    let half = |name: &str| object([(name, point((0, 0)))]);
    let bent = |name: &str, value: Json| {
        let mut range = whole.clone();
        put(&mut range, name, value);
        range
    };
    let mut cases = vec![doc(URI), Json::Null, Json::Array(vec![])];
    for range in [
        Json::Null,
        number(3),
        string("0:0-1:0"),
        Json::Array(vec![point((0, 0)), point((1, 0))]),
        object([]),
        half("start"),
        half("end"),
        bent("start", Json::Null),
        bent("end", number(1)),
        bent("start", object([("line", number(0))])),
        bent("end", object([("character", number(0))])),
        bent(
            "start",
            object([("line", string("0")), ("character", number(0))]),
        ),
        bent(
            "end",
            object([("line", number(1)), ("character", number(-1))]),
        ),
    ] {
        let mut params = doc(URI);
        put(&mut params, "range", range);
        cases.push(params);
    }
    for document in [None, Some(Json::Null), Some(object([])), Some(string(URI))] {
        let mut params = object([("range", whole.clone())]);
        if let Some(document) = document {
            put(&mut params, "textDocument", document);
        }
        cases.push(params);
    }
    cases.push(object([("textDocument", object([("uri", number(1))]))]));
    for params in cases {
        let shown = params.encode();
        let response = client.request("textDocument/semanticTokens/range", params);
        assert!(response.get("result").is_none(), "{shown}");
        invalid(&response);
    }
    assert!(!data(&client.result("textDocument/semanticTokens/range", good)).is_empty());
    client.close();
}

#[test]
fn did_change_updates_range_tokens_immediately() {
    let before = "edition \"2027\"\nalpha: u32\nfn main() { alpha += 1 }\n";
    let after = "edition \"2027\"\n// moved\nalpha: u32\nbeta: u32\nfn main() { beta += alpha }\n";
    let mut client = opened(before);
    assert_eq!(
        words(before, &decode(&range(&mut client, (1, 0), (2, 0)))),
        ["alpha", ":", "u32"]
    );
    client.send(object([
        ("jsonrpc", string("2.0")),
        ("method", string("textDocument/didChange")),
        (
            "params",
            object([
                (
                    "textDocument",
                    object([("uri", string(URI)), ("version", number(2))]),
                ),
                (
                    "contentChanges",
                    Json::Array(vec![object([("text", string(after))])]),
                ),
            ]),
        ),
    ]));
    let raw = range(&mut client, (1, 0), (2, 0));
    assert_eq!(raw, [1, 0, 8, 12, 0]);
    let tokens = decode(&range(&mut client, (4, 12), (4, 99)));
    assert_eq!(
        spelled(after, &tokens),
        [
            ("beta".to_owned(), 7, 0),
            ("+=".to_owned(), 11, 0),
            ("alpha".to_owned(), 7, 0)
        ]
    );
    assert_eq!(
        tokens,
        subset(&decode(&full(&mut client)), (4, 12), (4, 99))
    );
    client.close();
}
