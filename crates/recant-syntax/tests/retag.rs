#![doc = "Reversible enum transition language checks."]

use recant_ast::diag::Code;
use recant_syntax::parse_checked;

fn program(body: &str) -> String {
    format!(
        "edition \"2027\"\nenum State {{ Idle, Active(u32), Wide(u64), Record {{ x: u32, y: u64 }} }}\nenum Other {{ Idle, Active }}\nstruct Machine {{ state: State, states: [State; 2] }}\ntype Alias = State\ns: State\na: Alias\nmachine: Machine\nstates: [State; 2]\ni: u32\nout: u32\nfn main() {{ {body} }}"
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
    assert!(
        errors
            .iter()
            .all(|e| e.span.start <= e.span.end && e.span.end <= source.len())
    );
}

#[test]
fn retag_targets_and_composition() {
    for body in [
        "retag s: State::Idle -> State::Active",
        "retag machine.state: State::Idle -> State::Wide",
        "retag a: Alias::Idle -> State::Record",
        "retag states[i]: State::Idle -> State::Active",
        "retag machine.states[i + 1]: State::Idle -> State::Active",
        "local tmp: State { retag tmp: State::Idle -> State::Active; retag tmp: State::Active -> State::Idle } delocal tmp",
        "let tmp: State; retag tmp: State::Idle -> State::Active; retag tmp: State::Active -> State::Idle",
        "with { retag s: State::Idle -> State::Active } do { if let State::Active(v) = s { out += v } }",
    ] {
        accepts(&program(body));
    }
    accepts(&program("cant s.start(); recant s.start()").replace(
        "fn main()",
        "impl State { fn start(&mut self) { retag self: Self::Idle -> Self::Active } }\nfn main()",
    ));
    accepts(&program("cant start(&mut s)").replace(
        "fn main()",
        "fn start(value: &mut State) { retag value: State::Idle -> State::Active }\nfn main()",
    ));
    accepts(
        "edition \"2027\"\nenum Unit { A, B }\ns: Unit\nfn main() { retag s: Unit::A -> Unit::B }",
    );
}

#[test]
fn retag_invalid_targets_and_variants() {
    for (body, code) in [
        (
            "retag out: State::Idle -> State::Active",
            Code::MatchPattern,
        ),
        (
            "retag machine: State::Idle -> State::Active",
            Code::MatchPattern,
        ),
        (
            "retag states: State::Idle -> State::Active",
            Code::MatchPattern,
        ),
        (
            "retag absent: State::Idle -> State::Active",
            Code::MatchPattern,
        ),
        (
            "retag s: State::Absent -> State::Active",
            Code::UnknownField,
        ),
        ("retag s: State::Idle -> State::Absent", Code::UnknownField),
        ("retag s: Other::Idle -> State::Active", Code::UnknownField),
        ("retag s: State::Idle -> Other::Active", Code::UnknownField),
        ("retag s: State::Idle -> State::Idle", Code::MatchPattern),
        (
            "retag s.tag: State::Idle -> State::Active",
            Code::MatchPattern,
        ),
        (
            "retag s.p0: State::Idle -> State::Active",
            Code::MatchPattern,
        ),
        (
            "retag s.bogus: State::Idle -> State::Active",
            Code::MatchPattern,
        ),
        (
            "retag states[i].bogus: State::Idle -> State::Active",
            Code::MatchPattern,
        ),
        (
            "retag states[i].tag: State::Idle -> State::Active",
            Code::MatchPattern,
        ),
        (
            "retag out[i]: State::Idle -> State::Active",
            Code::ArrayKind,
        ),
        ("retag s: Self::Idle -> Self::Active", Code::Syntax),
        (
            "match s { State::Idle => { retag s: State::Idle -> State::Active }, _ => {} }",
            Code::IfConditionWrite,
        ),
        (
            "if let State::Idle = s { retag s: State::Idle -> State::Active }",
            Code::IfConditionWrite,
        ),
        (
            "match states[i] { State::Idle => { retag states[i]: State::Idle -> State::Active }, _ => {} }",
            Code::BorrowConflict,
        ),
    ] {
        refuses(&program(body), code);
    }
}

#[test]
fn retag_borrow_and_secret_rules() {
    for (parameter, body, argument) in [
        (
            "value: &State",
            "retag value: State::Idle -> State::Active",
            "&s",
        ),
        (
            "values: &[State; 2]",
            "retag values[0]: State::Idle -> State::Active",
            "&states",
        ),
    ] {
        refuses(
            &program(&format!("cant change({argument})")).replace(
                "fn main()",
                &format!("fn change({parameter}) {{ {body} }}\nfn main()"),
            ),
            Code::BorrowMutation,
        );
    }
    refuses(
        &program("retag s: State::Idle -> State::Active")
            .replace("s: State\n", "s: secret State\n"),
        Code::SecretControl,
    );
    refuses(
        &program("retag states[i]: State::Idle -> State::Active")
            .replace("i: u32", "secret i: u32"),
        Code::SecretControl,
    );
    accepts(
        "edition \"2027\"\nenum Session { Closed, Open { key: secret u32, nonce: u32 } }\ns: Session\nsessions: [Session; 2]\nfn main() { retag s: Session::Closed -> Session::Open; retag sessions[0]: Session::Closed -> Session::Open }",
    );
}

#[test]
fn retag_const_generic_types_and_aliases() {
    let header = "edition \"2027\"\nstruct Pair<const N: u32> { value: u64 }\nenum Packet<const N: u32> { Empty, Data(Pair<N>) }\ntype Packet4 = Packet<4>\np: Packet4\nps: [Packet4; 2]\n";
    for body in [
        "fn main() { retag p: Packet4::Empty -> Packet4::Data }",
        "fn main() { retag p: Packet::Empty -> Packet::Data }",
        "fn main() { retag ps[0]: Packet::Empty -> Packet::Data }",
        "impl<const N: u32> Packet<N> { fn start(&mut self) { retag self: Self::Empty -> Self::Data } }\nfn main() { cant p.start(); recant p.start() }",
        "fn start<const N: u32>(value: &mut Packet<N>) { retag value: Packet::Empty -> Packet::Data }\nfn main() { cant start::<4>(&mut p) }",
        "fn main() { local tmp: Packet<4> { retag tmp: Packet::Empty -> Packet::Data; retag tmp: Packet::Data -> Packet::Empty } delocal tmp }",
    ] {
        accepts(&format!("{header}{body}"));
    }
}

#[test]
fn retag_is_contextual_and_operators_remain_distinct() {
    accepts("retag\nprocedure main\nretag += 1;\nretag -= 1");
    accepts("edition \"2027\"\nretag: i32\nfn main() { retag += -1; retag -= -1 }");
    refuses(
        "enum State { Idle, Active }\nenum State s\nprocedure main\nretag s: State::Idle -> State::Active",
        Code::Syntax,
    );
    let lexed = recant_syntax::lexer::lex("edition \"2027\" -> - -= -1 =>");
    assert!(lexed.errors.is_empty());
    assert_eq!(
        lexed.tokens[2..]
            .iter()
            .map(|t| t.text.as_str())
            .collect::<Vec<_>>(),
        ["->", "-", "-=", "-", "1", "=>"]
    );
}

#[test]
fn retag_lowering_is_linear_and_mirrored() {
    use recant_ast::ast::{BinOp, ExprKind, StmtKind, UpdateOp};
    for (variant, payload_words) in [("C", 0), ("C(u64)", 2), ("C { x: u64, y: u32 }", 3)] {
        let source = format!(
            "edition \"2027\"\nenum State {{ A, B, {variant} }}\ns: State\nfn main() {{ retag s: State::B -> State::C }}"
        );
        let program = parse_checked(&source).unwrap();
        let body = &program
            .procs
            .iter()
            .find(|p| p.name.text == "main")
            .unwrap()
            .body;
        assert_eq!(body.len(), payload_words * 2 + 3);
        let middle = payload_words + 1;
        for (i, statement) in body.iter().enumerate() {
            if i == middle {
                let StmtKind::Update {
                    op: UpdateOp::Xor,
                    x,
                    e,
                } = &statement.kind
                else {
                    panic!("expected tag XOR")
                };
                assert_eq!(x.text, "s__tag");
                assert!(matches!(e.kind, ExprKind::Lit(3)));
            } else {
                let StmtKind::If { c, t, f, d } = &statement.kind else {
                    panic!("expected assertion")
                };
                assert!(matches!(c.kind, ExprKind::Lit(1)));
                assert!(t.iter().chain(f).all(|s| matches!(s.kind, StmtKind::Skip)));
                let ExprKind::Bin(BinOp::Eq, lhs, rhs) = &d.kind else {
                    panic!("expected one equality")
                };
                assert!(matches!(lhs.kind, ExprKind::Var(_)));
                let expected = if i == 0 {
                    1
                } else if i == body.len() - 1 {
                    2
                } else {
                    0
                };
                assert_eq!(rhs.kind, ExprKind::Lit(expected));
            }
        }
    }
}
