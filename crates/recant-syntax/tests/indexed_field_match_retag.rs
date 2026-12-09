#![doc = "`match`, `if let` and `retag` on indexed struct- and tuple-array fields."]
use recant_ast::diag::{Code, Diagnostic};
use recant_syntax::parse_checked;

const HEAD: &str = "edition \"2027\"
enum Mode { A, B }
enum Tagged { Off, On(u32) }
struct P { x: u32, y: u32 }
enum Nest { Off, Pair(P) }
struct Inner { x: u32, tagged: Tagged, mode: Mode }
struct Cfg { mode: Mode, inner: Inner, tagged: Tagged, nest: Nest, n: u32 }
struct Pt { x: u32, y: u32, w: u64, s: i32, b: bool, l: i64, c: u8 }
struct Sec { secret mode: Mode, secret tagged: Tagged, n: u32 }
cfgs: [Cfg; 4]
pts: [Pt; 4]
pairs: [(u32, Tagged); 4]
secs: [Sec; 4]
secret hidden: [Cfg; 4]
modes: [Mode; 4]
words: [u32; 4]
secret smodes: [Mode; 4]
secret sk: u32
i: u32
j: u32
out: u32
fn bump(v: &mut u32) { v += 1 }
fn bp(c: &mut P) { c.x += 1 }
fn step(c: &mut Cfg) { c.n += 1 }
fn whole(cs: &mut [Cfg; 4]) { cs[0].n += 1 }
";

const ON: &str = "Tagged::On(v) =>";
const OFF: &str = "Tagged::Off => {}";

fn accepted(text: &str) {
    let source = format!("{HEAD}{text}\n");
    parse_checked(&source).unwrap_or_else(|errors| panic!("{text}: {errors:?}"));
}

fn body(text: &str) {
    accepted(&format!("fn main() {{ {text} }}"));
}

fn refused(text: &str) -> Vec<Diagnostic> {
    let source = format!("{HEAD}{text}\n");
    let errors = parse_checked(&source).expect_err(text);
    for e in &errors {
        assert!(
            !e.message.contains('$') && !e.message.contains("__"),
            "{text}\n{e:?}"
        );
        assert!(e.span.start <= e.span.end && e.span.end <= source.len());
    }
    errors
}

fn rejects(text: &str, code: Code, says: &str) {
    let errors = refused(text);
    assert!(
        errors
            .iter()
            .any(|e| e.code == code && e.message.contains(says)),
        "{text}: {errors:?}"
    );
}

fn rejects_body(text: &str, code: Code, says: &str) {
    rejects(&format!("fn main() {{ {text} }}"), code, says);
}

fn in_with(text: &str) -> String {
    format!("with {{ let cs: [Cfg; 4] = cfgs }} do {{ {text} }}")
}

#[test]
fn scalar_fields_of_indexed_records_match() {
    for subject in [
        "pts[i].x",
        "pts[i + 1].x",
        "pts[0].y",
        "cfgs[i].inner.x",
        "cfgs[i].n",
        "pairs[i].0",
        "pts[i].w",
        "pts[i].c",
    ] {
        body(&format!(
            "match {subject} {{ 0 => {{ out += 1 }}, 1..=9 => {{ out += 2 }}, _ => {{ out += 3 }} }}"
        ));
    }
    body("match pts[i].s { -1 => { out += 1 }, _ => { out += 2 } }");
    body("match pts[i].l { -1 => { out += 1 }, _ => { out += 2 } }");
    body("match pts[i].b { true => { out += 1 }, false => { out += 2 } }");
    body("match pts[i].x { 0 => { pts[j].y += 1; cfgs[i].n += 1 }, _ => {} }");
    accepted(
        "fn f(ps: &[Pt; 4], k: &u32, o: &mut u32) { match ps[k].x { 0 => { o += 1 }, _ => { o += 2 } } }
fn g(ps: &mut [Pt; 4], k: &u32) { match ps[k].w { 0 => { ps[k].y += 1 }, _ => {} } }
fn main() { cant f(&pts, &i, &mut out); cant g(&mut pts, &i) }",
    );
    body(
        "with { let ps: [Pt; 4] = pts } do { match ps[i].x { 0 => { out += 1 }, _ => { out += 2 } } }",
    );
}

#[test]
fn scalar_field_matches_keep_the_array_read_guard() {
    let l2 = "writes an array or index read by its expression";
    for arm in [
        "i += 1",
        "pts[j].x += 1",
        "pts[i].x ^= 1",
        "cant whole_pts(&mut pts)",
    ] {
        rejects(
            &format!(
                "fn whole_pts(ps: &mut [Pt; 4]) {{ ps[0].x += 1 }}\nfn main() {{ match pts[i].x {{ 0 => {{ {arm} }}, _ => {{}} }} }}"
            ),
            Code::SelfUpdate,
            l2,
        );
    }
    rejects_body(
        "match pts[i].x { 0 => { out += 1 } }",
        Code::MatchPattern,
        "scalar match is not exhaustive",
    );
    rejects_body(
        "match hidden[i].n { 0 => { out += 1 }, _ => {} }",
        Code::SecretControl,
        "reads secret `hidden.n`",
    );
    rejects(
        "fn main() { match pts[sk].x { 0 => { out += 1 }, _ => {} } }",
        Code::SecretAddress,
        "reads secret `sk`",
    );
}

#[test]
fn enum_fields_of_indexed_records_match_and_if_let() {
    for text in [
        "match cfgs[i].mode { Mode::A => { out += 1 }, Mode::B => { out += 2 } }".to_string(),
        "if let Mode::B = cfgs[i].mode { out += 1 }".to_string(),
        "match cfgs[i].inner.mode { Mode::A => {}, _ => { out += 1 } }".to_string(),
        format!("match cfgs[i].tagged {{ {ON} {{ v += 1 }}, {OFF} }}"),
        format!("match cfgs[i + 1].tagged {{ {ON} {{ out += v }}, {OFF} }}"),
        "if let Tagged::On(v) = cfgs[i].tagged { v += 1 }".to_string(),
        "if let Tagged::On(v) = cfgs[i].tagged { cant bump(&mut v) }".to_string(),
        format!("match cfgs[i].inner.tagged {{ {ON} {{ v += 1 }}, {OFF} }}"),
        "if let Tagged::On(v) = cfgs[0].inner.tagged { out += v }".to_string(),
        format!("match pairs[i].1 {{ {ON} {{ v += 1 }}, {OFF} }}"),
        "if let Tagged::On(v) = pairs[i].1 { out += v }".to_string(),
        "match cfgs[i].nest { Nest::Pair(p) => { call bp(&mut p) }, Nest::Off => {} }".to_string(),
        "match cfgs[i].tagged { Tagged::On(v) if v > 3 => { out += v }, _ => {} }".to_string(),
        format!(
            "match cfgs[i].tagged {{ {ON} {{ pts[i].x += v; modes[j] <=> modes[i] }}, {OFF} }}"
        ),
    ] {
        body(&text);
    }
    accepted(
        "fn shared(cs: &[Cfg; 4], k: &u32, o: &mut u32) {
  match cs[k].tagged { Tagged::On(v) => { o += v }, Tagged::Off => {} }
  if let Mode::B = cs[k].mode { o += 1 }
  if let Tagged::On(v) = cs[k].inner.tagged { o += v }
  match cs[k].nest { Nest::Pair(p) => { o += p.x }, Nest::Off => {} }
}
fn exclusive(cs: &mut [Cfg; 4], k: &u32) {
  match cs[k].tagged { Tagged::On(v) => { v += 1 }, Tagged::Off => {} }
  if let Tagged::On(v) = cs[k].inner.tagged { cant bump(&mut v) }
  match cs[k].nest { Nest::Pair(p) => { call bp(&mut p) }, Nest::Off => {} }
}
fn main() { cant shared(&cfgs, &i, &mut out); cant exclusive(&mut cfgs, &i) }",
    );
}

#[test]
fn enum_field_matches_reject_missing_arms_and_non_enums() {
    rejects_body(
        "match cfgs[i].mode { Mode::A => { out += 1 } }",
        Code::MatchPattern,
        "match is missing variants B",
    );
    rejects_body(
        "match cfgs[i].tagged { Tagged::Off => {} }",
        Code::MatchPattern,
        "match is missing variants On",
    );
    for arms in ["_ => {}", "Mode::A => {}, Mode::B => {}"] {
        rejects_body(
            &format!("match cfgs[i].inner {{ {arms} }}"),
            Code::MatchPattern,
            "match requires an enum element",
        );
    }
    rejects_body(
        "if let Mode::A = cfgs[i].inner { out += 1 }",
        Code::MatchPattern,
        "match requires an enum element",
    );
    rejects_body(
        "match cfgs[i].nope { Mode::A => {}, Mode::B => {} }",
        Code::MatchPattern,
        "match requires an enum element",
    );
    rejects_body(
        "match modes[i].mode { Mode::A => {}, Mode::B => {} }",
        Code::MatchPattern,
        "match requires an enum element",
    );
    rejects(
        "fn main() { match words[i].mode { Mode::A => {}, Mode::B => {} } }",
        Code::MatchPattern,
        "match requires a field of a record array",
    );
    rejects(
        "fn main() { retag words[i].mode : Mode::A -> Mode::B }",
        Code::MatchPattern,
        "retag requires a field of a record array",
    );
}

#[test]
fn secret_tags_report_the_full_source_path() {
    for (text, shown) in [
        (
            "match secs[i].mode { Mode::A => { out += 1 }, Mode::B => {} }",
            "secs.mode.tag",
        ),
        (
            "if let Tagged::On(v) = secs[i].tagged { out += 1 }",
            "secs.tagged.tag",
        ),
        (
            "match hidden[i].mode { Mode::A => {}, Mode::B => {} }",
            "hidden.mode.tag",
        ),
        (
            "match hidden[i].inner.tagged { Tagged::On(v) => {}, Tagged::Off => {} }",
            "hidden.inner.tagged.tag",
        ),
        ("retag secs[i].mode : Mode::A -> Mode::B", "secs.mode.tag"),
        (
            "retag secs[i].tagged : Tagged::Off -> Tagged::On",
            "secs.tagged.tag",
        ),
        (
            "retag hidden[i].inner.mode : Mode::A -> Mode::B",
            "hidden.inner.mode.tag",
        ),
    ] {
        let errors = refused(&format!("fn main() {{ {text} }}"));
        assert!(
            errors.iter().any(|e| e.code == Code::SecretControl
                && e.message.contains(&format!("reads secret `{shown}`"))),
            "{text}: {errors:?}"
        );
    }
    rejects(
        "fn f(secret cs: &[Cfg; 4], k: &u32, o: &mut u32) { match cs[k].mode { Mode::A => { o += 1 }, Mode::B => {} } }\nfn main() { cant f(&hidden, &i, &mut out) }",
        Code::SecretControl,
        "reads secret `cs.mode.tag`",
    );
    rejects(
        "fn f(secret cs: &mut [Cfg; 4], k: &u32) { retag cs[k].inner.mode : Mode::A -> Mode::B }\nfn main() { cant f(&mut hidden, &i) }",
        Code::SecretControl,
        "reads secret `cs.inner.mode.tag`",
    );
    rejects(
        "fn main() { match cfgs[sk].mode { Mode::A => { out += 1 }, Mode::B => {} } }",
        Code::SecretControl,
        "reads secret `sk`",
    );
    body("match secs[i].n { 0 => { out += 1 }, _ => {} }");
}

#[test]
fn shared_borrows_refuse_payload_writes_and_retag() {
    let says = "cannot write a pattern payload through a shared array borrow";
    for inner in [
        "match cs[k].tagged { Tagged::On(v) => { v += 1 }, Tagged::Off => {} }",
        "if let Tagged::On(v) = cs[k].tagged { v ^= 0 }",
        "if let Tagged::On(v) = cs[k].tagged { cant bump(&mut v) }",
        "match cs[k].inner.tagged { Tagged::On(v) => { v -= 1 }, Tagged::Off => {} }",
        "match cs[k].nest { Nest::Pair(p) => { call bp(&mut p) }, Nest::Off => {} }",
        "if let Nest::Pair(p) = cs[k].nest { p.y += 1 }",
        "retag cs[k].tagged : Tagged::Off -> Tagged::On",
        "retag cs[k].mode : Mode::A -> Mode::B",
        "retag cs[k].inner.tagged : Tagged::Off -> Tagged::On",
    ] {
        rejects(
            &format!(
                "fn f(cs: &[Cfg; 4], k: &u32) {{ {inner} }}\nfn main() {{ cant f(&cfgs, &i) }}"
            ),
            Code::BorrowMutation,
            says,
        );
    }
    rejects(
        "fn f(ps: &[(u32, Tagged); 4], k: &u32) { retag ps[k].1 : Tagged::Off -> Tagged::On }\nfn main() { cant f(&pairs, &i) }",
        Code::BorrowMutation,
        says,
    );
}

#[test]
fn enum_field_arms_keep_the_index_and_matched_array() {
    for arm in ["i += 1", "i ^= j", "cant bump(&mut i)"] {
        rejects_body(
            &format!("match cfgs[i].tagged {{ {ON} {{ {arm} }}, {OFF} }}"),
            Code::SelfUpdate,
            "a pattern branch must not change its array index",
        );
        rejects_body(
            &format!("if let Mode::B = cfgs[i].mode {{ {arm} }}"),
            Code::SelfUpdate,
            "a pattern branch must not change its array index",
        );
    }
    for arm in [
        "match cfgs[j].tagged { Tagged::On(w) => { out += w }, Tagged::Off => {} }",
        "call step(&mut cfgs[i])",
        "cant whole(&mut cfgs)",
        "cfgs[i].n += v",
        "cfgs[j].inner.x += v",
        "out += cfgs[j].n",
        "retag cfgs[j].mode : Mode::A -> Mode::B",
        "cfgs[i] <=> cfgs[j]",
    ] {
        rejects_body(
            &format!("match cfgs[i].tagged {{ {ON} {{ {arm} }}, {OFF} }}"),
            Code::BorrowConflict,
            "a pattern branch must not access the matched array",
        );
    }
    rejects_body(
        "match pairs[i].1 { Tagged::On(v) => { pairs[j].0 += v }, Tagged::Off => {} }",
        Code::BorrowConflict,
        "a pattern branch must not access the matched array",
    );
    rejects_body(
        "match cfgs[i].mode { Mode::A => { retag cfgs[i].mode : Mode::A -> Mode::B }, Mode::B => {} }",
        Code::BorrowConflict,
        "a pattern branch must not access the matched array",
    );
}

#[test]
fn with_locals_allow_reads_and_refuse_writes() {
    for text in [
        format!("match cs[i].tagged {{ {ON} {{ out += v }}, {OFF} }}"),
        "if let Tagged::On(v) = cs[i].tagged { out += v }".to_string(),
        "if let Mode::B = cs[i].mode { out += 1 }".to_string(),
        "match cs[i].inner.tagged { Tagged::On(v) => { out += v }, Tagged::Off => { out += 1 } }"
            .to_string(),
        "match cs[i].nest { Nest::Pair(p) => { out += p.x }, Nest::Off => {} }".to_string(),
        "match cs[i].n { 0 => { out += 1 }, _ => { out += 2 } }".to_string(),
    ] {
        body(&in_with(&text));
    }
    body(
        "with { let ps: [(u32, Tagged); 4] = pairs } do { match ps[i].1 { Tagged::On(v) => { out += v }, Tagged::Off => {} }; match ps[i].0 { 0 => { out += 1 }, _ => {} } }",
    );
    for (text, place) in [
        (
            format!("match cs[i].tagged {{ {ON} {{ v += 1 }}, {OFF} }}"),
            "cs.tagged.p0",
        ),
        (
            "if let Tagged::On(v) = cs[i].tagged { cant bump(&mut v) }".to_string(),
            "cs.tagged.p0",
        ),
        (
            "if let Tagged::On(v) = cs[i].tagged { v ^= 0 }".to_string(),
            "cs.tagged.p0",
        ),
        (
            "match cs[i].nest { Nest::Pair(p) => { call bp(&mut p) }, Nest::Off => {} }"
                .to_string(),
            "cs.nest.p0",
        ),
        (
            "match cs[i].inner.tagged { Tagged::On(v) => { v += 1 }, Tagged::Off => {} }"
                .to_string(),
            "cs.inner.tagged.p0",
        ),
        (
            "retag cs[i].tagged : Tagged::Off -> Tagged::On".to_string(),
            "cs.tagged.tag",
        ),
        (
            "retag cs[i].mode : Mode::A -> Mode::B".to_string(),
            "cs.mode.tag",
        ),
        (
            "retag cs[i].inner.tagged : Tagged::Off -> Tagged::On".to_string(),
            "cs.inner.tagged.tag",
        ),
    ] {
        let errors = refused(&format!("fn main() {{ {} }}", in_with(&text)));
        assert!(
            errors.iter().any(|e| e.code == Code::WithUncompute
                && e.message.contains(&format!("writes local `{place}`"))),
            "{text}: {errors:?}"
        );
    }
}

#[test]
fn enum_fields_of_indexed_records_retag() {
    for text in [
        "retag cfgs[i].tagged : Tagged::Off -> Tagged::On",
        "retag cfgs[i].tagged : Tagged::On -> Tagged::Off",
        "retag cfgs[i].mode : Mode::A -> Mode::B",
        "retag cfgs[i + 1].inner.tagged : Tagged::Off -> Tagged::On",
        "retag cfgs[0].inner.mode : Mode::B -> Mode::A",
        "retag pairs[i].1 : Tagged::Off -> Tagged::On",
        "retag cfgs[i].nest : Nest::Off -> Nest::Pair",
        "retag cfgs[i].tagged : Tagged::Off -> Tagged::On; if let Tagged::On(v) = cfgs[i].tagged { v += 1 }",
        "with { retag cfgs[i].mode : Mode::A -> Mode::B } do { out += 1 }",
    ] {
        body(text);
    }
    accepted(
        "fn f(cs: &mut [Cfg; 4], ps: &mut [(u32, Tagged); 4], k: &u32) {
  retag cs[k].tagged : Tagged::Off -> Tagged::On
  retag cs[k].inner.mode : Mode::A -> Mode::B
  retag ps[k].1 : Tagged::Off -> Tagged::On
}
fn main() { cant f(&mut cfgs, &mut pairs, &i) }",
    );
    for (text, says) in [
        (
            "retag pts[i].x : Mode::A -> Mode::B",
            "retag requires an enum element",
        ),
        (
            "retag pairs[i].0 : Mode::A -> Mode::B",
            "retag requires an enum element",
        ),
        (
            "retag cfgs[i].n : Mode::A -> Mode::B",
            "retag requires an enum element",
        ),
        (
            "retag cfgs[i].inner : Mode::A -> Mode::B",
            "retag requires an enum variable",
        ),
        (
            "retag cfgs[i].mode : Mode::A -> Mode::A",
            "retag requires two different variants",
        ),
    ] {
        rejects_body(text, Code::MatchPattern, says);
    }
    rejects_body(
        "retag cfgs[i].mode : Tagged::Off -> Tagged::On",
        Code::UnknownField,
        "unknown variant Off of enum Tagged",
    );
    rejects_body(
        "retag cfgs[i].nope : Mode::A -> Mode::B",
        Code::MatchPattern,
        "retag requires an enum element",
    );
    rejects(
        "fn main() { retag cfgs[sk].mode : Mode::A -> Mode::B }",
        Code::SecretControl,
        "reads secret `sk`",
    );
    rejects_body(
        "with { retag cfgs[i].mode : Mode::A -> Mode::B } do { i += 1 }",
        Code::WithUncompute,
        "`i`",
    );
}

#[test]
fn whole_elements_and_plain_places_still_work() {
    body("match modes[i] { Mode::A => { out += 1 }, Mode::B => {} }");
    body("retag modes[i] : Mode::A -> Mode::B");
    body("if let Mode::B = modes[i] { out += 1 }");
    rejects_body(
        "match cfgs[i] { Mode::A => {}, Mode::B => {} }",
        Code::MatchPattern,
        "match requires an enum element",
    );
    rejects(
        "fn main() { retag smodes[i] : Mode::A -> Mode::B }",
        Code::SecretControl,
        "reads secret `smodes.tag`",
    );
}
