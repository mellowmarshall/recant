#![doc = "Runtime match arm guards: acceptance, coverage and static reversibility checks."]
use recant_ast::diag::Code;
use recant_syntax::parse_checked;

const DECLS: &str = "edition \"2027\"\nenum Mode { Idle, Add(u32), Rect { w: u32, h: u32 }, Stop }\nmode: Mode\nmodes: [Mode; 2]\ncodes: [u8; 2]\ntab: [u32; 4]\ni: u32\nx: u32\na: u32\nb: u32\nflag: bool\nsecret key: u32\nk: u32\nout: u32\n";

fn program(body: &str) -> String {
    format!("{DECLS}fn main() {{ {body} }}\n")
}

fn accepts(body: &str) -> Vec<String> {
    let source = program(body);
    let program = parse_checked(&source).unwrap_or_else(|errors| panic!("{body}\n{errors:?}"));
    program.vars.iter().map(|v| v.text.clone()).collect()
}

fn refuses(body: &str, code: Code, message: &str) {
    let errors = parse_checked(&program(body)).expect_err(body);
    assert!(
        errors
            .iter()
            .any(|e| e.code == code && e.message.contains(message)),
        "{body}\n{errors:?}"
    );
}

#[test]
fn enum_place_arms_take_guards_on_every_pattern_form() {
    for body in [
        "match mode { Mode::Idle if flag => { out += 1 }, _ => {} }",
        "match mode { Mode::Idle | Mode::Stop if flag => { out += 1 }, _ => {} }",
        "match mode { Mode::Add(v) if v > 10 => { out += v }, _ => {} }",
        "match mode { Mode::Rect { w, h } if w == h => { out += w }, _ => {} }",
        "match mode { Mode::Rect { w, .. } if w + k > 8 => { out += w }, _ => {} }",
        "match mode { _ if flag => { out += 1 }, _ => {} }",
        "match mode { Mode::Add(v) if v > 10 => { out += 2 }, Mode::Add(v) if v > 0 => { out += 1 }, Mode::Add(v) => { out += v }, Mode::Idle => {}, Mode::Rect { .. } => {}, Mode::Stop => {} }",
        "match mode { Mode::Idle if flag => {}, Mode::Idle if k > 0 => {}, Mode::Idle => {}, _ if flag => {}, _ => {} }",
        "match mode { Mode::Add(v) if (v > 3) && !flag => { out += 1 }, _ => {} }",
        "match mode { Mode::Add(v) if k != 0 => { out += v }, _ => {} }",
    ] {
        let vars = accepts(body);
        assert!(
            !vars.iter().any(|v| v.starts_with("$match_guard")),
            "{body}: {vars:?}"
        );
    }
}

#[test]
fn guards_read_arrays_through_one_staged_word() {
    for body in [
        "match mode { Mode::Add(v) if tab[v] > 10 => { out += 1 }, _ => {} }",
        "match mode { Mode::Rect { w, h } if tab[w] == h => { out += 1 }, Mode::Add(v) if v > 3 => { out += 2 }, _ => {} }",
        "match mode { _ if tab[i] != 0 => { out += 1 }, _ => {} }",
        "match modes[i] { Mode::Add(v) if tab[v] > 10 => { out += 1 }, Mode::Add(v) if v > 3 => { out += 2 }, _ => {} }",
        "match x { 0..8 if tab[x] > 0 => { out += 1 }, 0..8 if k > 0 => { out += 2 }, _ => {} }",
        "match codes[i] { 0..=15 if tab[k] == 1 => { out += 1 }, _ => {} }",
        "match a + b { 0..=10 if tab[a] == 7 => { out += 1 }, _ => { out += 2 } }",
    ] {
        let vars = accepts(body);
        assert!(
            vars.iter().any(|v| v.starts_with("$match_guard")),
            "{body}: {vars:?}"
        );
    }
}

#[test]
fn indexed_scalar_range_and_expression_matches_take_guards() {
    for body in [
        "match modes[i] { Mode::Add(v) if v > 10 => { out += 1 }, Mode::Add(v) => { out += v }, Mode::Idle => {}, Mode::Rect { .. } => {}, Mode::Stop => {} }",
        "match modes[i] { Mode::Idle | Mode::Stop if flag => { out += 1 }, _ if k > 0 => {}, _ => {} }",
        "match codes[i] { 0..=15 if flag => { out += 1 }, 1 | 3 | 5 if k > 0 => { out += 2 }, _ => {} }",
        "match x { 0..=15 if flag => { out += 1 }, 0..8 if k > 0 => { out += 2 }, 1 | 3 | 5 if flag => { out += 3 }, _ if flag => { out += 4 }, _ => {} }",
        "match x { 0..=15 if flag => {}, 3 => {}, 0..=2 => {}, 4..=u32::MAX => {} }",
        "match x { 7 if flag => {}, 7 if k > 0 => {}, 0..=u32::MAX => {} }",
        "match flag { 1 if k > 0 => { out += 1 }, 0 => {}, 1 => {} }",
        "match a + b { 0..=10 if k != 0 => { out += 1 }, 0..=10 if flag => { out += 2 }, _ => { out += 3 } }",
        "match tab[i] + a { 0..=10 if k != 0 => { out += 1 }, _ if flag => { out += 2 }, _ => {} }",
        "match (x >> 2) & 3 { 0 | 1 if flag => { out += 1 }, 0..=u32::MAX => {} }",
    ] {
        accepts(body);
    }
}

#[test]
fn guarded_arms_cover_nothing() {
    for (body, message) in [
        (
            "match mode { _ if flag => { out += 1 } }",
            "match is missing variants Idle, Add, Rect, Stop",
        ),
        (
            "match mode { Mode::Idle if flag => {}, Mode::Add(_) => {}, Mode::Rect { .. } => {}, Mode::Stop => {} }",
            "match is missing variants Idle",
        ),
        (
            "match mode { Mode::Idle | Mode::Stop if flag => {}, Mode::Add(_) => {}, Mode::Rect { .. } => {} }",
            "match is missing variants Idle, Stop",
        ),
        (
            "match mode { Mode::Idle => {}, Mode::Idle if flag => {}, _ => {} }",
            "variant Idle is matched twice",
        ),
        (
            "match mode { _ => {}, Mode::Idle if flag => {} }",
            "an arm after a wildcard is unreachable",
        ),
        (
            "match mode { _ => {}, _ if flag => {} }",
            "an arm after a wildcard is unreachable",
        ),
        (
            "match modes[i] { Mode::Add(v) if v > 0 => {}, Mode::Idle => {}, Mode::Stop => {} }",
            "match is missing variants Add, Rect",
        ),
        (
            "match x { 0..=u32::MAX if flag => {} }",
            "scalar match is not exhaustive",
        ),
        (
            "match x { _ if flag => {} }",
            "scalar match is not exhaustive",
        ),
        (
            "match x { 0..=15 => {}, 3 if flag => {}, _ => {} }",
            "scalar match patterns overlap",
        ),
        (
            "match x { 0..=15 if flag => {}, 3 => {}, 0..=15 => {}, _ => {} }",
            "scalar match patterns overlap",
        ),
        (
            "match x { _ => {}, 3 if flag => {} }",
            "an arm after a wildcard is unreachable",
        ),
        (
            "match a + b { 0..=10 if flag => {}, 11..=u32::MAX => {} }",
            "scalar match is not exhaustive",
        ),
    ] {
        refuses(body, Code::MatchPattern, message);
    }
}

#[test]
fn guard_reads_are_preserved_by_the_arm_and_by_later_arms() {
    for body in [
        "match mode { Mode::Add(v) if v > 10 => { v += 1 }, _ => {} }",
        "match mode { Mode::Rect { w, h } if w == h => { h += 1 }, _ => {} }",
        "match mode { Mode::Add(v) if k > 10 => { out += 1 }, Mode::Add(v) => { k += 1 }, _ => {} }",
        "match mode { Mode::Add(v) if k > 10 => { out += 1 }, _ => { k += 1 } }",
        "match mode { Mode::Idle if flag => { flag ^= 1 }, _ => {} }",
        "match mode { _ if flag => { out += 1 }, _ => { flag ^= 1 } }",
        "match mode { Mode::Add(v) if tab[i] > 10 => { tab[i] += 1 }, _ => {} }",
        "match mode { Mode::Add(v) if tab[i] > 10 => { out += 1 }, _ => { i += 1 } }",
        "match mode { Mode::Add(v) if tab[v] > 10 => { v += 1 }, _ => {} }",
        "match mode { Mode::Add(v) if tab[v] > 10 => { out += 1 }, _ => { tab[0] += 1 } }",
        "match modes[i] { Mode::Add(v) if v > 10 => { v += 1 }, _ => {} }",
        "match modes[i] { Mode::Add(v) if k > 10 => { out += 1 }, _ => { k += 1 } }",
        "match modes[i] { Mode::Add(v) if tab[v] > 10 => { out += 1 }, _ => { tab[1] += 1 } }",
        "match x { 0..=15 if flag => { flag ^= 1 }, _ => {} }",
        "match x { 0..=15 if flag => {}, _ => { flag ^= 1 } }",
        "match x { 0..=15 if k > 0 => {}, 0..=15 => { k += 1 }, _ => {} }",
        "match x { 0..=15 if flag => { x += 1 }, _ => {} }",
        "match codes[i] { 0..=15 if k > 0 => { k += 1 }, _ => {} }",
        "match a + b { 0..=10 if flag => { out += 1 }, _ => { flag ^= 1 } }",
        "match a + b { 0..=10 if k != 0 => { a += 1 }, _ => {} }",
        "match a + b { 0..=10 if tab[i] == 1 => { out += 1 }, _ => { tab[i] += 1 } }",
    ] {
        refuses(body, Code::IfConditionWrite, "");
    }
    for (body, code) in [
        (
            "match modes[i] { Mode::Add(v) if k > 10 => { i += 1 }, _ => {} }",
            Code::SelfUpdate,
        ),
        (
            "match modes[i] { Mode::Add(v) if v > 10 => { modes[0] <=> modes[1] }, _ => {} }",
            Code::BorrowConflict,
        ),
    ] {
        refuses(body, code, "");
    }
    let shared = format!(
        "{DECLS}fn peek(items: &[Mode; 2]) {{ match items[i] {{ Mode::Add(v) if k > 0 => {{ v += 1 }}, _ => {{}} }} }}\nfn main() {{ cant peek(&modes) }}\n"
    );
    let errors = parse_checked(&shared).expect_err(&shared);
    assert!(
        errors.iter().any(|e| e.code == Code::BorrowMutation),
        "{errors:?}"
    );
}

#[test]
fn guards_follow_the_condition_type_and_secrecy_rules() {
    for body in [
        "match mode { Mode::Add(v) if key > 10 => { out += 1 }, _ => {} }",
        "match modes[i] { Mode::Add(v) if key == v => { out += 1 }, _ => {} }",
        "match x { 0..=15 if key == 1 => {}, _ => {} }",
        "match a + b { _ if key != 0 => {}, _ => {} }",
    ] {
        refuses(
            body,
            Code::SecretControl,
            "the guard of this match arm reads secret `key`",
        );
    }
    for body in [
        "match x { 0..=10 if out => {}, _ => {} }",
        "match mode { Mode::Add(v) if v => {}, _ => {} }",
    ] {
        refuses(body, Code::TypeMismatch, "condition cannot have type `u32`");
    }
    refuses(
        "match mode { Mode::Add(v) | Mode::Idle if flag => {}, _ => {} }",
        Code::MatchPattern,
        "OR-patterns cannot bind payload variables",
    );
    refuses(
        "match mode { Mode::Add(v) if w > 0 => {}, _ => {} }",
        Code::Undeclared,
        "",
    );
    refuses(
        "match mode { Mode::Add(v) if v > 0 => {}, Mode::Idle if v > 0 => {}, _ => {} }",
        Code::Undeclared,
        "",
    );
}

#[test]
fn guard_syntax_needs_an_expression_and_edition_2027() {
    for body in [
        "match mode { Mode::Add(v) if => {}, _ => {} }",
        "match mode { Mode::Add(v) if v > 0 {}, _ => {} }",
        "match x { if flag => {}, _ => {} }",
    ] {
        refuses(body, Code::Syntax, "");
    }
    let legacy = |arm: &str| {
        format!("enum E {{ Value(u32) }}\nenum E e\nprocedure main match e {{ {arm} }}")
    };
    parse_checked(&legacy("E::Value(x) => { x += 1 }")).unwrap();
    let errors = parse_checked(&legacy("E::Value(x) if x < 3 => { skip }")).unwrap_err();
    assert!(
        errors
            .iter()
            .any(|e| e.code == Code::Syntax && e.message.contains("found `if`")),
        "{errors:?}"
    );
}
