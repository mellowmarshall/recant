#![doc = "Array parameters in runtime call inlay hints and in the shared-borrow `Change parameter to &mut` quick fix, through LSP stdio."]
#[path = "../src/json.rs"]
mod json;
#[allow(dead_code)]
#[path = "ide/support.rs"]
mod support;
use json::{Json, object, string};
use support::*;

const URI: &str = "file:///array-params/main.rc";
const BORROW: &str = "R-CHG-009";
const PARAM: &str = "Change parameter to &mut";

fn whole(text: &str) -> Json {
    let mut params = doc(URI);
    put(
        &mut params,
        "range",
        object([
            ("start", position(text, 0)),
            ("end", position(text, text.len())),
        ]),
    );
    params
}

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

#[doc = "Every parameter-name hint of `text`, in source order."]
fn hints(c: &mut Client, text: &str) -> Vec<(usize, String)> {
    c.open(URI, text);
    let mut found: Vec<(usize, String)> = c
        .result("textDocument/inlayHint", whole(text))
        .array()
        .unwrap()
        .iter()
        .map(|hint| {
            (
                byte(text, field(hint, "position")),
                field(hint, "label").str().unwrap().to_owned(),
            )
        })
        .filter(|(_, label)| label.ends_with(':'))
        .collect();
    found.sort();
    found
}

#[doc = "Check clean `text` shows exactly `expect`: each a call, one of its arguments and the hint label there."]
fn shows(c: &mut Client, text: &str, expect: &[(&str, &str, &str)]) {
    assert_eq!(codes(c, text), Vec::<String>::new(), "{text}");
    let mut wanted: Vec<(usize, String)> = expect
        .iter()
        .map(|(call, arg, label)| {
            (
                text.find(call).unwrap() + call.find(arg).unwrap(),
                (*label).to_owned(),
            )
        })
        .collect();
    wanted.sort();
    assert_eq!(hints(c, text), wanted, "{text}");
}

fn offered(c: &mut Client, text: &str) -> Vec<(String, String)> {
    let mut params = whole(text);
    put(
        &mut params,
        "context",
        object([
            ("diagnostics", Json::Array(vec![])),
            ("only", Json::Array(vec![string("quickfix")])),
        ]),
    );
    let result = c.result("textDocument/codeAction", params);
    let mut found = Vec::new();
    for action in result.array().unwrap() {
        let Some(edit) = action.get("edit") else {
            continue;
        };
        let edited = apply(text, field(field(edit, "changes"), URI));
        found.push((field(action, "title").str().unwrap().to_owned(), edited));
    }
    found
}

#[doc = "Check `text` reports a shared-borrow write, offers one parameter fix giving `written`, and that `written` has no diagnostics."]
fn fixed(c: &mut Client, text: &str, written: &str) {
    let reported = codes(c, text);
    assert!(reported.iter().any(|r| r == BORROW), "{reported:?}\n{text}");
    let found: Vec<String> = offered(c, text)
        .into_iter()
        .filter(|(title, _)| title == PARAM)
        .map(|(_, edited)| edited)
        .collect();
    assert_eq!(found, [written], "{text}");
    assert_eq!(codes(c, written), Vec::<String>::new(), "{written}");
}

#[test]
fn modern_array_parameters_keep_every_argument_aligned() {
    let mut c = Client::start();
    c.initialize();
    let mix = "fn mix(arr: &mut [u32; 4], x: &mut u32, tail: &mut [u32; 2]) { arr[0] += 1; x += 1; tail[0] += 1 }\n";
    let globals = "edition \"2027\"\nbuf: [u32; 4]\nout: [u32; 2]\ntotal: u32\n";
    let call = "cant mix(&mut buf, &mut total, &mut out)";
    shows(
        &mut c,
        &format!("{globals}{mix}fn main() {{\n  {call}\n}}\n"),
        &[
            (call, "&mut buf", "arr:"),
            (call, "&mut total", "x:"),
            (call, "&mut out", "tail:"),
        ],
    );
    let outer = "cant outer(&mut buf, &mut total, &mut out)";
    for (last, hinted) in [("tail", None), ("rest", Some("tail:"))] {
        let inner = format!("cant mix(&mut arr, &mut x, &mut {last})");
        let text = format!(
            "{globals}{mix}fn outer(arr: &mut [u32; 4], x: &mut u32, {last}: &mut [u32; 2]) {{\n  {inner}\n}}\nfn main() {{\n  {outer}\n}}\n"
        );
        let own = format!("{last}:");
        let passed = format!("&mut {last}");
        let mut wanted = vec![
            (outer, "&mut buf", "arr:"),
            (outer, "&mut total", "x:"),
            (outer, "&mut out", own.as_str()),
        ];
        wanted.extend(hinted.map(|label| (inner.as_str(), passed.as_str(), label)));
        shows(&mut c, &text, &wanted);
    }
    c.close();
}

#[test]
fn legacy_array_parameters_keep_every_argument_aligned() {
    let mut c = Client::start();
    c.initialize();
    let mix = "procedure mix(array arr[4], x)\n  arr[0] += 1;\n  x += 1\n";
    let call = "call mix(buf, total)";
    shows(
        &mut c,
        &format!("array buf[4]\ntotal\n{mix}procedure main\n  {call}\n"),
        &[(call, "buf", "arr:"), (call, "total", "x:")],
    );
    let outer = "call outer(buf, total)";
    shows(
        &mut c,
        &format!(
            "array buf[4]\ntotal\n{mix}procedure outer(array arr[4], x)\n  call mix(arr, x)\nprocedure main\n  {outer}\n"
        ),
        &[(outer, "buf", "arr:"), (outer, "total", "x:")],
    );
    let tail = "procedure mix(x, array arr[4])\n  arr[0] += 1;\n  x += 1\n";
    let swapped = "call mix(total, buf)";
    shows(
        &mut c,
        &format!("array buf[4]\ntotal\n{tail}procedure main\n  {swapped}\n"),
        &[(swapped, "total", "x:"), (swapped, "buf", "arr:")],
    );
    c.close();
}

#[test]
fn methods_hint_array_parameters_with_and_without_a_receiver() {
    let mut c = Client::start();
    c.initialize();
    let dotted = "cant p.mix(&mut buf, &mut d)";
    let path = "cant Point::mix(&mut p, &mut buf, &mut d)";
    let text = format!(
        "edition \"2027\"\nstruct Point {{ x: u32 }}\np: Point\nbuf: [u32; 4]\nd: u32\nimpl Point {{\n  fn mix(&mut self, arr: &mut [u32; 4], delta: &mut u32) {{ arr[0] += 1; delta += 1; self.x += 1 }}\n}}\nfn main() {{\n  {dotted}\n  {path}\n}}\n"
    );
    shows(
        &mut c,
        &text,
        &[
            (dotted, "&mut buf", "arr:"),
            (dotted, "&mut d", "delta:"),
            (path, "&mut p", "self:"),
            (path, "&mut buf", "arr:"),
            (path, "&mut d", "delta:"),
        ],
    );
    c.close();
}

#[test]
fn const_generic_procedures_hint_the_array_and_skip_the_const() {
    let mut c = Client::start();
    c.initialize();
    let call = "cant mix::<4>(&mut buf, &mut total)";
    let text = format!(
        "edition \"2027\"\nbuf: [u32; 4]\ntotal: u32\nfn mix<const N: u32>(arr: &mut [u32; N], x: &mut u32) {{ arr[0] += 1; x += 1 }}\nfn main() {{\n  {call}\n}}\n"
    );
    shows(
        &mut c,
        &text,
        &[(call, "&mut buf", "arr:"), (call, "&mut total", "x:")],
    );
    c.close();
}

#[test]
fn wildcard_parameters_show_no_hint_and_keep_later_ones_aligned() {
    let mut c = Client::start();
    c.initialize();
    let globals = "edition \"2027\"\nbuf: [u32; 4]\na: u32\nb: u32\n";
    for (keep, call, expect) in [
        (
            "fn keep(_: &u32, x: &mut u32) { x += 1 }",
            "cant keep(&a, &mut b)",
            vec![("&mut b", "x:")],
        ),
        (
            "fn keep(_: &[u32; 4], x: &mut u32) { x += 1 }",
            "cant keep(&buf, &mut b)",
            vec![("&mut b", "x:")],
        ),
        (
            "fn keep(arr: &mut [u32; 4], _: &u32, x: &mut u32) { arr[0] += 1; x += 1 }",
            "cant keep(&mut buf, &a, &mut b)",
            vec![("&mut buf", "arr:"), ("&mut b)", "x:")],
        ),
    ] {
        let text = format!("{globals}{keep}\nfn main() {{\n  {call}\n}}\n");
        let wanted: Vec<_> = expect
            .iter()
            .map(|(arg, label)| (call, *arg, *label))
            .collect();
        shows(&mut c, &text, &wanted);
    }
    let call = "call keep(a, b)";
    shows(
        &mut c,
        &format!("a\nb\nprocedure keep(_, x)\n  x += 1\nprocedure main\n  {call}\n"),
        &[(call, "b", "x:")],
    );
    c.close();
}

#[test]
fn modern_shared_array_borrows_change_to_mut() {
    let mut c = Client::start();
    c.initialize();
    for (text, from, to) in [
        (
            "edition \"2027\"\nfn bump(arr: &[u32; 4]) { arr[0] += 1 }\nfn main() {}\n",
            "arr: &[u32; 4]",
            "arr: &mut [u32; 4]",
        ),
        (
            "edition \"2027\"\ndata: [u32; 4]\nfn bump(arr: &[u32; 4]) { arr[0] += 1 }\nfn main() {\n  cant bump(&mut data)\n}\n",
            "arr: &[u32; 4]",
            "arr: &mut [u32; 4]",
        ),
        (
            "edition \"2027\"\ndata: [u32; 4]\nfn bump<const N: u32>(arr: &[u32; N]) { arr[0] += 1 }\nfn main() {\n  cant bump::<4>(&mut data)\n}\n",
            "arr: &[u32; N]",
            "arr: &mut [u32; N]",
        ),
        (
            "edition \"2027\"\nfn bump(grid: &[[u32; 2]; 2]) { grid[0][0] += 1 }\nfn main() {}\n",
            "grid: &[[u32; 2]; 2]",
            "grid: &mut [[u32; 2]; 2]",
        ),
        (
            "edition \"2027\"\nfn bump(x: &u32, arr: &[u32; 4]) { arr[0] += x }\nfn main() {}\n",
            "arr: &[u32; 4]",
            "arr: &mut [u32; 4]",
        ),
    ] {
        let written = text.replacen(from, to, 1);
        assert_ne!(written, text);
        fixed(&mut c, text, &written);
    }
    c.close();
}

#[test]
fn legacy_shared_array_borrows_change_to_mut() {
    let mut c = Client::start();
    c.initialize();
    for text in [
        "procedure bump(&array arr[4])\n  arr[0] += 1\nprocedure main\n  skip\n",
        "array data[4]\nprocedure bump(&array arr[4])\n  arr[0] += 1\nprocedure main\n  call bump(data)\n",
    ] {
        let written = text.replacen("&array arr[4]", "&mut array arr[4]", 1);
        assert_ne!(written, text);
        fixed(&mut c, text, &written);
    }
    c.close();
}

#[test]
fn a_shared_argument_withholds_the_parameter_fix() {
    let mut c = Client::start();
    c.initialize();
    for text in [
        "edition \"2027\"\nbuf: [u32; 4]\nfn bump(arr: &[u32; 4]) { arr[0] += 1 }\nfn main() {\n  cant bump(&buf)\n}\n",
        "array buf[4]\nprocedure bump(&array arr[4])\n  arr[0] += 1\nprocedure main\n  call bump(&buf)\n",
    ] {
        assert_eq!(codes(&mut c, text), [BORROW], "{text}");
        assert_eq!(offered(&mut c, text), Vec::<(String, String)>::new());
    }
    c.close();
}
