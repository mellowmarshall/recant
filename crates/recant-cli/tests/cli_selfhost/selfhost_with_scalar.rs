use crate::cgen_helpers::width;
use crate::selfhost_cgen::{accept_all, refuse_all};
use crate::selfhost_consts::rust_run;
use crate::selfhost_emit::{emitted, exec, native};
use crate::selfhost_params::refused_at;
use crate::support::{Temp, csv, recant};
use recant_cli::exit::Exit;
use std::fmt::Write;

const E: &str = "edition \"2027\"\n";
const VARS: &str = "i: u32\nv0: u32\nv1: u32\nout: u32\n";

fn mir_nvars(path: &std::path::Path) -> usize {
    let r = recant(&["mir".as_ref(), path.as_os_str()]);
    assert_eq!(r.code, Exit::Ok, "{}", r.err);
    let first = r.out.lines().next().expect("vars line");
    assert!(first.starts_with("vars "), "{first}");
    first.split_whitespace().count() - 1
}

fn c_nvars(c: &str) -> usize {
    let line = c
        .lines()
        .find(|l| l.starts_with("#define RC_NVARS "))
        .expect("RC_NVARS");
    line.strip_prefix("#define RC_NVARS ((size_t)")
        .expect("RC_NVARS format")
        .strip_suffix(')')
        .expect("RC_NVARS end")
        .parse()
        .expect("nvars usize")
}

fn run_parity(src: &str, stores: &[&[u32]]) {
    let f = Temp::with("with_scalar.rc", src);
    let chk = recant(&["check".as_ref(), f.path().as_os_str()]);
    assert_eq!(chk.code, Exit::Ok, "{src}\n{}", chk.err);
    let want_nvars = mir_nvars(f.path());
    let part = emitted(f.path()).unwrap_or_else(|| panic!("stage 1 refused:\n{src}"));
    assert_eq!(c_nvars(&part), want_nvars, "RC_NVARS mismatch:\n{src}");
    assert_eq!(width(&part), want_nvars, "memory mismatch:\n{src}");
    let n = native(&part);
    let path = f.path().to_str().expect("path");
    for ws in stores {
        let mut s = ws.to_vec();
        s.resize(want_nvars, 0);
        let c = csv(&s);
        let got = exec(n.bin.path(), &["--store", &c]);
        let want = rust_run(path, &c, false);
        assert_eq!(got, (Some(0), want.clone()), "{src}\nstore={c}");
        let end = want.replace("] m [", ",").replace(['[', ']', ' '], "");
        let back = exec(n.bin.path(), &["--backward", "--store", &end]);
        let want_back = rust_run(path, &end, true);
        assert_eq!(back, (Some(0), want_back), "{src}\nend={end}");
    }
}

fn nested_with(stmt: &str, count: usize, mark_outer: bool) -> String {
    let mut body = String::with_capacity(count * (stmt.len() + 7));
    for _ in 0..count {
        body.push_str("      ");
        body.push_str(stmt);
        body.push('\n');
    }
    let at = if mark_outer { "@" } else { "" };
    format!(
        "{E}{VARS}fn main() {{\n  {at}with {{\n    with {{\n{body}    }} do {{\n      v1 += v0\n    }}\n  }} do {{\n    out += v1\n  }}\n}}\n"
    )
}

fn single_with(stmt: &str, count: usize, mark: bool) -> String {
    let mut body = String::with_capacity(count * (stmt.len() + 5));
    for _ in 0..count {
        body.push_str("    ");
        body.push_str(stmt);
        body.push('\n');
    }
    let at = if mark { "@" } else { "" };
    format!("{E}{VARS}fn main() {{\n  {at}with {{\n{body}  }} do {{\n    out += v0\n  }}\n}}\n")
}

fn wide_lets_with(count: usize, mark: bool) -> String {
    let mut body = String::with_capacity(count * 24);
    for k in 0..count {
        let _ = writeln!(body, "    let t{k}: u64 = w");
    }
    let at = if mark { "@" } else { "" };
    format!("{E}w: u64\nfn main() {{\n  {at}with {{\n{body}  }} do {{\n    skip\n  }}\n}}\n")
}

fn strided_tail(after: usize, mark: bool) -> String {
    let mut tail = String::with_capacity(after * 12);
    for _ in 0..after {
        tail.push_str("    v0 += 1\n");
    }
    let at = if mark { "@" } else { "" };
    format!(
        "{E}{VARS}fn main() {{\n  {at}with {{\n    for h in (0..400).step_by(2) {{ v0 += 1 }}\n{tail}  }} do {{\n    out += v0\n  }}\n}}\n"
    )
}

fn strided_inner_with(count: usize, mark: bool) -> String {
    let mut body = String::with_capacity(count * 16);
    for _ in 0..count {
        body.push_str("        v0 += 1\n");
    }
    let at = if mark { "@" } else { "" };
    format!(
        "{E}{VARS}fn main() {{\n  {at}with {{\n    for h in (0..32).step_by(2) {{\n      with {{\n{body}      }} do {{\n        v1 += v0\n      }}\n    }}\n  }} do {{\n    out += v1\n  }}\n}}\n"
    )
}

#[test]
#[ignore = "audit: periodic selfhost parity matrix"]
fn stage1_refuses_if_cond_write_in_uncounted_for_inside_with_setup() {
    let cases: Vec<String> = [
        "with { for h in 0..i { if v0 == 1 { v0 += 1 @} } } do { out += v0 }",
        "with { for h in 0..=i { if v0 == 1 { v0 += 1 @} } } do { out += v0 }",
        "with { for h in (0..i).rev() { if v0 == 1 { v0 += 1 @} } } do { out += v0 }",
        "with { for h in (0..i).step_by(2) { if v0 == 1 { v0 += 1 @} } } do { out += v0 }",
        "with { for h in (0..i).step_by(1) { if v0 == 1 { v0 += 1 @} } } do { out += v0 }",
        "with { for h in (0..3).rev() { if v0 == 1 { v0 += 1 @} } } do { out += v0 }",
        "with { for h in 0..i { for k in 0..2 { if v0 == 1 { v0 += 1 @} } } } do { out += v0 }",
    ]
    .iter()
    .map(|body| format!("{E}{VARS}fn main() {{\n  {body}\n}}\n"))
    .collect();
    refuse_all(&cases);
}

#[test]
#[ignore = "audit: periodic selfhost parity matrix"]
fn stage1_accepts_valid_for_neighbors_in_with_setup_with_run_parity() {
    let const_for = format!(
        "{E}{VARS}fn main() {{\n  with {{ for h in 0..3 {{ if v0 == 1 {{ v0 += 1 }} }} }} do {{ out += v0 }}\n}}\n"
    );
    run_parity(&const_for, &[&[0, 1, 0, 0], &[0, 0, 0, 0], &[0, 2, 0, 5]]);

    let inner_with_acc = format!(
        "{E}{VARS}fn main() {{\n  with {{ for h in 0..i {{ with {{ if v0 == 1 {{ v0 += 1 }} }} do {{ v1 += v0 }} }} }} do {{ out += v1 }}\n}}\n"
    );
    run_parity(
        &inner_with_acc,
        &[&[0, 1, 0, 0], &[3, 1, 0, 0], &[3, 2, 0, 4]],
    );

    let inner_with_skip = format!(
        "{E}{VARS}fn main() {{\n  with {{ for h in 0..i {{ with {{ if v0 == 1 {{ v0 += 1 }} }} do {{ skip }} }} }} do {{ out += v0 }}\n}}\n"
    );
    run_parity(&inner_with_skip, &[&[2, 1, 0, 0], &[2, 0, 0, 0]]);

    let no_cond_write = format!(
        "{E}{VARS}fn main() {{\n  with {{ for h in 0..i {{ if v0 == 1 {{ v1 += 1 }} }} }} do {{ out += v1 }}\n}}\n"
    );
    run_parity(
        &no_cond_write,
        &[&[0, 1, 0, 0], &[4, 1, 0, 0], &[4, 0, 0, 3]],
    );

    let empty_strided = format!(
        "{E}{VARS}fn main() {{\n  with {{ for h in (5..2).step_by(2) {{ if v0 == 1 {{ v0 += 1 }} }} }} do {{ out += v0 }}\n}}\n"
    );
    run_parity(&empty_strided, &[&[0, 1, 0, 0], &[0, 0, 0, 0]]);

    let strided_for_100 = format!(
        "{E}{VARS}fn main() {{\n  with {{ for h in (0..100).step_by(2) {{ if v0 == h {{ v0 += 2 }} }} }} do {{ out += v0 }}\n}}\n"
    );
    run_parity(
        &strided_for_100,
        &[&[0, 0, 0, 0], &[0, 70, 0, 0], &[0, 1, 0, 5]],
    );

    let step_rev = format!(
        "{E}{VARS}fn main() {{\n  with {{ for h in (1..10).step_by(3).rev() {{ if v0 == h {{ v0 += 1 }} }} }} do {{ out += v0 }}\n}}\n"
    );
    run_parity(&step_rev, &[&[0, 7, 0, 0], &[0, 4, 0, 0], &[0, 1, 0, 3]]);

    let rev_step = format!(
        "{E}{VARS}fn main() {{\n  with {{ for h in (1..10).rev().step_by(3) {{ if v0 == h {{ v0 += 1 }} }} }} do {{ out += v0 }}\n}}\n"
    );
    run_parity(&rev_step, &[&[0, 9, 0, 0], &[0, 6, 0, 0], &[0, 3, 0, 2]]);

    let sparse_strided = format!(
        "{E}{VARS}fn main() {{\n  with {{ for h in (0..10000).step_by(5000) {{ if v0 == h {{ v0 += 5000 }} }} }} do {{ out += v0 }}\n}}\n"
    );
    run_parity(
        &sparse_strided,
        &[&[0, 0, 0, 0], &[0, 5000, 0, 0], &[0, 1, 0, 2]],
    );
}

#[test]
#[ignore = "audit: periodic selfhost parity matrix"]
fn stage1_refuses_match_writing_subject_in_with_setup_and_accepts_guard_controls() {
    refuse_all(&[
        format!(
            "{E}{VARS}fn main() {{\n  with {{ @match v0 {{ 0 => {{ v0 += 1 }}, _ => {{ v0 += 2 }} }} }} do {{ out += v0 }}\n}}\n"
        ),
        format!(
            "{E}{VARS}fn main() {{\n  with {{ @match v0 {{ _ => {{ v0 += 1 }} }} }} do {{ out += v0 }}\n}}\n"
        ),
        format!(
            "{E}v0: u32\ng: u32\nout: u32\nfn main() {{\n  with {{ @match v0 {{ 0 if g == 1 => {{ v0 += 1 }}, _ => {{}} }} }} do {{ out += v0 }}\n}}\n"
        ),
        format!(
            "{E}struct S {{ x: u32 }}\ns: S\nout: u32\nfn main() {{\n  with {{ @match s.x {{ 0 => {{ s.x += 1 }}, _ => {{}} }} }} do {{ out += s.x }}\n}}\n"
        ),
        format!(
            "{E}w: u64\nout: u32\nfn main() {{\n  with {{ @match w {{ 0 => {{ w += 1 }}, _ => {{}} }} }} do {{ out += 1 }}\n}}\n"
        ),
        format!(
            "{E}{VARS}fn bump(x: &mut u32) {{ x += 1 }}\nfn main() {{\n  with {{ @match v0 {{ 0 => {{ cant bump(&mut v0) }}, _ => {{}} }} }} do {{ out += v0 }}\n}}\n"
        ),
        format!(
            "{E}{VARS}fn main() {{\n  with {{ for h in 0..3 {{ @match v0 {{ 0 => {{ v0 += 1 }}, _ => {{}} }} }} }} do {{ out += v0 }}\n}}\n"
        ),
    ]);

    let pure_guard = format!(
        "{E}v0: u32\ng: u32\nout: u32\nfn main() {{\n  with {{ match v0 {{ 0 if g == 1 => {{ g += 1 }}, _ => {{}} }} }} do {{ out += g }}\n}}\n"
    );
    run_parity(&pure_guard, &[&[0, 1, 0], &[0, 2, 0], &[1, 1, 5]]);

    let wild_guard = format!(
        "{E}v0: u32\ng: u32\nout: u32\nfn main() {{\n  with {{ match v0 {{ _ if g == 1 => {{ g += 1 }}, _ => {{}} }} }} do {{ out += g }}\n}}\n"
    );
    run_parity(&wild_guard, &[&[0, 1, 0], &[7, 1, 0], &[7, 0, 3]]);

    let non_subject = format!(
        "{E}{VARS}fn main() {{\n  with {{ match v0 {{ 0 => {{ v1 += 1 }}, _ => {{ v1 += 2 }} }} }} do {{ out += v1 }}\n}}\n"
    );
    run_parity(&non_subject, &[&[0, 0, 0, 0], &[0, 5, 0, 3]]);
}

#[test]
#[ignore = "audit: periodic selfhost parity matrix"]
fn stage1_matches_with_expansion_limits_for_branch_tokens_runtime_for_and_wide_lets() {
    accept_all(&[
        nested_with("if v0 == 1 { v0 += 1 }", 495, false),
        single_with("if v0 == 1 { v0 += 1 }", 992, false),
        nested_with("for h in 0..i { v0 += 1 }", 146, false),
        nested_with("for h in 0..=i { v0 += 1 }", 157, false),
        nested_with("for h in (0..i).rev() { v0 += 1 }", 157, false),
        nested_with("for h in (0..i).step_by(2) { v0 += 1 }", 85, false),
        nested_with("for h in (0..i).step_by(1) { v0 += 1 }", 146, false),
        nested_with("v0 += 1", 2047, false),
        nested_with("for h in (5..2).step_by(2) { v0 += 1 }", 200, false),
        single_with("for h in (0..910).step_by(2) { v0 += 1 }", 1, false),
        single_with(
            "for h in (0..674).step_by(2) { if v0 == 1 { v0 += 1 } }",
            1,
            false,
        ),
        strided_tail(2295, false),
        strided_inner_with(123, false),
        wide_lets_with(409, false),
    ]);

    refuse_all(&[
        nested_with("if v0 == 1 { v0 += 1 }", 496, true),
        single_with("if v0 == 1 { v0 += 1 }", 993, true),
        nested_with("for h in 0..i { v0 += 1 }", 147, true),
        nested_with("for h in 0..=i { v0 += 1 }", 158, true),
        nested_with("for h in (0..i).rev() { v0 += 1 }", 158, true),
        nested_with("for h in (0..i).step_by(2) { v0 += 1 }", 86, true),
        nested_with("for h in (0..i).step_by(1) { v0 += 1 }", 147, true),
        nested_with("v0 += 1", 2048, true),
        single_with("for h in (0..912).step_by(2) { v0 += 1 }", 1, true),
        single_with(
            "for h in (0..676).step_by(2) { if v0 == 1 { v0 += 1 } }",
            1,
            true,
        ),
        strided_tail(2296, true),
        strided_inner_with(124, true),
        wide_lets_with(410, true),
    ]);

    let nested_strided = format!(
        "{E}{VARS}fn main() {{\n  with {{ for a in (0..64).step_by(2) {{ for b in (0..64).step_by(2) {{ v0 += 1 }} }} }} do {{ out += v0 }}\n}}\n"
    );
    assert!(refused_at(&nested_strided).is_some());
}

#[test]
#[ignore = "audit: periodic selfhost parity matrix"]
fn stage1_accepts_empty_strided_for_wrapping_inner_loop_and_with() {
    let empty_wrap_if = format!(
        "{E}{VARS}fn main() {{\n  with {{ for h in (5..2).step_by(2) {{ if v0 == 1 {{ v0 += 1 }} }} }} do {{ out += v0 }}\n}}\n"
    );
    run_parity(&empty_wrap_if, &[&[0, 1, 0, 0], &[0, 2, 0, 5]]);

    let empty_wrap_with = format!(
        "{E}{VARS}fn main() {{\n  with {{ for h in (5..2).step_by(2) {{ with {{ if v0 == 1 {{ v0 += 1 }} }} do {{ v1 += v0 }} }} }} do {{ out += v1 }}\n}}\n"
    );
    run_parity(&empty_wrap_with, &[&[0, 1, 0, 0], &[0, 1, 2, 5]]);

    let standalone_empty_with = format!(
        "{E}{VARS}fn main() {{\n  for h in (5..2).step_by(2) {{\n    with {{ if v0 == 1 {{ v0 += 1 }} }} do {{ v1 += v0 }}\n  }}\n  out += 1\n}}\n"
    );
    run_parity(&standalone_empty_with, &[&[0, 1, 0, 0], &[0, 0, 0, 3]]);
}
