#![doc = "Wake-mode, edition and spelling quick fixes, each verified against the full check pipeline, through LSP stdio."]
#[path = "../src/json.rs"]
mod json;
#[allow(dead_code)]
#[path = "ide/support.rs"]
mod support;
use json::{Json, object, string};
use support::*;

const URI: &str = "file:///wake-edition-typo-quickfix/main.rc";

const MODERN: &str = "edition \"2027\"\n";

const POINT: &str = "struct Point { x: u32, y: u32 }\n";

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

fn titles(c: &mut Client, text: &str) -> Vec<String> {
    offered(c, text).into_iter().map(|(t, _)| t).collect()
}

fn take(c: &mut Client, text: &str, title: &str) -> String {
    let found = offered(c, text);
    let hit = found.iter().find(|(t, _)| t == title);
    hit.unwrap_or_else(|| panic!("{title}: {found:?}"))
        .1
        .clone()
}

fn chain(c: &mut Client, text: &str, steps: &[&str]) -> String {
    let mut text = text.to_owned();
    for title in steps {
        text = take(c, &text, title);
    }
    assert_eq!(codes(c, &text), Vec::<String>::new(), "{text}");
    text
}

fn only(c: &mut Client, text: &str, code: &str, title: &str) -> String {
    assert_eq!(codes(c, text), [code], "{text}");
    assert_eq!(titles(c, text), [title], "{text}");
    chain(c, text, &[title])
}

const TO_WAKEZ: &str = "Replace `wake` with `wakez`";
const TO_WAKE: &str = "Replace `wakez` with `wake`";

#[test]
fn wake_mode_flips_in_both_editions() {
    let mut c = Client::start();
    c.initialize();
    let text = format!("{MODERN}x: u32\nfn main() {{ parkz x; wake x }}\n");
    let done = only(&mut c, &text, "R-CHG-003", TO_WAKEZ);
    assert!(done.contains("parkz x; wakez x }"), "{done}");
    let text = format!("{MODERN}x: u32\nfn main() {{ park x; wakez x }}\n");
    let done = only(&mut c, &text, "R-CHG-003", TO_WAKE);
    assert!(done.contains("park x; wake x }"), "{done}");
    let done = only(
        &mut c,
        "x\n\nprocedure main\n  parkz x;\n  wake x\n",
        "R-CHG-003",
        TO_WAKEZ,
    );
    assert!(done.ends_with("  parkz x;\n  wakez x\n"), "{done}");
    let done = only(
        &mut c,
        "x\n\nprocedure main\n  park x;\n  wakez x\n",
        "R-CHG-003",
        TO_WAKE,
    );
    assert!(done.ends_with("  park x;\n  wake x\n"), "{done}");
    c.close();
}

#[test]
fn wake_mode_flips_beside_other_charge_errors() {
    let mut c = Client::start();
    c.initialize();
    let two = format!("{MODERN}x: u32\ny: u32\nfn main() {{ parkz x; park y; wake x; wakez y }}\n");
    assert_eq!(codes(&mut c, &two), ["R-CHG-003", "R-CHG-003"]);
    assert_eq!(titles(&mut c, &two), [TO_WAKEZ, TO_WAKE]);
    let done = chain(&mut c, &two, &[TO_WAKE, TO_WAKEZ]);
    assert!(done.contains("wakez x; wake y }"), "{done}");
    chain(&mut c, &two, &[TO_WAKEZ, TO_WAKE]);
    let parked = format!(
        "{MODERN}x: u32\ny: u32\nfn main() {{ parkz x; wake x; park y; park y; wake y }}\n"
    );
    assert_eq!(codes(&mut c, &parked), ["R-CHG-003", "R-CHG-004"]);
    assert_eq!(
        titles(&mut c, &parked),
        [TO_WAKEZ, "Remove redundant `park`"]
    );
    let next = take(&mut c, &parked, TO_WAKEZ);
    assert_eq!(codes(&mut c, &next), ["R-CHG-004"]);
    assert_eq!(titles(&mut c, &next), ["Remove redundant `park`"]);
    let live = format!("{MODERN}x: u32\ny: u32\nfn main() {{ parkz x; wake x; wake y }}\n");
    assert_eq!(codes(&mut c, &live), ["R-CHG-003", "R-CHG-002"]);
    assert_eq!(titles(&mut c, &live), [TO_WAKEZ, "Remove redundant `wake`"]);
    c.close();
}

#[test]
fn wake_of_a_live_variable_offers_no_flip() {
    let mut c = Client::start();
    c.initialize();
    let modern = format!("{MODERN}x: u32\nfn main() {{ wake x }}\n");
    assert_eq!(codes(&mut c, &modern), ["R-CHG-002"]);
    assert_eq!(titles(&mut c, &modern), ["Remove redundant `wake`"]);
    let first = "x\n\nprocedure main\n  wakez x\n";
    assert_eq!(codes(&mut c, first), ["R-CHG-002"]);
    assert_eq!(titles(&mut c, first), ["Remove redundant `wakez`"]);
    c.close();
}

const TO_2027: &str = "Change edition to \"2027\"";
const TO_2026: &str = "Change edition to \"2026\"";

#[test]
fn unknown_edition_offers_the_edition_the_body_parses_in() {
    let mut c = Client::start();
    c.initialize();
    let done = only(
        &mut c,
        "edition \"2025\"\nfn main() {}\n",
        "R-EDT-001",
        TO_2027,
    );
    assert_eq!(done, "edition \"2027\"\nfn main() {}\n");
    let done = only(
        &mut c,
        "edition \"2025\";\nfn main() {}\n",
        "R-EDT-001",
        TO_2027,
    );
    assert_eq!(done, "edition \"2027\";\nfn main() {}\n");
    let done = only(
        &mut c,
        "edition \"2025\"\nprocedure main\n  skip\n",
        "R-EDT-001",
        TO_2026,
    );
    assert_eq!(done, "edition \"2026\"\nprocedure main\n  skip\n");
    c.close();
}

#[test]
fn unknown_edition_fix_survives_a_semantic_error() {
    let mut c = Client::start();
    c.initialize();
    let text = "edition \"2025\"\nsx: secret u32\ny: u32\nfn main() { y ^= sx }\n";
    assert_eq!(codes(&mut c, text), ["R-EDT-001"]);
    assert_eq!(titles(&mut c, text), [TO_2027]);
    let next = take(&mut c, text, TO_2027);
    assert_eq!(codes(&mut c, &next), ["R-SEC-004"]);
    chain(&mut c, &next, &["Mark `y` as secret"]);
    let neither = "edition \"2025\"\nfn main() { @@@ }\n";
    assert_eq!(codes(&mut c, neither), ["R-EDT-001"]);
    assert_eq!(titles(&mut c, neither), Vec::<String>::new());
    c.close();
}

const TOTAL: &str = "Replace `totla` with `total`";

#[test]
fn undeclared_names_take_the_close_spelling() {
    let mut c = Client::start();
    c.initialize();
    let global = format!("{MODERN}total: u32\nfn main() {{ totla += 1 }}\n");
    only(&mut c, &global, "R-WF-003", TOTAL);
    let local = format!(
        "{MODERN}out: u32\nfn main() {{ local total = 0 {{ totla += 1; total -= 1 }} delocal total = 0 }}\n"
    );
    only(&mut c, &local, "R-WF-003", TOTAL);
    let param = format!(
        "{MODERN}out: u32\nfn f(total: &mut u32) {{ totla += 1 }}\nfn main() {{ cant f(&mut out) }}\n"
    );
    only(&mut c, &param, "R-WF-003", TOTAL);
    let constant = format!("{MODERN}const TOTAL = 4\nout: u32\nfn main() {{ out += TOTLA }}\n");
    let done = only(
        &mut c,
        &constant,
        "R-WF-003",
        "Replace `TOTLA` with `TOTAL`",
    );
    assert!(done.contains("out += TOTAL }"), "{done}");
    only(
        &mut c,
        "total\n\nprocedure main\n  totla += 1\n",
        "R-WF-003",
        TOTAL,
    );
    c.close();
}

const STEP: &str = "Replace `step_rnd` with `step_round`";

#[test]
fn unknown_procedures_and_methods_take_the_close_spelling() {
    let mut c = Client::start();
    c.initialize();
    let free = format!(
        "{MODERN}out: u32\nfn step_round() {{ out += 1 }}\nfn main() {{ cant step_rnd() }}\n"
    );
    only(&mut c, &free, "R-WF-006", STEP);
    only(
        &mut c,
        "out\n\nprocedure step_round\n  out += 1\n\nprocedure main\n  call step_rnd\n",
        "R-WF-006",
        STEP,
    );
    let method = format!(
        "{MODERN}{POINT}struct Other {{ z: u32 }}\np: Point\nimpl Point {{ fn step_round(&mut self) {{ self.x += 1 }} }}\nimpl Other {{ fn step_rond(&mut self) {{ self.z += 1 }} }}\nfn main() {{ cant p.step_rnd() }}\n"
    );
    let done = only(&mut c, &method, "R-WF-006", STEP);
    assert!(done.contains("cant p.step_round() }"), "{done}");
    let qualified = format!(
        "{MODERN}{POINT}p: Point\nimpl Point {{ fn step_round(&mut self) {{ self.x += 1 }} }}\nfn main() {{ cant Point::step_rnd(&mut p) }}\n"
    );
    assert_eq!(codes(&mut c, &qualified), ["R-WF-006"]);
    assert_eq!(titles(&mut c, &qualified), Vec::<String>::new());
    c.close();
}

#[test]
fn unknown_types_and_fields_take_the_close_spelling() {
    let mut c = Client::start();
    c.initialize();
    let record = format!("{MODERN}{POINT}p: Piont\nfn main() {{ p.x += 1 }}\n");
    only(&mut c, &record, "R-WF-018", "Replace `Piont` with `Point`");
    let tagged = format!("{MODERN}enum State {{ Idle, Busy }}\ns: Stat\nfn main() {{ }}\n");
    only(&mut c, &tagged, "R-WF-018", "Replace `Stat` with `State`");
    let member = format!(
        "{MODERN}{POINT}struct Other {{ xy: u32 }}\np: Point\no: Other\nfn main() {{ p.xx += 1; o.xy += 1 }}\n"
    );
    let done = only(&mut c, &member, "R-WF-019", "Replace `xx` with `x`");
    assert!(done.contains("{ p.x += 1; o.xy += 1 }"), "{done}");
    c.close();
}

#[test]
fn two_typos_are_fixed_one_by_one() {
    let mut c = Client::start();
    c.initialize();
    let count = "Replace `cuont` with `count`";
    let text = format!("{MODERN}total: u32\ncount: u32\nfn main() {{ totla += 1; cuont += 1 }}\n");
    assert_eq!(codes(&mut c, &text), ["R-WF-003", "R-WF-003"]);
    assert_eq!(titles(&mut c, &text), [TOTAL, count]);
    let once = take(&mut c, &text, TOTAL);
    assert_eq!(titles(&mut c, &once), [count]);
    let done = chain(&mut c, &text, &[count, TOTAL]);
    assert!(done.contains("{ total += 1; count += 1 }"), "{done}");
    c.close();
}

#[test]
fn distant_and_ill_typed_spellings_are_withheld() {
    let mut c = Client::start();
    c.initialize();
    let distant = format!("{MODERN}total: u32\nfn main() {{ tally += 1 }}\n");
    assert_eq!(codes(&mut c, &distant), ["R-WF-003"]);
    assert_eq!(titles(&mut c, &distant), Vec::<String>::new());
    let short = format!("{MODERN}abc: u32\nfn main() {{ xyc += 1 }}\n");
    assert_eq!(titles(&mut c, &short), Vec::<String>::new());
    let typed = format!(
        "{MODERN}{POINT}total: u32\ntotak: Point\nout: u32\nfn main() {{ out += totla }}\n"
    );
    assert_eq!(titles(&mut c, &typed), [TOTAL]);
    let record = format!("{MODERN}{POINT}totak: Point\nout: u32\nfn main() {{ out += totla }}\n");
    assert_eq!(codes(&mut c, &record), ["R-WF-003"]);
    assert_eq!(titles(&mut c, &record), Vec::<String>::new());
    let many =
        format!("{MODERN}va: u32\nvb: u32\nvc: u32\nvd: u32\nve: u32\nfn main() {{ vz += 1 }}\n");
    assert_eq!(
        titles(&mut c, &many),
        [
            "Replace `vz` with `va`",
            "Replace `vz` with `vb`",
            "Replace `vz` with `vc`"
        ]
    );
    c.close();
}

#[test]
fn a_spelling_that_names_a_parked_variable_is_withheld() {
    let mut c = Client::start();
    c.initialize();
    let text = format!("{MODERN}x: u32\ny: u32\nfn main() {{ park y; w += 1; wake y }}\n");
    assert_eq!(codes(&mut c, &text), ["R-WF-003"]);
    assert_eq!(titles(&mut c, &text), ["Replace `w` with `x`"]);
    let parked = text.replace("w += 1", "y += 1");
    assert_eq!(codes(&mut c, &parked), ["R-CHG-001"]);
    let live = format!("{MODERN}x: u32\ny: u32\nfn main() {{ w += 1 }}\n");
    assert_eq!(
        titles(&mut c, &live),
        ["Replace `w` with `x`", "Replace `w` with `y`"]
    );
    let wake_typo = format!("{MODERN}x: u32\nfn main() {{ parkz x; wake xx }}\n");
    assert_eq!(codes(&mut c, &wake_typo), ["R-WF-003"]);
    assert_eq!(titles(&mut c, &wake_typo), Vec::<String>::new());
    c.close();
}

#[test]
fn earlier_stage_fixes_still_offer_when_a_park_error_sits_elsewhere() {
    let mut c = Client::start();
    c.initialize();
    let wakez = "Replace `wake` with `wakez`";
    let secret = format!(
        "{MODERN}sx: secret u32\ny: u32\nx: u32\nfn main() {{ y ^= sx; parkz x; wake x }}\n"
    );
    assert_eq!(codes(&mut c, &secret), ["R-SEC-004"]);
    let done = chain(&mut c, &secret, &["Mark `y` as secret", wakez]);
    assert!(
        done.contains("y: secret u32") && done.contains("wakez x"),
        "{done}"
    );

    let end_parked = format!("{MODERN}total: u32\nx: u32\nfn main() {{ totla += 1; park x }}\n");
    assert_eq!(codes(&mut c, &end_parked), ["R-WF-003"]);
    let after = take(&mut c, &end_parked, TOTAL);
    assert_eq!(codes(&mut c, &after), ["R-CHG-008"]);

    let wake_other =
        format!("{MODERN}total: u32\nx: u32\nfn main() {{ parkz x; totla += 1; wake x }}\n");
    let done = chain(&mut c, &wake_other, &[TOTAL, wakez]);
    assert!(done.contains("total += 1; wakez x"), "{done}");

    let borrow = format!(
        "{MODERN}x: u32\ny: u32\nfn bump(v: &u32) {{ v += 1 }}\nfn main() {{ cant bump(&mut y); parkz x; wake x }}\n"
    );
    assert_eq!(codes(&mut c, &borrow), ["R-CHG-009", "R-CHG-009"]);
    let done = chain(&mut c, &borrow, &["Change parameter to &mut", wakez]);
    assert!(
        done.contains("v: &mut u32") && done.contains("wakez x"),
        "{done}"
    );

    let matched = format!(
        "{MODERN}enum State {{ Idle, Busy }}\ns: State\nx: u32\nfn main() {{\n    match s {{\n        State::Idle => {{}},\n    }}\n    parkz x\n    wake x\n}}\n"
    );
    assert_eq!(codes(&mut c, &matched), ["R-WF-030"]);
    let done = chain(&mut c, &matched, &["Add missing match arms", wakez]);
    assert!(
        done.contains("State::Busy => {}") && done.contains("wakez x"),
        "{done}"
    );

    let const_mut = format!(
        "{MODERN}const fn f(n: u32) -> u32 {{ n += 1; n }}\nconst N: u32 = f(1);\nx: u32\nfn main() {{ parkz x; wake x }}\n"
    );
    assert_eq!(codes(&mut c, &const_mut), ["R-WF-017", "R-WF-017"]);
    let done = chain(&mut c, &const_mut, &["Make `n` mutable", wakez]);
    assert!(
        done.contains("mut n: u32") && done.contains("wakez x"),
        "{done}"
    );

    let delocal = format!(
        "{MODERN}x: u32\nfn main() {{ local t = 0 {{}} delocal u = 0; parkz x; wake x }}\n"
    );
    assert_eq!(codes(&mut c, &delocal), ["R-WF-008"]);
    let done = chain(&mut c, &delocal, &["Rename delocal to t", wakez]);
    assert!(
        done.contains("delocal t = 0") && done.contains("wakez x"),
        "{done}"
    );
    c.close();
}
