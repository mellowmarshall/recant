#![doc = "Call-flags quick fixes that wake or park just before a call so its variables have the flags the callee needs, each verified to leave no diagnostics, through LSP stdio."]
#[path = "../src/json.rs"]
mod json;
#[allow(dead_code)]
#[path = "ide/support.rs"]
mod support;
use json::{Json, object, string};
use support::*;

const URI: &str = "file:///call-flags-quickfix/main.rc";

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

const CALL: &str = "R-CHG-007";

#[doc = "The offered edits that insert statements before a call."]
fn before(c: &mut Client, text: &str) -> Vec<(String, String)> {
    let reported = codes(c, text);
    assert!(reported.iter().any(|r| r == CALL), "{reported:?}\n{text}");
    offered(c, text)
        .into_iter()
        .filter(|(title, _)| title.contains("` before `"))
        .collect()
}

#[doc = "Check `text` reports call-flags, offers exactly one insertion titled for `statements` and `how`, and that it gives `written` with no diagnostics."]
fn fixed(c: &mut Client, text: &str, statements: &str, how: &str, written: &str) {
    let found = before(c, text);
    let title = format!("Insert `{statements}` before `{how}`");
    assert_eq!(found, vec![(title, written.to_owned())], "{text}");
    assert_eq!(codes(c, written), Vec::<String>::new(), "{written}");
}

fn withheld(c: &mut Client, text: &str) {
    assert_eq!(before(c, text), Vec::<(String, String)>::new(), "{text}");
}

fn modern(decls: &str, body: &str) -> String {
    format!("edition \"2027\"\n{decls}fn main() {{\n{body}}}\n")
}

fn legacy(decls: &str, body: &str) -> String {
    format!("{decls}procedure main\n{body}")
}

const BUMP: &str = "x: u32\nfn bump() { x += 1 }\n";
const OLD_BUMP: &str = "x\nprocedure bump\n  x += 1\n";

#[test]
fn parked_variable_is_woken_before_the_call() {
    let mut c = Client::start();
    c.initialize();
    for (park, wake) in [("park", "wake"), ("parkz", "wakez")] {
        for how in ["cant", "recant"] {
            fixed(
                &mut c,
                &modern(BUMP, &format!("    {park} x\n    {how} bump()\n")),
                &format!("{wake} x"),
                how,
                &modern(
                    BUMP,
                    &format!("    {park} x\n    {wake} x\n    {how} bump()\n"),
                ),
            );
        }
        for how in ["call", "uncall"] {
            fixed(
                &mut c,
                &legacy(OLD_BUMP, &format!("  {park} x;\n  {how} bump\n")),
                &format!("{wake} x"),
                how,
                &legacy(
                    OLD_BUMP,
                    &format!("  {park} x;\n  {wake} x;\n  {how} bump\n"),
                ),
            );
        }
    }
    let arg = "x: u32\nfn add(a: &mut u32) { a += 1 }\n";
    fixed(
        &mut c,
        &modern(arg, "    park x\n    cant add(&mut x)\n"),
        "wake x",
        "cant",
        &modern(arg, "    park x\n    wake x\n    cant add(&mut x)\n"),
    );
    c.close();
}

#[test]
fn live_variable_is_parked_before_the_call() {
    let mut c = Client::start();
    c.initialize();
    for (park, wake) in [("park", "wake"), ("parkz", "wakez")] {
        let decls = format!("x: u32\nfn use_parked() {{ {wake} x; x += 1 }}\n");
        fixed(
            &mut c,
            &modern(&decls, "    cant use_parked()\n"),
            &format!("{park} x"),
            "cant",
            &modern(&decls, &format!("    {park} x\n    cant use_parked()\n")),
        );
        let old = format!("x\nprocedure use_parked\n  {wake} x;\n  x += 1\n");
        fixed(
            &mut c,
            &legacy(&old, "  call use_parked\n"),
            &format!("{park} x"),
            "call",
            &legacy(&old, &format!("  {park} x;\n  call use_parked\n")),
        );
    }
    c.close();
}

#[test]
fn parked_variable_changes_park_kind_before_the_call() {
    let mut c = Client::start();
    c.initialize();
    for (have, undo, park, wake) in [
        ("park", "wake", "parkz", "wakez"),
        ("parkz", "wakez", "park", "wake"),
    ] {
        let decls = format!("x: u32\nfn use_parked() {{ {wake} x; x += 1 }}\n");
        fixed(
            &mut c,
            &modern(&decls, &format!("    {have} x\n    cant use_parked()\n")),
            &format!("{undo} x; {park} x"),
            "cant",
            &modern(
                &decls,
                &format!("    {have} x\n    {undo} x\n    {park} x\n    cant use_parked()\n"),
            ),
        );
        let old = format!("x\nprocedure use_parked\n  {wake} x;\n  x += 1\n");
        fixed(
            &mut c,
            &legacy(&old, &format!("  {have} x;\n  call use_parked\n")),
            &format!("{undo} x; {park} x"),
            "call",
            &legacy(
                &old,
                &format!("  {have} x;\n  {undo} x;\n  {park} x;\n  call use_parked\n"),
            ),
        );
        fixed(
            &mut c,
            &legacy(&old, &format!("  {have} x; call use_parked\n")),
            &format!("{undo} x; {park} x"),
            "call",
            &legacy(
                &old,
                &format!("  {have} x; {undo} x; {park} x; call use_parked\n"),
            ),
        );
    }
    c.close();
}

#[test]
fn several_variables_fields_and_wide_words_are_fixed_in_one_edit() {
    let mut c = Client::start();
    c.initialize();
    let both = "x: u32\ny: u32\nfn both() { x += 1; wake y }\n";
    fixed(
        &mut c,
        &modern(both, "    park x\n    cant both()\n"),
        "wake x; park y",
        "cant",
        &modern(
            both,
            "    park x\n    wake x\n    park y\n    cant both()\n",
        ),
    );
    fixed(
        &mut c,
        &modern(both, "    park x; cant both()\n"),
        "wake x; park y",
        "cant",
        &modern(both, "    park x; wake x; park y; cant both()\n"),
    );
    let field = "struct P { x: u32, y: u32 }\np: P\nfn bump() { p.x += 1 }\n";
    fixed(
        &mut c,
        &modern(field, "    park p.x\n    cant bump()\n"),
        "wake p.x",
        "cant",
        &modern(field, "    park p.x\n    wake p.x\n    cant bump()\n"),
    );
    let wide = "w: u64\nfn bump() { w += 1 }\n";
    fixed(
        &mut c,
        &modern(wide, "    park w\n    cant bump()\n"),
        "wake w",
        "cant",
        &modern(wide, "    park w\n    wake w\n    cant bump()\n"),
    );
    c.close();
}

#[test]
fn inline_calls_get_the_statements_on_the_same_line() {
    let mut c = Client::start();
    c.initialize();
    for how in ["cant", "recant"] {
        let text = format!("edition \"2027\"\n{BUMP}fn main() {{ park x; {how} bump() }}\n");
        fixed(
            &mut c,
            &text,
            "wake x",
            how,
            &text.replace("park x; ", "park x; wake x; "),
        );
    }
    for how in ["call", "uncall"] {
        let text = legacy(OLD_BUMP, &format!("  park x; {how} bump\n"));
        fixed(
            &mut c,
            &text,
            "wake x",
            how,
            &text.replace("park x; ", "park x; wake x; "),
        );
    }
    c.close();
}

#[test]
fn calls_nested_in_branches_and_loops_are_fixed_in_place() {
    let mut c = Client::start();
    c.initialize();
    let d = "x: u32\nc: u32\nfn bump() { x += 1 }\n";
    let then = modern(
        d,
        "    if c == 0 {\n        park x\n        cant bump()\n    } else {\n        skip\n    } fi c == 0\n",
    );
    fixed(
        &mut c,
        &then,
        "wake x",
        "cant",
        &then.replace("park x\n", "park x\n        wake x\n"),
    );
    let other = modern(
        d,
        "    if c == 0 {\n        skip\n    } else {\n        park x\n        recant bump()\n    } fi c == 0\n",
    );
    fixed(
        &mut c,
        &other,
        "wake x",
        "recant",
        &other.replace("park x\n", "park x\n        wake x\n"),
    );
    let each = modern(
        BUMP,
        "    for i in 0..4 {\n        park x\n        cant bump()\n    }\n",
    );
    fixed(
        &mut c,
        &each,
        "wake x",
        "cant",
        &each.replace("park x\n", "park x\n        wake x\n"),
    );
    let one = modern(BUMP, "    for i in 0..4 { park x; cant bump() }\n");
    fixed(
        &mut c,
        &one,
        "wake x",
        "cant",
        &one.replace("park x; ", "park x; wake x; "),
    );
    let old = "x c\nprocedure bump\n  x += 1\nprocedure main\n  if c == 0 then\n    park x;\n    uncall bump\n  else\n    skip\n  fi c == 0\n";
    fixed(
        &mut c,
        old,
        "wake x",
        "uncall",
        &old.replace("    park x;\n", "    park x;\n    wake x;\n"),
    );
    let from = "x i\nprocedure bump\n  x += 1\nprocedure main\n  from i == 0 do\n    i += 1\n  loop\n    park x;\n    call bump\n  until i == 4\n";
    fixed(
        &mut c,
        from,
        "wake x",
        "call",
        &from.replace("    park x;\n", "    park x;\n    wake x;\n"),
    );
    c.close();
}

#[test]
fn unsettled_recursion_and_unverified_edits_offer_no_insertion() {
    let mut c = Client::start();
    c.initialize();
    let cycle = "x: u32\nfn a() { cant b(); park x }\nfn b() { cant a(); wake x }\n";
    withheld(&mut c, &modern(cycle, "    skip\n"));
    withheld(&mut c, &modern(cycle, "    cant a()\n"));
    withheld(
        &mut c,
        &modern(
            "x: u32\nfn takes_parked() { wake x; park x }\n",
            "    cant takes_parked()\n",
        ),
    );
    withheld(
        &mut c,
        &modern(BUMP, "    park x\n    cant bump()\n    wake x\n"),
    );
    withheld(
        &mut c,
        &legacy(OLD_BUMP, "  park x;\n  call bump;\n  wake x\n"),
    );
    c.close();
}
