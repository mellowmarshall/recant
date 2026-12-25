#![doc = "Source-spelled diagnostics on enum payload bindings: secret tags and non-array indexing."]
use recant_ast::diag::{Code, Diagnostic};
use recant_syntax::parse_checked;

const HEAD: &str = "edition \"2027\"
enum Mode { A, B }
enum Inner { Off, On }
enum Val { Zero, Val(u32), Big(u64) }
struct Moded { mode: Mode, n: u32 }
struct Holder { inner: secret Inner, n: u32 }
type P = (u32, Mode)
type SP = secret (u32, Mode)
type P2 = (u32, secret Mode)
enum Outer { Idle, Wrap(Mode), Hold(Val), Rec(Moded) }
enum Rec { Off, Hold { inner: secret Inner } }
enum SRec { Off, Hold { o: Holder } }
enum U { Off, Pair(P), Secret(SP), Half(P2) }
ot: Outer
r: Rec
sr: SRec
u: U
i: u32
out: u32
";

fn errors(body: &str) -> Vec<Diagnostic> {
    let source = format!("{HEAD}fn main() {{ {body} }}\n");
    let errors = parse_checked(&source).expect_err(body);
    for e in &errors {
        assert!(
            !e.message.contains('$') && !e.message.contains("__"),
            "{body}\n{e:?}"
        );
    }
    errors
}

fn secret_tag(body: &str, what: &str, shown: &str) {
    let errors = errors(body);
    let wanted = format!("the tag of this {what} reads secret `{shown}`:");
    assert!(
        errors
            .iter()
            .any(|e| e.code == Code::SecretControl && e.message.starts_with(&wanted)),
        "{body}\n{errors:?}"
    );
    for e in &errors {
        for leak in ["p0", "p1", "`r.", "`sr.", "`u."] {
            assert!(!e.message.contains(leak), "{body}\n{e:?}");
        }
    }
}

fn not_array(body: &str, name: &str, what: &str) {
    let errors = errors(body);
    let wanted = format!("`{name}` is {what}, not an array");
    assert!(
        errors
            .iter()
            .any(|e| e.code == Code::ArrayKind && e.message == wanted),
        "{body}\n{errors:?}"
    );
    assert!(
        errors.iter().all(|e| e.code != Code::Undeclared),
        "{body}\n{errors:?}"
    );
}

#[test]
fn secret_payload_match_names_the_source_tag() {
    for (body, shown) in [
        (
            "match r { Rec::Hold { inner } => { match inner { Inner::Off => {}, Inner::On => {} } }, Rec::Off => {} }",
            "inner.tag",
        ),
        (
            "match sr { SRec::Hold { o } => { match o.inner { Inner::Off => {}, Inner::On => {} } }, SRec::Off => {} }",
            "o.inner.tag",
        ),
        (
            "match u { U::Secret(p) => { match p.1 { Mode::A => {}, Mode::B => {} } }, _ => {} }",
            "p.1.tag",
        ),
        (
            "match u { U::Half(p) => { match p.1 { Mode::A => {}, Mode::B => {} } }, _ => {} }",
            "p.1.tag",
        ),
    ] {
        secret_tag(body, "match", shown);
    }
}

#[test]
fn secret_payload_if_let_names_the_source_tag() {
    for (body, shown) in [
        (
            "if let Rec::Hold { inner } = r { if let Inner::On = inner { out += 1 } }",
            "inner.tag",
        ),
        (
            "if let SRec::Hold { o } = sr { if let Inner::On = o.inner { out += 1 } }",
            "o.inner.tag",
        ),
        (
            "if let U::Secret(p) = u { if let Mode::B = p.1 { out += 1 } }",
            "p.1.tag",
        ),
        (
            "if let U::Half(p) = u { if let Mode::B = p.1 { out += 1 } }",
            "p.1.tag",
        ),
    ] {
        secret_tag(body, "match", shown);
    }
}

#[test]
fn secret_payload_retag_names_the_source_place() {
    for (body, shown) in [
        (
            "match r { Rec::Hold { inner } => { retag inner : Inner::Off -> Inner::On }, Rec::Off => {} }",
            "inner",
        ),
        (
            "match sr { SRec::Hold { o } => { retag o.inner : Inner::Off -> Inner::On }, SRec::Off => {} }",
            "o.inner",
        ),
        (
            "match u { U::Secret(p) => { retag p.1 : Mode::A -> Mode::B }, _ => {} }",
            "p.1",
        ),
    ] {
        secret_tag(body, "retag", shown);
    }
}

#[test]
fn indexing_a_composite_payload_binding_is_not_an_array() {
    for (arm, name) in [
        ("Outer::Wrap(md)", "md"),
        ("Outer::Hold(e)", "e"),
        ("Outer::Rec(mo)", "mo"),
    ] {
        for stmt in [format!("{name}[0] += 1"), format!("out += {name}[0]")] {
            let body = format!("match ot {{ {arm} => {{ {stmt} }}, _ => {{}} }}");
            not_array(&body, name, "a struct");
            let body = format!("if let {arm} = ot {{ {stmt} }}");
            not_array(&body, name, "a struct");
        }
    }
    for stmt in ["p[0] += 1", "out += p[0]", "p[i] += 1", "out += p[i]"] {
        let body = format!("match u {{ U::Pair(p) => {{ {stmt} }}, _ => {{}} }}");
        not_array(&body, "p", "a struct");
    }
}

#[test]
fn indexing_a_scalar_payload_binding_is_not_an_array() {
    for stmt in ["v[0] += 1", "out += v[0]", "v[i] += 1", "out += v[i]"] {
        let body = format!(
            "match ot {{ Outer::Hold(e) => {{ match e {{ Val::Val(v) => {{ {stmt} }}, _ => {{}} }} }}, _ => {{}} }}"
        );
        not_array(&body, "v", "a scalar variable");
        let body = format!(
            "match ot {{ Outer::Hold(e) => {{ match e {{ Val::Big(v) => {{ {stmt} }}, _ => {{}} }} }}, _ => {{}} }}"
        );
        not_array(&body, "v", "a scalar variable");
    }
}

#[test]
fn undeclared_arrays_still_report_undeclared() {
    let errors = errors("match ot { Outer::Wrap(md) => { nope[0] += 1 }, _ => {} }");
    assert!(
        errors
            .iter()
            .any(|e| e.code == Code::Undeclared && e.message.contains("array `nope`")),
        "{errors:?}"
    );
}
