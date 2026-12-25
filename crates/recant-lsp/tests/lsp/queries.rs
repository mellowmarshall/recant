use crate::json::{Json, object, string};
use crate::protocol::{Client, apply, at, byte, doc, field, position, put};

pub(crate) fn started() -> Client {
    let mut client = Client::start();
    client.initialize();
    client
}

pub(crate) fn range_between(text: &str, start: usize, end: usize) -> Json {
    object([
        ("start", position(text, start)),
        ("end", position(text, end)),
    ])
}

pub(crate) fn whole_range(text: &str) -> Json {
    range_between(text, 0, text.len())
}

pub(crate) fn ranged_doc(uri: &str, text: &str, start: usize, end: usize) -> Json {
    let mut params = doc(uri);
    put(&mut params, "range", range_between(text, start, end));
    params
}

pub(crate) fn completion_items(
    client: &mut Client,
    uri: &str,
    text: &str,
    offset: usize,
) -> Vec<(String, String)> {
    client
        .result("textDocument/completion", at(uri, text, offset))
        .array()
        .unwrap()
        .iter()
        .map(|item| {
            (
                item.get("label")
                    .and_then(Json::str)
                    .unwrap_or("")
                    .to_owned(),
                item.get("detail")
                    .and_then(Json::str)
                    .unwrap_or("")
                    .to_owned(),
            )
        })
        .collect()
}

pub(crate) fn completion_labels(
    client: &mut Client,
    uri: &str,
    text: &str,
    offset: usize,
) -> Vec<String> {
    completion_items(client, uri, text, offset)
        .into_iter()
        .map(|(label, _)| label)
        .collect()
}

pub(crate) fn has_all(list: &[String], names: &[&str]) -> bool {
    names
        .iter()
        .all(|name| list.iter().any(|item| item == name))
}

pub(crate) fn lacks_all(list: &[String], names: &[&str]) -> bool {
    names.iter().all(|n| !list.iter().any(|l| l == n))
}

pub(crate) fn hover_markdown(
    client: &mut Client,
    uri: &str,
    text: &str,
    offset: usize,
) -> Option<String> {
    let result = client.result("textDocument/hover", at(uri, text, offset));
    (result != Json::Null).then(|| {
        field(field(&result, "contents"), "value")
            .str()
            .unwrap()
            .to_owned()
    })
}

pub(crate) fn signature_help(
    client: &mut Client,
    uri: &str,
    text: &str,
    offset: usize,
) -> Option<(String, usize)> {
    let result = client.result("textDocument/signatureHelp", at(uri, text, offset));
    (result != Json::Null).then(|| {
        let label = field(&field(&result, "signatures").array().unwrap()[0], "label");
        let active: usize = field(&result, "activeParameter").integer().unwrap();
        (label.str().unwrap().to_owned(), active)
    })
}

pub(crate) fn type_hints(client: &mut Client, uri: &str, text: &str) -> Vec<(usize, String)> {
    let params = ranged_doc(uri, text, 0, text.len());
    client
        .result("textDocument/inlayHint", params)
        .array()
        .unwrap()
        .iter()
        .map(|hint| {
            (
                byte(text, field(hint, "position")),
                field(hint, "label").str().unwrap().to_owned(),
            )
        })
        .filter(|(_, label)| label.starts_with(": "))
        .collect()
}

pub(crate) fn assert_hinted(
    client: &mut Client,
    uri: &str,
    source: &str,
    expected: &[(&str, &str)],
) {
    recant_syntax::parse_checked(source).unwrap_or_else(|e| panic!("{e:?}\n{source}"));
    client.open(uri, source);
    let got = type_hints(client, uri, source);
    assert_eq!(client.diagnostics[uri], Json::Array(vec![]), "{source}");
    let named: Vec<(&str, &str)> = got
        .iter()
        .map(|(at, label)| (source[..*at].rsplit(' ').next().unwrap(), label.as_str()))
        .collect();
    assert_eq!(named, expected, "{source}");
    let mut annotated = source.to_owned();
    for (at, label) in got.iter().rev() {
        annotated.insert_str(*at, label);
    }
    recant_syntax::parse_checked(&annotated).unwrap_or_else(|e| panic!("{e:?}\n{annotated}"));
}

pub(crate) fn published_codes(diags: &[Json]) -> Vec<String> {
    diags
        .iter()
        .filter_map(|d| d.get("code").and_then(Json::str).map(str::to_owned))
        .collect()
}

pub(crate) fn diag_codes(client: &mut Client, uri: &str, text: &str) -> Vec<String> {
    client.open(uri, text);
    client.result("textDocument/documentSymbol", doc(uri));
    client.diagnostics[uri]
        .array()
        .unwrap()
        .iter()
        .map(|d| field(d, "code").str().unwrap_or("").to_owned())
        .collect()
}

pub(crate) fn assert_clean(client: &mut Client, uri: &str, text: &str) {
    assert_eq!(
        diag_codes(client, uri, text),
        Vec::<String>::new(),
        "{text}"
    );
}

pub(crate) fn quickfix_edits(client: &mut Client, uri: &str, text: &str) -> Vec<(String, String)> {
    assert!(!diag_codes(client, uri, text).is_empty(), "{text}");
    let mut params = ranged_doc(uri, text, 0, text.len());
    put(
        &mut params,
        "context",
        object([
            ("diagnostics", Json::Array(vec![])),
            ("only", Json::Array(vec![string("quickfix")])),
        ]),
    );
    client
        .result("textDocument/codeAction", params)
        .array()
        .unwrap()
        .iter()
        .filter_map(|action| {
            let edit = action.get("edit")?;
            let edited = apply(text, field(field(edit, "changes"), uri));
            Some((field(action, "title").str().unwrap().to_owned(), edited))
        })
        .collect()
}

pub(crate) fn take_quickfix(client: &mut Client, uri: &str, text: &str, title: &str) -> String {
    let found = quickfix_edits(client, uri, text);
    let hit = found.iter().find(|(t, _)| t == title);
    hit.unwrap_or_else(|| panic!("{title}: {text}: {found:?}"))
        .1
        .clone()
}

pub(crate) fn assert_mends(
    client: &mut Client,
    uri: &str,
    shape: &str,
    code: &str,
    title: &str,
    before: &str,
    after: &str,
) {
    let text = shape.replace('@', before);
    let reported = diag_codes(client, uri, &text);
    assert!(
        !reported.is_empty() && reported.iter().all(|found| found == code),
        "{text}: {reported:?}"
    );
    let found = quickfix_edits(client, uri, &text);
    let titles: Vec<&str> = found.iter().map(|(t, _)| t.as_str()).collect();
    assert_eq!(titles, [title], "{text}");
    let fixed = take_quickfix(client, uri, &text, title);
    assert_eq!(fixed, shape.replace('@', after), "{text}");
    assert_clean(client, uri, &fixed);
}
