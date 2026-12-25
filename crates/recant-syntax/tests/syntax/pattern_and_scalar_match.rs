#![doc = "Pattern matching and scalar match language checks."]

use crate::check_harness::{check_ok, reject_code};
use recant_ast::diag::Code;
use recant_syntax::parse_checked;

fn pattern_program(body: &str) -> String {
    format!(
        r#"edition "2027"
enum State {{ Idle, Done, Value(u32), Triple(u32, u32, u32), Pair {{ a: u32, b: u32 }} }}
struct Mesh {{ states: [State; 2] }}
s: State
states: [State; 2]
mesh: Mesh
i: u32
out: u32
fn bump(v: &mut u32) {{ v += 1 }}
fn indirect(v: &mut u32) {{ cant bump(&mut v) }}
fn look(a: &[State; 2]) {{ skip }}
fn inspect(a: &State) {{ skip }}
fn global_look() {{ cant look(&states) }}
fn global_bump() {{ cant indirect(&mut i) }}
fn main() {{ {body} }}
"#
    )
}

fn scalar_program(decls: &str, target: &str, arms: &str) -> String {
    format!("edition \"2027\"\n{decls}\nout: u32\nfn main() {{ match {target} {{ {arms} }} }}")
}

fn accepts(source: &str) {
    check_ok(source);
}

fn refuses(source: &str, code: Code) {
    reject_code(source, code);
}

fn refuses_any(src: &str, codes: &[Code]) {
    let errors = parse_checked(src).expect_err(src);
    assert!(
        errors.iter().any(|e| codes.contains(&e.code)),
        "{src}\n{errors:?}"
    );
}

#[test]
fn pattern_matching_forms() {
    for body in [
        "if let State::Value(v) = s { out += v } else if let State::Idle | State::Done = s { out += 1 } else if i == 0 { out += 2 } else {}",
        "if i == 0 {} else if let State::Triple(x, _, z) = s { out += x + z }",
        "match s { State::Idle | State::Done => {}, State::Value(_) | State::Pair { .. } => {}, State::Triple(_, _, _) => {} }",
        "if let State::Pair { a, .. } = s { a += 1 }",
        "if let State::Pair { a, b, .. } = s { out += a + b }",
        "if let State::Value(v) = states[i + 1] { v += 1 }",
        "match mesh.states[i] { State::Value(v) => { v += 2 }, _ => {} }",
        "with { if let State::Idle = states[i] { out += 1 } } { skip }",
    ] {
        accepts(&pattern_program(body));
    }
}

#[test]
fn pattern_matching_refusals() {
    for body in [
        "if let _ = s {}",
        "if let State::Value(v) | State::Idle = s {}",
        "if let State::Value(v) | State::Triple(v, _, _) = s {}",
        "if let _ | State::Idle = s {}",
        "if let State::Idle | _ = s {}",
        "match s { State::Idle | State::Idle => {}, _ => {} }",
        "match s { State::Idle | State::Done => {}, State::Done => {}, _ => {} }",
        "match s { State::Idle | State::Done => {} }",
        "if let State::Triple(_, _) = s {}",
        "if let State::Pair { a, a, .. } = s {}",
        "if let State::Pair { unknown, .. } = s {}",
    ] {
        refuses(&pattern_program(body), Code::MatchPattern);
    }
    refuses(
        &pattern_program("if let State::Pair { .., a } = s {}"),
        Code::Syntax,
    );
    for body in [
        "if let State::Idle = s { s.tag += 1 }",
        "if let State::Idle = s { s <=> states[0] }",
        "if let State::Idle = s {} else { cant indirect(&mut s.tag) }",
        "with { if let State::Idle = s { s.tag += 1 } } { skip }",
    ] {
        refuses(&pattern_program(body), Code::IfConditionWrite);
    }
}

#[test]
fn pattern_matching_index_l2_and_shared_borrows() {
    for update in [
        "i += 1",
        "i <=> out",
        "cant bump(&mut i)",
        "cant indirect(&mut i)",
        "cant global_bump()",
        "i <=> states[0].tag",
    ] {
        refuses(
            &pattern_program(&format!(
                "if let State::Value(v) = states[i] {{ {update} }}"
            )),
            Code::SelfUpdate,
        );
    }
    for access in [
        "out += states[0].tag",
        "states[0].tag += 1",
        "cant look(&states)",
        "cant inspect(&states[0])",
        "cant global_look()",
    ] {
        refuses(
            &pattern_program(&format!(
                "match states[i] {{ State::Value(v) => {{ {access} }}, _ => {{}} }}"
            )),
            Code::BorrowConflict,
        );
    }
    for body in ["dst += v", "v += 1", "cant indirect(&mut v)"] {
        let source = pattern_program("").replace("fn main() {  }", &format!("fn view(values: &[State; 2], dst: &mut u32) {{ if let State::Value(v) = values[0] {{ {body} }} }}\nfn main() {{ cant view(&states, &mut out) }}"));
        if body == "dst += v" {
            accepts(&source);
        } else {
            refuses(&source, Code::BorrowMutation);
        }
    }
}

#[test]
fn pattern_matching_secret_control_and_payload() {
    refuses(
        &pattern_program("if let State::Idle = states[i] {}").replace("i: u32", "secret i: u32"),
        Code::SecretControl,
    );
    refuses(
        &pattern_program("match states[i] { State::Idle => {}, _ => {} }").replace(
            "states: [State; 2]\nmesh",
            "secret states: [State; 2]\nmesh",
        ),
        Code::SecretControl,
    );
    accepts(
        r#"edition "2027"
type Key = secret u32
enum Packet { Empty, Data { key: Key } }
packets: [Packet; 2]
secret out: u32
fn main() { if let Packet::Data { key } = packets[0] { out ^= key } }
"#,
    );
}

#[test]
fn pattern_matching_alias_self_generics_and_wide_records() {
    accepts(
        r#"edition "2027"
struct Fields { x: u64, y: i64 }
enum Packet<const N: u32> { Empty, Data(Fields) }
type Alias = Packet<2>
packets: [Packet<2>; 2]
wide: u64
signed: i64
impl<const N: u32> Packet<N> {
  fn read(&self, dst: &mut u64) { if let Self::Data(p) = self { dst += p.x } }
}
fn read<const N: u32, const K: u32>(values: &[Packet<N>; K], dst: &mut u64) {
  if let Packet::Data(p) = values[len(values) - 1] { dst += p.x }
}
fn main() {
  if let Alias::Data(p) = packets[0] { p.x += 4294967297; p.y -= 1 }
  cant read::<2, 2>(&packets, &mut wide)
  cant packets[0].read(&mut wide)
}
"#,
    );
}

#[test]
fn scalar_match_domains_constants_ranges_and_places() {
    for (ty, arms) in [
        ("bool", "0 => {}, 1 => {}"),
        ("u8", "0..=u8::MAX => {}"),
        ("i8", "-128..=127 => {}"),
        ("u16", "u16::MIN..=u16::MAX => {}"),
        ("i16", "i16::MIN..=i16::MAX => {}"),
        ("u32", "0..=u32::MAX => {}"),
        ("i32", "i32::MIN..=i32::MAX => {}"),
        ("u64", "0..=u64::MAX => {}"),
        ("i64", "-9223372036854775808..=i64::MAX => {}"),
    ] {
        accepts(&scalar_program(&format!("x: {ty}"), "x", arms));
        accepts(&format!(
            "edition \"2027\"\nfn dispatch(x: &{ty}) {{ match x {{ {arms} }} }}\nfn main() {{}}"
        ));
        accepts(&format!(
            "edition \"2027\"\nfn dispatch(x: &mut {ty}) {{ match x {{ {arms} }} }}\nfn main() {{}}"
        ));
    }
    for (decls, target, arms) in [
        (
            "const K = 1\nconst L: u32 = 2\nx: u32",
            "x",
            "K | L => {}, 0x10..0x20 => {}, 'a'..='z' => {}, _ => {}",
        ),
        ("struct P { kind: u8 }\np: P", "p.kind", "0..=255 => {}"),
        (
            "ops: [u64; 2]\ni: u32",
            "ops[i]",
            "0x1_0000_0000..=0x1_0000_000f => {}, _ => {}",
        ),
        (
            "mat: [[i64; 3]; 2]\nr: u32\nc: u32",
            "mat[r][c]",
            "i64::MIN..=-1 => {}, 0..=i64::MAX => {}",
        ),
        (
            "struct P { ops: [u8; 2] }\np: P\ni: u32",
            "p.ops[i]",
            "0..=255 => {}",
        ),
    ] {
        accepts(&scalar_program(decls, target, arms));
    }
    accepts(
        "edition \"2027\"\nstruct P { x: u32 }\np: P\nimpl P { const LIMIT = 1 fn classify(&self) { match self.x { Self::LIMIT => {}, _ => {} } } }\nfn main() { match p.x { P::LIMIT => {}, _ => {} } }",
    );
    accepts(
        "edition \"2027\"\nfn main() { local x: u8 = 2 { match x { 0..=255 => {} } } delocal x = 2; local ops: [u64; 2] { match ops[1] { 1 => {}, _ => {} } } delocal ops }",
    );
    for borrow in ["&", "&mut "] {
        accepts(&format!(
            "edition \"2027\"\nfn f(ops: {borrow}[u64; 2], i: &u32) {{ match ops[i] {{ 0 => {{}}, _ => {{}} }} }}\nfn main() {{}}"
        ));
    }
}

#[test]
fn scalar_match_refuses_invalid_patterns() {
    for arms in [
        "1 => {}, 1 => {}, _ => {}",
        "1 | 1 => {}, _ => {}",
        "1..=5 | 3..=7 => {}, _ => {}",
        "1..=5 => {}, 5..=8 => {}, _ => {}",
        "5..5 => {}, _ => {}",
        "6..5 => {}, _ => {}",
        "5..=3 => {}, _ => {}",
        "_ => {}, 1 => {}",
        "1 => {}",
        "_ | 1 => {}",
        "NOPE => {}, _ => {}",
        "E::A => {}, _ => {}",
    ] {
        refuses_any(
            &scalar_program("enum E { A }\nx: u32", "x", arms),
            &[Code::MatchPattern],
        );
    }
    for (decls, arms) in [
        ("x: u32", "-1 => {}, _ => {}"),
        ("x: u8", "256 => {}, _ => {}"),
        ("x: bool", "2 => {}, _ => {}"),
        ("const K: i32 = 1\nx: u32", "K => {}, _ => {}"),
        ("x: i64", "9223372036854775808 => {}, _ => {}"),
        ("x: i8", "-129 => {}, _ => {}"),
        ("enum E { A }\nx: E", "1 => {}, _ => {}"),
        ("x: [u32; 2]", "_ => {}"),
        ("struct S { a: u32 }\nx: S", "_ => {}"),
    ] {
        refuses_any(&scalar_program(decls, "x", arms), &[Code::MatchPattern]);
    }
    refuses_any(
        &scalar_program("ops: [u32; 2]", "ops[0].bogus", "_ => {}"),
        &[Code::MatchPattern],
    );
    refuses_any(
        "edition \"2026\"\nu32 x\nprocedure main match x { _ => { skip } }",
        &[Code::MatchPattern],
    );
    refuses_any(
        "u32 x\nprocedure main match x { _ => { skip } }",
        &[Code::MatchPattern],
    );
}

#[test]
fn scalar_match_enforces_l2_and_l8() {
    for ty in ["u32", "u64", "i64"] {
        for arms in [
            "_ => { x += 1 }",
            "0 => {}, _ => { x += 1 }",
            "0 => { x += 1 }, _ => {}",
        ] {
            refuses_any(
                &scalar_program(&format!("x: {ty}"), "x", arms),
                &[Code::IfConditionWrite],
            );
        }
        refuses_any(
            &scalar_program(&format!("secret x: {ty}"), "x", "_ => {}"),
            &[Code::SecretControl],
        );
    }
    for (target, body) in [
        ("ops[i]", "ops[0] += 1"),
        ("ops[i]", "i += 1"),
        ("mat[i][j]", "j += 1"),
        ("mat[i][j]", "mat[0][0] += 1"),
    ] {
        refuses_any(
            &scalar_program(
                "ops: [u32; 2]\nmat: [[u32; 2]; 2]\ni: u32\nj: u32",
                target,
                &format!("_ => {{ {body} }}"),
            ),
            &[Code::BorrowConflict, Code::SelfUpdate],
        );
    }
    refuses_any(
        &scalar_program("secret ops: [u32; 2]", "ops[0]", "_ => {}"),
        &[Code::SecretControl],
    );
    refuses_any(
        &scalar_program("ops: [u32; 2]\nsecret i: u32", "ops[i]", "_ => {}"),
        &[Code::SecretAddress],
    );
}
