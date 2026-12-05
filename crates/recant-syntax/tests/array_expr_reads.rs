#![doc = "Runtime scalar array expression language cases."]

use recant_ast::diag::Code;
use recant_syntax::parse_checked;

const HEADER: &str = r#"edition "2027"
struct Buffer { a: [u32; 2] }
struct Point { x: u32 }
enum State { A, B }
a: [u32; 2]
b: [u32; 2]
dst: [u32; 2]
s: Buffer
pts: [Point; 2]
states: [State; 2]
mat: [[u32; 2]; 2]
wide_a: [u64; 2]
wide_b: [u64; 2]
wide_dst: [u64; 2]
wide_out: u64
i: u32
j: u32
k: u32
out: u32
secret sec: [u32; 2]
secret sec_out: u32
secret sec_idx: u32
fn bump(p: &mut [u32; 2]) { p[0] += 1 }
fn touch() { cant bump(&mut a) }
fn shared(d: &mut [u32; 2], aa: &[u32; 2], bb: &[u32; 2], ix: &u32) {
  d[ix] += aa[ix] * bb[ix]
}
"#;

fn check(body: &str) {
    let source = format!("{HEADER}\nfn main() {{ {body} }}");
    parse_checked(&source).unwrap_or_else(|e| panic!("{body}: {e:?}"));
}

fn reject(body: &str, code: Code) {
    let source = format!("{HEADER}\nfn main() {{ {body} }}");
    let errors = parse_checked(&source).expect_err(body);
    assert!(errors.iter().any(|e| e.code == code), "{body}: {errors:?}");
}

#[test]
fn scalar_expression_reads_accept_all_places_and_wide_lifetimes() {
    for body in [
        "out += a[i] * b[j]",
        "dst[i] += a[i] * b[j]",
        "out += s.a[i] + pts[j].x + mat[i][j]",
        "out += b[a[i]]",
        "out += a[i + b[j]]",
        "wide_out += wide_a[i] + wide_b[j]",
        "wide_dst[i] += wide_a[i]",
        "local w: u64 = wide_a[i] { wide_out += w } delocal w = wide_a[i]",
        "local t: u32 = a[i] + 1 { out += t } delocal t = a[i] + 1",
        "local v: [u32; 2] { out += v[i] } delocal v",
        "cant shared(&mut dst, &a, &b, &i)",
        "assert(a[i] == 0)",
        "if a[i] { out += 1 }",
        "if a[i] { a[i] += 1 } fi a[i]",
        "if a[i] > a[j] { a[i] <=> a[j] } fi a[i] < a[j]",
        "if mat[i][j] { out += 1 } fi pts[i].x",
        "if out { out += 1 } fi a[i]",
        "if a[i] { out += 1 } fi out",
        "for n in a[i]..b[j] { out += n }",
        "sec_out += sec[i]",
    ] {
        check(body);
    }
}

#[test]
fn expression_reads_reject_self_updates() {
    for body in [
        "i += a[i]",
        "a[k] += a[i]",
        "a[i] += a[i]",
        "s.a[k] += s.a[i]",
        "wide_a[k] += wide_a[i]",
        "a[k] += b[a[k]]",
    ] {
        reject(body, Code::SelfUpdate);
    }
}

#[test]
fn omitted_fi_uses_transitive_effects() {
    for body in [
        "if a[i] { a[i] += 1 }",
        "if a[i] { i += 1 }",
        "if a[i] { a[i] <=> out }",
        "if a[i] { cant bump(&mut a) }",
        "if a[i] { cant touch() }",
        "if a[i] { skip } else { j <=> i }",
        "if out + a[i] { out += 1 }",
        "if b[a[i]] { a[j] += 1 }",
    ] {
        reject(body, Code::IfConditionWrite);
    }
}

#[test]
fn scalar_reads_reject_invalid_element_kinds() {
    for body in [
        "out += a[i].bogus",
        "out += out[0]",
        "out += pts[0]",
        "out += states[0]",
    ] {
        reject(body, Code::ArrayKind);
    }
}

#[test]
fn expression_reads_enforce_secrecy() {
    reject("out += sec[i]", Code::SecretFlow);
    for body in [
        "assert(sec[i] == 0)",
        "if sec[i] == 0 { skip }",
        "if a[i] { skip } fi sec[i] == 0",
    ] {
        reject(body, Code::SecretControl);
    }
    for body in ["out += a[sec_idx]", "out += b[sec[i]]"] {
        reject(body, Code::SecretAddress);
    }
}

#[test]
fn array_loop_bounds_are_immutable() {
    for body in [
        "for n in a[i]..b[j] { a[0] += 1 }",
        "for n in a[i]..b[j] { i += 1 }",
        "for n in a[i]..b[j] { cant bump(&mut b) }",
    ] {
        reject(body, Code::ForBounds);
    }
}

#[test]
fn legacy_reads_stay_rejected_and_xor_keeps_its_layout() {
    for edition in ["", "edition \"2026\"\n"] {
        let errors = parse_checked(&format!(
            "{edition}array a[2]\nout\nprocedure main\nout += a[0]"
        ))
        .unwrap_err();
        assert!(
            errors.iter().any(|e| e.code == Code::MemoryRead),
            "{errors:?}"
        );
    }
    let program = parse_checked(
        "edition \"2027\"\na: [u32; 2]\nx: u32\ni: u32\nfn main() { x ^= a[i]; if i != 0 { x += 1 } }",
    )
    .unwrap();
    assert_eq!(program.vars.len(), 2);
}
