#![doc = "Call-site borrow-mode and `for` bound quick fixes, through LSP stdio."]
#[path = "../src/json.rs"]
mod json;
#[allow(dead_code)]
#[path = "ide/support.rs"]
mod support;
use json::{Json, object, string};
use support::*;

const URI: &str = "file:///borrow-loop-quickfix/main.rc";

const MODERN: &str = "edition \"2027\"\n";

const TO_MUT: &str = "Change argument to &mut";
const TO_SHARED: &str = "Change argument to &";
const PARAM: &str = "Change parameter to &mut";
const SWAP: &str = "Swap loop bounds";
const INCLUSIVE: &str = "Change .. to ..=";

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
    c.result("textDocument/codeAction", params)
        .array()
        .unwrap()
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
    hit.unwrap_or_else(|| panic!("{title}: {text}: {found:?}"))
        .1
        .clone()
}

#[doc = "The file `shape` with `before` at `@`: it reports only `code`, `title` rewrites `before` to `after`, and the result is clean."]
fn mends(c: &mut Client, shape: &str, code: &str, title: &str, before: &str, after: &str) {
    let text = shape.replace('@', before);
    let reported = codes(c, &text);
    assert!(
        !reported.is_empty() && reported.iter().all(|found| found == code),
        "{text}: {reported:?}"
    );
    let found = offered(c, &text);
    let titles: Vec<&str> = found.iter().map(|(t, _)| t.as_str()).collect();
    assert_eq!(titles, [title], "{text}");
    let fixed = take(c, &text, title);
    assert_eq!(fixed, shape.replace('@', after), "{text}");
    assert_eq!(codes(c, &fixed), Vec::<String>::new(), "{fixed}");
}

#[test]
fn shared_arguments_to_exclusive_parameters_become_exclusive() {
    let mut c = Client::start();
    c.initialize();
    let scalar = format!("{MODERN}x: u32\nfn bump(v: &mut u32) {{ v += 1 }}\nfn main() {{ @ }}\n");
    for (before, after) in [
        ("cant bump(&x)", "cant bump(&mut x)"),
        ("recant bump(&x)", "recant bump(&mut x)"),
        ("uncall bump(&x)", "uncall bump(&mut x)"),
        ("cant bump(& x)", "cant bump(&mut x)"),
        ("cant bump(&\tx)", "cant bump(&mut x)"),
        ("cant bump(& // keep\n x)", "cant bump(&mut // keep\n x)"),
        ("cant bump(&\n x)", "cant bump(&mut\n x)"),
    ] {
        mends(&mut c, &scalar, "R-CHG-009", TO_MUT, before, after);
    }
    let method = format!(
        "{MODERN}struct P {{ x: u32 }}\np: P\nx: u32\nimpl P {{ fn bump(&mut self, v: &mut u32) {{ v += 1 }} }}\nfn main() {{ @ }}\n"
    );
    let (before, after) = ("cant p.bump(&x)", "cant p.bump(&mut x)");
    mends(&mut c, &method, "R-CHG-009", TO_MUT, before, after);
    let field = format!(
        "{MODERN}struct P {{ x: u32 }}\np: P\nfn bump(v: &mut u32) {{ v += 1 }}\nfn main() {{ @ }}\n"
    );
    let (before, after) = ("cant bump(&p.x)", "cant bump(&mut p.x)");
    mends(&mut c, &field, "R-CHG-009", TO_MUT, before, after);
    let element = format!(
        "{MODERN}struct C {{ n: u32 }}\na: [C; 4]\nfn bump(v: &mut C) {{ v.n += 1 }}\nfn main() {{ @ }}\n"
    );
    let (before, after) = ("cant bump(&a[0])", "cant bump(&mut a[0])");
    mends(&mut c, &element, "R-CHG-009", TO_MUT, before, after);
    let legacy = "u32 x\nprocedure bump(u32 v) v += 1\nprocedure main @\n";
    for (before, after) in [
        ("call bump(&x)", "call bump(&mut x)"),
        ("uncall bump(&x)", "uncall bump(&mut x)"),
    ] {
        mends(&mut c, legacy, "R-CHG-009", TO_MUT, before, after);
    }
    c.close();
}

#[test]
fn exclusive_arguments_to_shared_parameters_become_shared() {
    let mut c = Client::start();
    c.initialize();
    let scalar =
        format!("{MODERN}x: u32\ny: u32\nfn read(v: &u32) {{ y += v }}\nfn main() {{ @ }}\n");
    for (before, after) in [
        ("cant read(&mut x)", "cant read(&x)"),
        ("recant read(&mut x)", "recant read(&x)"),
        ("uncall read(&mut x)", "uncall read(&x)"),
        ("cant read(& mut x)", "cant read(&x)"),
        ("cant read(&mut  x)", "cant read(&x)"),
        ("cant read(&mut // keep\n x)", "cant read(&// keep\n x)"),
        ("cant read(& // keep\n mut x)", "cant read(& // keep\n x)"),
        ("cant read(&mut\n x)", "cant read(&\n x)"),
    ] {
        mends(&mut c, &scalar, "R-CHG-009", TO_SHARED, before, after);
    }
    let method = format!(
        "{MODERN}struct P {{ x: u32 }}\np: P\nx: u32\nimpl P {{ fn read(&mut self, v: &u32) {{ self.x += v }} }}\nfn main() {{ @ }}\n"
    );
    let (before, after) = ("cant p.read(&mut x)", "cant p.read(&x)");
    mends(&mut c, &method, "R-CHG-009", TO_SHARED, before, after);
    let field = format!(
        "{MODERN}struct P {{ x: u32 }}\np: P\ny: u32\nfn read(v: &u32) {{ y += v }}\nfn main() {{ @ }}\n"
    );
    let (before, after) = ("cant read(&mut p.x)", "cant read(&p.x)");
    mends(&mut c, &field, "R-CHG-009", TO_SHARED, before, after);
    let element = format!(
        "{MODERN}struct C {{ n: u32 }}\na: [C; 4]\ny: u32\nfn read(v: &C) {{ y += v.n }}\nfn main() {{ @ }}\n"
    );
    let (before, after) = ("cant read(&mut a[0])", "cant read(&a[0])");
    mends(&mut c, &element, "R-CHG-009", TO_SHARED, before, after);
    let legacy = "u32 x\nu32 out\nprocedure reader(&u32 a) out += a\nprocedure main @\n";
    let (before, after) = ("call reader(&mut x)", "call reader(&x)");
    mends(&mut c, legacy, "R-CHG-009", TO_SHARED, before, after);
    c.close();
}

#[test]
fn parameter_mutation_still_changes_the_parameter() {
    let mut c = Client::start();
    c.initialize();
    for text in [
        format!("{MODERN}fn f(x: &u32) {{ x += 1 }}\nfn main() {{}}\n"),
        "procedure f(&u32 x) x += 1\nprocedure main skip\n".to_owned(),
        format!(
            "{MODERN}struct P {{ x: u32 }}\nimpl P {{ fn f(&self) {{ self.x += 1 }} }}\nfn main() {{}}\n"
        ),
    ] {
        assert_eq!(codes(&mut c, &text), ["R-CHG-009"]);
        let found = offered(&mut c, &text);
        let titles: Vec<&str> = found.iter().map(|(t, _)| t.as_str()).collect();
        assert_eq!(titles, [PARAM], "{text}");
        assert_eq!(codes(&mut c, &found[0].1), Vec::<String>::new(), "{text}");
    }
    let other = format!(
        "{MODERN}x: u32\nfn f(v: &u32) {{ v += 1 }}\nfn main() {{ for i in 5..1 {{ x += 1 }} }}\n"
    );
    assert_eq!(codes(&mut c, &other), ["R-CHG-009", "R-WF-010"]);
    let fixed = take(&mut c, &other, PARAM);
    assert_eq!(fixed, other.replace("v: &u32", "v: &mut u32"));
    assert_eq!(codes(&mut c, &fixed), ["R-WF-010"]);
    let fixed = take(&mut c, &fixed, SWAP);
    assert_eq!(codes(&mut c, &fixed), Vec::<String>::new(), "{fixed}");
    let both = format!(
        "{MODERN}y: u32\nfn bump(v: &u32) {{ v += 1 }}\nfn main() {{ cant bump(&mut y) }}\n"
    );
    assert_eq!(codes(&mut c, &both), ["R-CHG-009", "R-CHG-009"]);
    let mut titles: Vec<String> = offered(&mut c, &both).into_iter().map(|(t, _)| t).collect();
    titles.sort();
    assert_eq!(titles, [TO_SHARED, PARAM]);
    let fixed = take(&mut c, &both, PARAM);
    assert_eq!(codes(&mut c, &fixed), Vec::<String>::new(), "{fixed}");
    c.close();
}

#[test]
fn inverted_loop_bounds_are_swapped() {
    let mut c = Client::start();
    c.initialize();
    let modern = format!("{MODERN}x: u32\nfn main() {{ for i in @ {{ x += 1 }} }}\n");
    for (before, after) in [
        ("5..1", "1..5"),
        ("5..=1", "1..=5"),
        ("(5..1).rev()", "(1..5).rev()"),
        ("(5..=1).rev()", "(1..=5).rev()"),
        ("(1 + 2)..0", "0..(1 + 2)"),
        ("5 .. 1", "1 .. 5"),
        ("5 // a\n .. // b\n 1", "1 // a\n .. // b\n 5"),
    ] {
        mends(&mut c, &modern, "R-WF-010", SWAP, before, after);
    }
    let consts = format!(
        "{MODERN}const HI = 5\nconst LO = 1\nx: u32\nfn main() {{ for i in @ {{ x += 1 }} }}\n"
    );
    for (before, after) in [
        ("HI..LO", "LO..HI"),
        ("HI..=LO", "LO..=HI"),
        ("(HI + 1)..LO", "LO..(HI + 1)"),
    ] {
        mends(&mut c, &consts, "R-WF-010", SWAP, before, after);
    }
    let legacy = "const HI = 5\nconst LO = 1\nu32 x\nprocedure main\n  for i = @ do x += 1 rof\n";
    for (before, after) in [
        ("5 to 1", "1 to 5"),
        ("HI to LO", "LO to HI"),
        ("LO + 6 to HI", "HI to LO + 6"),
    ] {
        mends(&mut c, legacy, "R-WF-010", SWAP, before, after);
    }
    let skip = "u32 x\nprocedure main\n  for i = 5 to 1 do skip rof\n";
    let fixed = take(&mut c, skip, SWAP);
    assert_eq!(fixed, skip.replace("5 to 1", "1 to 5"));
    assert_eq!(codes(&mut c, &fixed), Vec::<String>::new());
    c.close();
}

#[test]
fn empty_exclusive_ranges_become_inclusive() {
    let mut c = Client::start();
    c.initialize();
    let shape = format!("{MODERN}const N = 3\nx: u32\nfn main() {{ for i in @ {{ x += 1 }} }}\n");
    for (before, after) in [
        ("3..3", "3..=3"),
        ("N..N", "N..=N"),
        ("(3..3).rev()", "(3..=3).rev()"),
        ("N..(1 + 2)", "N..=(1 + 2)"),
        ("3 // a\n .. // b\n 3", "3 // a\n ..= // b\n 3"),
    ] {
        mends(&mut c, &shape, "R-WF-010", INCLUSIVE, before, after);
    }
    c.close();
}

#[test]
fn other_loop_bound_reports_offer_no_edit() {
    let mut c = Client::start();
    c.initialize();
    for (bounds, body, code) in [
        ("-1..5", "x += 1", "R-WF-010"),
        ("(0 - 1)..5", "x += 1", "R-WF-010"),
        ("(0..4).step_by(0)", "x += 1", "R-WF-017"),
        ("0..n", "n += 1", "R-WF-010"),
    ] {
        let text =
            format!("{MODERN}x: u32\nn: u32\nfn main() {{ for i in {bounds} {{ {body} }} }}\n");
        assert_eq!(codes(&mut c, &text), [code], "{text}");
        assert_eq!(offered(&mut c, &text), Vec::new(), "{text}");
    }
    c.close();
}

#[test]
fn fixes_leave_unrelated_errors_in_place() {
    let mut c = Client::start();
    c.initialize();
    let loops = format!(
        "{MODERN}x: u32\nfn main() {{ for i in 5..1 {{ for j in 3..3 {{ x += 1 }} }}; for k in 7..=2 {{ x += 1 }} }}\n"
    );
    assert_eq!(codes(&mut c, &loops), ["R-WF-010"; 3]);
    let mut found = offered(&mut c, &loops);
    found.sort();
    assert_eq!(
        found,
        [
            (INCLUSIVE.to_owned(), loops.replace("3..3", "3..=3")),
            (SWAP.to_owned(), loops.replace("5..1", "1..5")),
            (SWAP.to_owned(), loops.replace("7..=2", "2..=7")),
        ]
    );
    for (_, fixed) in &found {
        assert_eq!(codes(&mut c, fixed), ["R-WF-010"; 2], "{fixed}");
    }
    let mut text = loops;
    for title in [SWAP, INCLUSIVE, SWAP] {
        text = take(&mut c, &text, title);
    }
    assert_eq!(codes(&mut c, &text), Vec::<String>::new(), "{text}");
    let mixed = format!(
        "{MODERN}x: u32\ny: u32\nfn bump(v: &mut u32) {{ v += 1 }}\nfn read(v: &u32) {{ y += v }}\nfn main() {{ cant bump(&x); cant read(&mut x); for i in 5..1 {{ x += 1 }} }}\n"
    );
    assert_eq!(
        codes(&mut c, &mixed),
        ["R-CHG-009", "R-CHG-009", "R-WF-010"]
    );
    let mut found = offered(&mut c, &mixed);
    found.sort();
    assert_eq!(
        found,
        [
            (
                TO_SHARED.to_owned(),
                mixed.replace("read(&mut x)", "read(&x)")
            ),
            (TO_MUT.to_owned(), mixed.replace("bump(&x)", "bump(&mut x)")),
            (SWAP.to_owned(), mixed.replace("5..1", "1..5")),
        ]
    );
    let fixed = take(&mut c, &mixed, TO_MUT);
    assert_eq!(codes(&mut c, &fixed), ["R-CHG-009", "R-WF-010"]);
    let fixed = take(&mut c, &fixed, SWAP);
    assert_eq!(codes(&mut c, &fixed), ["R-CHG-009"]);
    let fixed = take(&mut c, &fixed, TO_SHARED);
    assert_eq!(codes(&mut c, &fixed), Vec::<String>::new(), "{fixed}");
    c.close();
}
