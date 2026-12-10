#![doc = "Parked-access wake quick fixes, the stage-crossing end-parked guard, and hint-only action deduplication, through LSP stdio."]
#[path = "../src/json.rs"]
mod json;
#[allow(dead_code)]
#[path = "ide/support.rs"]
mod support;
use json::{Json, object, string};
use support::*;

const URI: &str = "file:///parked-access-quickfix-hygiene/main.rc";

const MODERN: &str = "edition \"2027\"\n";

fn codes(c: &mut Client, text: &str) -> Vec<String> {
    c.open(URI, text);
    c.result("textDocument/documentSymbol", doc(URI));
    let mut found: Vec<String> = c.diagnostics[URI]
        .array()
        .unwrap()
        .iter()
        .map(|d| field(d, "code").str().unwrap_or("").to_owned())
        .collect();
    found.sort();
    found
}

fn actions(c: &mut Client, text: &str) -> Vec<Json> {
    assert!(!codes(c, text).is_empty(), "{text}");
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
    c.result("textDocument/codeAction", params)
        .array()
        .unwrap()
        .to_vec()
}

fn offered(c: &mut Client, text: &str) -> Vec<(String, String)> {
    actions(c, text)
        .iter()
        .filter_map(|action| {
            let edit = action.get("edit")?;
            let edited = apply(text, field(field(edit, "changes"), URI));
            Some((field(action, "title").str().unwrap().to_owned(), edited))
        })
        .collect()
}

fn take(c: &mut Client, text: &str, title: &str) -> String {
    let found = offered(c, text);
    let hit = found.iter().find(|(t, _)| t == title);
    hit.unwrap_or_else(|| panic!("{title}: {found:?}"))
        .1
        .clone()
}

fn wakes(c: &mut Client, text: &str, title: &str, expected: &str) {
    let fixed = take(c, text, title);
    assert_eq!(fixed, expected, "{text}");
    assert_eq!(codes(c, &fixed), Vec::<String>::new(), "{fixed}");
}

#[test]
fn parked_access_wakes_the_variable_before_the_statement() {
    let mut c = Client::start();
    c.initialize();
    let wake_x = "Wake `x` before statement";
    let one = format!("{MODERN}x: u32\nfn main() {{ park x; x += 1 }}\n");
    assert_eq!(codes(&mut c, &one), ["R-CHG-001", "R-CHG-008"]);
    wakes(
        &mut c,
        &one,
        wake_x,
        &one.replace("x += 1", "wake x; x += 1"),
    );
    let zero = format!("{MODERN}x: u32\nfn main() {{ parkz x; x += 1 }}\n");
    wakes(
        &mut c,
        &zero,
        wake_x,
        &zero.replace("x += 1", "wakez x; x += 1"),
    );
    let lines = format!("{MODERN}x: u32\nfn main() {{\n    park x\n    x += 1\n}}\n");
    let fixed = lines.replace("    x += 1", "    wake x\n    x += 1");
    wakes(&mut c, &lines, wake_x, &fixed);
    let field = format!(
        "{MODERN}struct P {{ x: u32, y: u32 }}\np: P\ny: u32\nfn main() {{ park p.x; y += p.x }}\n"
    );
    let fixed = field.replace("y += p.x", "wake p.x; y += p.x");
    wakes(&mut c, &field, "Wake `p.x` before statement", &fixed);
    let wide = format!("{MODERN}x: u64\ny: u64\nfn main() {{ park x; y += x }}\n");
    let wide_wakes: Vec<String> = offered(&mut c, &wide)
        .into_iter()
        .map(|(t, _)| t)
        .filter(|t| t == wake_x)
        .collect();
    assert_eq!(wide_wakes, [wake_x]);
    wakes(
        &mut c,
        &wide,
        wake_x,
        &wide.replace("y += x", "wake x; y += x"),
    );
    let borrow = format!(
        "{MODERN}x: u32\ny: u32\nfn f(v: &u32) {{ y += v }}\nfn main() {{ park x; cant f(&x) }}\n"
    );
    let fixed = borrow.replace("cant f(&x)", "wake x; cant f(&x)");
    wakes(&mut c, &borrow, wake_x, &fixed);
    let cond = format!(
        "{MODERN}x: u32\ny: u32\nfn main() {{\n  park x\n  if x == 0 {{\n    y += 1\n  }}\n}}\n"
    );
    let fixed = cond.replace("  if x", "  wake x\n  if x");
    wakes(&mut c, &cond, wake_x, &fixed);
    let legacy = "u32 x\nprocedure main\n  park x;\n  x += 1\n";
    let fixed = legacy.replace("  x += 1", "  wake x;\n  x += 1");
    wakes(&mut c, legacy, wake_x, &fixed);
    c.close();
}

#[test]
fn parked_access_wake_is_withheld_when_a_later_wake_exists() {
    let mut c = Client::start();
    c.initialize();
    let text = format!("{MODERN}x: u32\nfn main() {{ park x; x += 1; wake x }}\n");
    assert_eq!(codes(&mut c, &text), ["R-CHG-001"]);
    assert_eq!(offered(&mut c, &text), Vec::new());
    let legacy = "u32 x\nprocedure main\n  park x;\n  x += 1;\n  wake x\n";
    assert_eq!(codes(&mut c, legacy), ["R-CHG-001"]);
    assert_eq!(offered(&mut c, legacy), Vec::new());
    c.close();
}

#[test]
fn stage_crossing_fixes_that_leave_the_edit_parked_are_withheld() {
    let mut c = Client::start();
    c.initialize();
    let typo = format!("{MODERN}x: u32\ny: u32\nfn main() {{ park x; wake x; park z }}\n");
    assert_eq!(codes(&mut c, &typo), ["R-WF-003"]);
    assert_eq!(offered(&mut c, &typo), Vec::new());
    let other = format!("{MODERN}x: u32\ny: u32\nfn main() {{ park x; z += 1 }}\n");
    assert_eq!(codes(&mut c, &other), ["R-WF-003"]);
    let fixed = take(&mut c, &other, "Replace `z` with `y`");
    assert_eq!(fixed, other.replace("z += 1", "y += 1"));
    assert_eq!(codes(&mut c, &fixed), ["R-CHG-008"]);
    let field_typo = format!(
        "{MODERN}struct P {{ x: u32, y: u32 }}\np: P\nfn main() {{ park p.x; wake p.x; park p.z }}\n"
    );
    assert_eq!(codes(&mut c, &field_typo), ["R-WF-019"]);
    assert_eq!(offered(&mut c, &field_typo), Vec::new());
    let other_field = format!(
        "{MODERN}struct P {{ x: u32, y: u32 }}\np: P\nq: P\nfn main() {{ park q.y; p.z += 1 }}\n"
    );
    assert_eq!(codes(&mut c, &other_field), ["R-WF-019"]);
    let fixed = take(&mut c, &other_field, "Replace `z` with `y`");
    assert_eq!(fixed, other_field.replace("p.z += 1", "p.y += 1"));
    assert_eq!(codes(&mut c, &fixed), ["R-CHG-008"]);
    let main_var = format!("{MODERN}main: u32\nx: u32\nfn main() {{ park x; mian += 1 }}\n");
    assert_eq!(codes(&mut c, &main_var), ["R-WF-003"]);
    let fixed = take(&mut c, &main_var, "Replace `mian` with `main`");
    assert_eq!(fixed, main_var.replace("mian += 1", "main += 1"));
    assert_eq!(codes(&mut c, &fixed), ["R-CHG-008"]);
    let main_field = format!(
        "{MODERN}struct S {{ main: u32, b: u32 }}\ns: S\nx: u32\nfn main() {{ park x; s.mian += 1 }}\n"
    );
    assert_eq!(codes(&mut c, &main_field), ["R-WF-019"]);
    let fixed = take(&mut c, &main_field, "Replace `mian` with `main`");
    assert_eq!(fixed, main_field.replace("s.mian += 1", "s.main += 1"));
    assert_eq!(codes(&mut c, &fixed), ["R-CHG-008"]);
    let parked_main_field = format!(
        "{MODERN}struct S {{ main: u32, b: u32 }}\ns: S\nfn main() {{ park s.b; wake s.b; park s.mian }}\n"
    );
    assert_eq!(codes(&mut c, &parked_main_field), ["R-WF-019"]);
    assert_eq!(offered(&mut c, &parked_main_field), Vec::new());
    c.close();
}

#[test]
fn hint_only_actions_are_offered_once_per_range() {
    let mut c = Client::start();
    c.initialize();
    let text = format!(
        "{MODERN}const N: u32 = 3\nx: u32\nfn main()\n  requires old(N) == 4\n{{ x += 1 }}\n"
    );
    assert_eq!(codes(&mut c, &text), ["R-WF-023", "R-WF-023"]);
    let found = actions(&mut c, &text);
    let titles: Vec<&str> = found
        .iter()
        .map(|a| field(a, "title").str().unwrap())
        .collect();
    let hints = found.iter().filter(|a| a.get("command").is_some()).count();
    let edits = found.iter().filter(|a| a.get("edit").is_some()).count();
    assert_eq!((hints, edits), (1, 1), "{titles:?}");
    assert!(titles.contains(&"Remove `old(...)` wrapper"), "{titles:?}");
    let two = format!(
        "{MODERN}const N: u32 = 3\nx: u32\nfn main()\n  requires old(x) > 0\n  ensures x == old(N) + 1\n{{ x += 1 }}\n"
    );
    assert_eq!(codes(&mut c, &two), ["R-WF-023", "R-WF-023"]);
    let hints = actions(&mut c, &two)
        .iter()
        .filter(|a| a.get("command").is_some())
        .count();
    assert_eq!(hints, 2);
    c.close();
}
