#![doc = "Pattern matching language checks."]
use recant_ast::diag::Code;
use recant_syntax::parse_checked;

fn program(body: &str) -> String {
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

fn accepts(source: &str) {
    parse_checked(source).unwrap_or_else(|errors| panic!("{source}\n{errors:?}"));
}

fn refuses(source: &str, code: Code) {
    let errors = parse_checked(source).expect_err(source);
    assert!(
        errors.iter().any(|e| e.code == code),
        "{source}\n{errors:?}"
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
        accepts(&program(body));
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
        refuses(&program(body), Code::MatchPattern);
    }
    refuses(
        &program("if let State::Pair { .., a } = s {}"),
        Code::Syntax,
    );
    for body in [
        "if let State::Idle = s { s.tag += 1 }",
        "if let State::Idle = s { s <=> states[0] }",
        "if let State::Idle = s {} else { cant indirect(&mut s.tag) }",
        "with { if let State::Idle = s { s.tag += 1 } } { skip }",
    ] {
        refuses(&program(body), Code::IfConditionWrite);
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
            &program(&format!(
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
            &program(&format!(
                "match states[i] {{ State::Value(v) => {{ {access} }}, _ => {{}} }}"
            )),
            Code::BorrowConflict,
        );
    }
    for body in ["dst += v", "v += 1", "cant indirect(&mut v)"] {
        let source = program("").replace("fn main() {  }", &format!("fn view(values: &[State; 2], dst: &mut u32) {{ if let State::Value(v) = values[0] {{ {body} }} }}\nfn main() {{ cant view(&states, &mut out) }}"));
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
        &program("if let State::Idle = states[i] {}").replace("i: u32", "secret i: u32"),
        Code::SecretControl,
    );
    refuses(
        &program("match states[i] { State::Idle => {}, _ => {} }").replace(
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
