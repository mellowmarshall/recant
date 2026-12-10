#![doc = "Join-flags and loop-flags quick fixes that wake or park at the end of an `if` arm or loop body, each verified to leave no diagnostics, through LSP stdio."]
#[path = "../src/json.rs"]
mod json;
#[allow(dead_code)]
#[path = "ide/support.rs"]
mod support;
use json::{Json, object, string};
use support::*;

const URI: &str = "file:///control-charge-quickfix/main.rc";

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

fn offered(c: &mut Client, text: &str) -> Vec<(String, String)> {
    let mut params = doc(URI);
    put(
        &mut params,
        "range",
        object([
            ("start", position(text, 0)),
            ("end", position(text, text.len())),
        ]),
    );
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

#[doc = "Check `text` reports `code`, offers exactly the expected control-flow fixes besides any end-of-`main` wake, and that each gives its text with no diagnostics."]
fn fixes(c: &mut Client, text: &str, code: &str, expect: &[(&str, &str)]) {
    let reported = codes(c, text);
    assert!(reported.iter().any(|r| r == code), "{reported:?}\n{text}");
    let found: Vec<(String, String)> = offered(c, text)
        .into_iter()
        .filter(|(t, _)| !t.ends_with("at end of `main`"))
        .collect();
    let titles: Vec<&str> = found.iter().map(|(t, _)| t.as_str()).collect();
    let wanted: Vec<&str> = expect.iter().map(|(t, _)| *t).collect();
    assert_eq!(titles, wanted, "{text}");
    for ((_, edited), (_, written)) in found.iter().zip(expect) {
        assert_eq!(edited, written, "{text}");
        assert_eq!(codes(c, edited), Vec::<String>::new(), "{edited}");
    }
}

fn fixed(c: &mut Client, text: &str, code: &str, title: &str, written: &str) {
    fixes(c, text, code, &[(title, written)]);
}

fn modern(decls: &str, body: &str) -> String {
    format!("edition \"2027\"\n{decls}fn main() {{\n{body}}}\n")
}

fn wake_if(s: &str) -> String {
    format!("Insert `{s}` at end of `if` branch")
}

fn park_else(s: &str) -> String {
    format!("Insert `{s}` at end of `else` branch")
}

const JOIN: &str = "R-CHG-005";
const LOOP: &str = "R-CHG-006";

#[test]
fn modern_then_arm_parks_wakes_at_end_of_then() {
    let mut c = Client::start();
    c.initialize();
    for (park, wake) in [("park", "wake"), ("parkz", "wakez")] {
        let text = modern(
            "x: u32\nc: u32\n",
            &format!(
                "    if c == 0 {{\n        {park} x\n    }} else {{\n        skip\n    }} fi c == 0\n"
            ),
        );
        let written = modern(
            "x: u32\nc: u32\n",
            &format!(
                "    if c == 0 {{\n        {park} x\n        {wake} x\n    }} else {{\n        skip\n    }} fi c == 0\n"
            ),
        );
        fixed(
            &mut c,
            &text,
            JOIN,
            &wake_if(&format!("{wake} x")),
            &written,
        );
    }
    let decls = "struct P { x: u32, y: u32 }\np: P\nw: u64\nx: u32\ny: u32\nc: u32\n";
    for (body, title, done) in [
        ("park p.x", "wake p.x", "park p.x; wake p.x"),
        ("park w", "wake w", "park w; wake w"),
        (
            "park x; parkz y",
            "wake x; wakez y",
            "park x; parkz y; wake x; wakez y",
        ),
        ("park x;", "wake x", "park x; wake x"),
    ] {
        let text = modern(
            decls,
            &format!("    if c == 0 {{ {body} }} else {{ skip }} fi c == 0\n"),
        );
        let written = modern(
            decls,
            &format!("    if c == 0 {{ {done} }} else {{ skip }} fi c == 0\n"),
        );
        fixed(&mut c, &text, JOIN, &wake_if(title), &written);
    }
    c.close();
}

#[test]
fn modern_then_arm_parks_before_a_wake_parks_at_end_of_else() {
    let mut c = Client::start();
    c.initialize();
    for (park, wake) in [("park", "wake"), ("parkz", "wakez")] {
        let text = modern(
            "x: u32\nc: u32\n",
            &format!("    if c == 0 {{ {park} x }} else {{ skip }} fi c == 0\n    {wake} x\n"),
        );
        let written = modern(
            "x: u32\nc: u32\n",
            &format!(
                "    if c == 0 {{ {park} x }} else {{ skip; {park} x }} fi c == 0\n    {wake} x\n"
            ),
        );
        fixed(
            &mut c,
            &text,
            JOIN,
            &park_else(&format!("{park} x")),
            &written,
        );
    }
    let text = modern(
        "x: u32\ny: u32\nc: u32\n",
        "    if c == 0 { park x } else { park y } fi c == 0\n    wake y\n",
    );
    let written = modern(
        "x: u32\ny: u32\nc: u32\n",
        "    if c == 0 { park x; wake x; park y } else { park y } fi c == 0\n    wake y\n",
    );
    fixed(&mut c, &text, JOIN, &wake_if("wake x; park y"), &written);
    c.close();
}

#[test]
fn modern_if_without_else_wakes_or_adds_else() {
    let mut c = Client::start();
    c.initialize();
    let d = "x: u32\nc: u32\n";
    fixed(
        &mut c,
        &modern(d, "    if c == 0 { park x } fi c == 0\n"),
        JOIN,
        &wake_if("wake x"),
        &modern(d, "    if c == 0 { park x; wake x } fi c == 0\n"),
    );
    fixed(
        &mut c,
        &modern(d, "    if c == 0 { park x }\n    wake x\n"),
        JOIN,
        "Add `else` branch with `park x`",
        &modern(d, "    if c == 0 { park x } else { park x }\n    wake x\n"),
    );
    fixed(
        &mut c,
        &modern(
            d,
            "    if c == 0 {\n        park x\n    } fi c == 0\n    wake x\n",
        ),
        JOIN,
        "Add `else` branch with `park x`",
        &modern(
            d,
            "    if c == 0 {\n        park x\n    } else {\n        park x\n    } fi c == 0\n    wake x\n",
        ),
    );
    c.close();
}

#[test]
fn helper_offers_both_waking_then_and_parking_else() {
    let mut c = Client::start();
    c.initialize();
    let text = "edition \"2027\"\nx: u32\nc: u32\nfn helper() {\n    if c == 0 { park x } else { skip } fi c == 0\n}\nfn main() {}\n";
    fixes(
        &mut c,
        text,
        JOIN,
        &[
            (
                &wake_if("wake x"),
                &text.replace("{ park x }", "{ park x; wake x }"),
            ),
            (
                &park_else("park x"),
                &text.replace("{ skip }", "{ skip; park x }"),
            ),
        ],
    );
    c.close();
}

#[test]
fn nested_if_edits_only_the_inner_if() {
    let mut c = Client::start();
    c.initialize();
    let d = "x: u32\nc: u32\nd: u32\n";
    let text = modern(
        d,
        "    if c == 0 {\n        if d == 0 { park x } else { skip } fi d == 0\n    } else {\n        skip\n    } fi c == 0\n",
    );
    fixed(
        &mut c,
        &text,
        JOIN,
        &wake_if("wake x"),
        &text.replace("{ park x }", "{ park x; wake x }"),
    );
    let chain = modern(
        d,
        "    if c == 0 { park x } else if d == 0 { skip } else { skip } fi c == 0\n",
    );
    fixed(
        &mut c,
        &chain,
        JOIN,
        &wake_if("wake x"),
        &chain.replace("{ park x }", "{ park x; wake x }"),
    );
    c.close();
}

#[test]
fn modern_loops_wake_at_end_of_body() {
    let mut c = Client::start();
    c.initialize();
    let d = "x: u32\ni: u32\n";
    let text = modern(
        d,
        "    from i == 0 {\n        i += 1\n    } loop {\n        park x\n    } until i == 4\n",
    );
    fixed(
        &mut c,
        &text,
        LOOP,
        "Insert `wake x` at end of `loop` block",
        &text.replace("park x\n", "park x\n        wake x\n"),
    );
    let reads = modern(
        d,
        "    from i == 0 {\n        i += 1\n        park x\n    } loop {\n        skip\n    } until i == 4 || x == 0\n",
    );
    fixed(
        &mut c,
        &reads,
        LOOP,
        "Insert `wake x` at end of `do` block",
        &reads.replace("park x\n", "park x\n        wake x\n"),
    );
    let body = modern(d, "    from i == 0 { i += 1; park x } until i == 4\n");
    fixed(
        &mut c,
        &body,
        LOOP,
        "Insert `wake x` at end of loop",
        &body.replace("park x }", "park x; wake x }"),
    );
    let each = modern("x: u32\n", "    for i in 0..4 { park x }\n");
    fixed(
        &mut c,
        &each,
        LOOP,
        "Insert `wake x` at end of loop",
        &each.replace("{ park x }", "{ park x; wake x }"),
    );
    c.close();
}

#[test]
fn legacy_ifs_and_loops_are_fixed() {
    let mut c = Client::start();
    c.initialize();
    let one = "x c\nprocedure main\n  if c == 0 then park x else skip fi c == 0\n";
    fixed(
        &mut c,
        one,
        JOIN,
        &wake_if("wake x"),
        &one.replace("park x", "park x; wake x"),
    );
    let lines = "x c\nprocedure main\n  if c == 0 then\n    park x\n  else\n    skip\n  fi c == 0;\n  wake x\n";
    fixed(
        &mut c,
        lines,
        JOIN,
        &park_else("park x"),
        &lines.replace("    skip\n", "    skip;\n    park x\n"),
    );
    let bare = "x c\nprocedure main\n  if c == 0 then\n    park x\n  fi c == 0\n";
    fixed(
        &mut c,
        bare,
        JOIN,
        &wake_if("wake x"),
        &bare.replace("    park x\n", "    park x;\n    wake x\n"),
    );
    let add = "x c\nprocedure main\n  if c == 0 then\n    park x\n  fi c == 0;\n  wake x\n";
    fixed(
        &mut c,
        add,
        JOIN,
        "Add `else` branch with `park x`",
        &add.replace("  fi", "  else\n    park x\n  fi"),
    );
    let inline = "x c\nprocedure main\n  if c == 0 then park x fi c == 0;\n  wake x\n";
    fixed(
        &mut c,
        inline,
        JOIN,
        "Add `else` branch with `park x`",
        &inline.replace("fi c", "else park x fi c"),
    );
    let from =
        "x i\nprocedure main\n  from i == 0 do\n    i += 1\n  loop\n    park x\n  until i == 4\n";
    fixed(
        &mut c,
        from,
        LOOP,
        "Insert `wake x` at end of `loop` block",
        &from.replace("    park x\n", "    park x;\n    wake x\n"),
    );
    let each = "x\nprocedure main\n  for i = 0 to 3 do\n    park x\n  rof\n";
    fixed(
        &mut c,
        each,
        LOOP,
        "Insert `wake x` at end of loop",
        &each.replace("    park x\n", "    park x;\n    wake x\n"),
    );
    c.close();
}

#[test]
fn mismatched_park_kinds_and_broken_syntax_offer_no_edit() {
    let mut c = Client::start();
    c.initialize();
    let kinds = modern(
        "x: u32\nc: u32\n",
        "    if c == 0 { park x } else { parkz x } fi c == 0\n    wake x\n",
    );
    assert!(codes(&mut c, &kinds).contains(&JOIN.to_owned()), "{kinds}");
    assert_eq!(offered(&mut c, &kinds), Vec::<(String, String)>::new());
    let broken = modern(
        "x: u32\nc: u32\n",
        "    if c == 0 { park x } else { skip } fi c == 0 @@@\n",
    );
    assert!(!codes(&mut c, &broken).is_empty(), "{broken}");
    assert_eq!(offered(&mut c, &broken), Vec::<(String, String)>::new());
    c.close();
}
