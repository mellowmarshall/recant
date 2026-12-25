#![doc = "Error, secret-tag, and borrow-restriction checks for indexed field match and retag."]

use crate::indexed_field_match_retag::{OFF, ON, body, refused, rejects, rejects_body};
use recant_ast::diag::Code;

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
