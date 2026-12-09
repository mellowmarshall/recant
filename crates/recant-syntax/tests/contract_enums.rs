#![doc = "Runtime unit-enum variables, struct fields and `old(...)` places in contracts."]
use recant_ast::ast::BinOp;
use recant_ast::contracts::{Contracted, Side, Term};
use recant_ast::diag::{Code, Diagnostic};
use recant_syntax::contracts::{parse, parse_file};

const HEAD: &str = "edition \"2027\"
enum Mode { A, B }
enum Other { X, Y }
enum Tagged { Off, On(u32) }
struct Inner { mode: Mode }
struct Cfg { mode: Mode, inner: Inner, tagged: Tagged, n: u32 }
const M: (Mode, u8) = (Mode::B, 1)
const BIG: u64 = 5000000000
mv: Mode
mv2: Mode
tagged_v: Tagged
s: Cfg
w64: u64
i64v: i64
x: u32
";

fn source(proc: &str) -> String {
    format!("{HEAD}{proc}\nfn main() {{}}\n")
}

fn read(proc: &str) -> Contracted {
    let source = source(proc);
    parse(&source).unwrap_or_else(|e| panic!("{source}\n{e:?}"))
}

fn clause(proc: &str) -> Term {
    read(proc).contracts[0].clauses[0].term.clone()
}

fn var(name: &str) -> Box<Term> {
    Box::new(Term::Var(name.into()))
}

fn old(name: &str) -> Box<Term> {
    Box::new(Term::Old(name.into()))
}

fn lit(word: u32) -> Box<Term> {
    Box::new(Term::Lit(word))
}

fn eq(a: Box<Term>, b: Box<Term>) -> Term {
    Term::Bin(BinOp::Eq, a, b)
}

fn clean(errors: &[Diagnostic], context: &str) {
    for e in errors {
        assert!(
            !e.message.contains('$') && !e.message.contains("__"),
            "{context}\n{e:?}"
        );
    }
}

fn errors(proc: &str) -> Vec<Diagnostic> {
    let source = source(proc);
    let errors = parse(&source).expect_err(&source);
    clean(&errors, &source);
    errors
}

fn rejects(proc: &str, code: Code, says: &str) {
    let errors = errors(proc);
    assert!(
        errors
            .iter()
            .any(|e| e.code == code && e.message.contains(says)),
        "{proc}\n{errors:?}"
    );
}

#[test]
fn contract_enums_lower_global_places_to_tag_words() {
    let mv = "mv__tag";
    for (cond, want) in [
        ("mv == Mode::A", eq(var(mv), lit(0))),
        ("Mode::A == mv", eq(lit(0), var(mv))),
        ("mv == Mode::B", eq(var(mv), lit(1))),
        ("mv == M.0", eq(var(mv), lit(1))),
        ("M.0 == mv", eq(lit(1), var(mv))),
        ("mv == mv2", eq(var(mv), var("mv2__tag"))),
        ("(mv) == Mode::A", eq(var(mv), lit(0))),
        ("mv.tag == 1", eq(var(mv), lit(1))),
        ("mv.tag == Mode::B", eq(var(mv), lit(1))),
    ] {
        let term = clause(&format!("fn f() requires {cond} {{}}"));
        assert_eq!(term, want, "{cond}");
    }
    let differs = clause("fn f() requires mv != Mode::B {}");
    let negated = clause("fn f() requires !(mv == Mode::B) {}");
    assert_eq!(negated, Term::Not(Box::new(eq(var(mv), lit(1)))));
    assert_eq!(differs, clause("fn f() requires mv.tag != 1 {}"));
    let both = clause("fn f() requires mv == Mode::A && x < 10 {}");
    assert_eq!(both, clause("fn f() requires mv.tag == 0 && x < 10 {}"));
}

#[test]
fn contract_enums_read_old_places_in_ensures() {
    let mv = "mv__tag";
    for (cond, want) in [
        ("mv == old(mv)", eq(var(mv), old(mv))),
        ("old(mv) == Mode::A", eq(old(mv), lit(0))),
        ("old(mv) == M.0", eq(old(mv), lit(1))),
        ("old(mv) == old(mv2)", eq(old(mv), old("mv2__tag"))),
        ("old(mv.tag) == 0", eq(old(mv), lit(0))),
        ("old(mv.tag) == Mode::A", eq(old(mv), lit(0))),
    ] {
        let read = read(&format!("fn f() ensures {cond} {{}}"));
        let clause = &read.contracts[0].clauses[0];
        assert_eq!(clause.side, Side::Ensures);
        assert_eq!(clause.term, want, "{cond}");
    }
    assert_eq!(
        clause("fn f() ensures mv != old(mv) {}"),
        clause("fn f() ensures mv.tag != old(mv.tag) {}")
    );
}

#[test]
fn contract_enums_read_struct_fields_and_nested_fields() {
    for (cond, want) in [
        ("s.mode == Mode::B", eq(var("s__mode__tag"), lit(1))),
        (
            "s.inner.mode == Mode::B",
            eq(var("s__inner__mode__tag"), lit(1)),
        ),
        ("s.mode == M.0", eq(var("s__mode__tag"), lit(1))),
        (
            "s.mode == s.inner.mode",
            eq(var("s__mode__tag"), var("s__inner__mode__tag")),
        ),
        ("s.mode == mv", eq(var("s__mode__tag"), var("mv__tag"))),
    ] {
        let term = clause(&format!("fn f() requires {cond} {{}}"));
        assert_eq!(term, want, "{cond}");
    }
    for (cond, want) in [
        (
            "s.mode == old(s.mode)",
            eq(var("s__mode__tag"), old("s__mode__tag")),
        ),
        (
            "s.inner.mode == old(s.inner.mode)",
            eq(var("s__inner__mode__tag"), old("s__inner__mode__tag")),
        ),
    ] {
        let term = clause(&format!("fn f() ensures {cond} {{}}"));
        assert_eq!(term, want, "{cond}");
    }
}

#[test]
fn contract_enums_read_parameters() {
    let read = read(
        "fn step(e: &mut Mode) requires e == Mode::A ensures e == Mode::B ensures e != old(e) { retag e: Mode::A -> Mode::B }\nfn step_cfg(c: &mut Cfg) requires c.mode == Mode::A && c.inner.mode == M.0 ensures c.mode == old(c.mode) { c.n += 1 }\nfn peek(e: &Mode, f: &Mode) requires e == f {}",
    );
    let step = &read.contracts[0].clauses;
    assert_eq!(step[0].term, eq(var("e.tag"), lit(0)));
    assert_eq!(step[1].term, eq(var("e.tag"), lit(1)));
    assert!(format!("{:?}", step[2].term).contains("Old(\"e.tag\")"));
    let cfg = &read.contracts[1].clauses;
    let shown = format!("{:?}", cfg[0].term);
    assert!(shown.contains("Var(\"c.mode.tag\")"), "{shown}");
    assert!(shown.contains("Var(\"c.inner.mode.tag\")"), "{shown}");
    assert_eq!(cfg[1].term, eq(var("c.mode.tag"), old("c.mode.tag")));
    assert_eq!(
        read.contracts[2].clauses[0].term,
        eq(var("e.tag"), var("f.tag"))
    );
}

#[test]
fn contract_enums_read_locals_in_loop_invariants() {
    let read = read(
        "acc: u32\nfn run() {\n  with { let e = mv } do {\n    local i: u32 = 0 {\n      from i == 0 invariant e == Mode::A invariant s.mode == Mode::B && e == mv invariant !(e == M.0) decreases 3 - i { acc += 1 } loop { i += 1 } until i == 3\n    } delocal i = 3\n  }\n}",
    );
    let spec = read.loops["run"][0].as_ref().unwrap();
    assert_eq!(spec.invariants.len(), 3);
    let Term::Bin(BinOp::Eq, local, tag) = &spec.invariants[0] else {
        panic!("{:?}", spec.invariants[0]);
    };
    assert_eq!(**tag, Term::Lit(0));
    let Term::Var(slot) = &**local else {
        panic!("{local:?}");
    };
    assert!(slot.ends_with(".tag"), "{slot}");
    let shown = format!("{:?}", spec.invariants[1]);
    assert!(shown.contains("Var(\"s__mode__tag\")"), "{shown}");
    assert!(shown.contains("Var(\"mv__tag\")"), "{shown}");
    assert!(shown.contains(&format!("Var({slot:?})")), "{shown}");
    for (invariant, says) in [
        ("e == 0", "cannot compare enum `Mode` with a value"),
        (
            "e == Other::X",
            "cannot compare enum `Mode` with enum `Other`",
        ),
        ("e < Mode::B", "support only `==` and `!=`"),
        ("e", "expected a scalar value, found enum `Mode`"),
    ] {
        rejects(
            &format!(
                "acc: u32\nfn run() {{\n  with {{ let e = mv }} do {{\n    local i: u32 = 0 {{\n      from i == 0 invariant {invariant} {{ acc += 1 }} loop {{ i += 1 }} until i == 3\n    }} delocal i = 3\n  }}\n}}"
            ),
            Code::TypeMismatch,
            says,
        );
    }
}

#[test]
fn contract_enums_reject_other_types_and_operators() {
    for (side, cond, says) in [
        (
            "requires",
            "mv == Other::X",
            "cannot compare enum `Mode` with enum `Other`",
        ),
        (
            "requires",
            "Other::X == mv",
            "cannot compare enum `Mode` with enum `Other`",
        ),
        (
            "requires",
            "mv == 1",
            "cannot compare enum `Mode` with a value that is not a `Mode`",
        ),
        (
            "requires",
            "1 == mv",
            "cannot compare enum `Mode` with a value that is not a `Mode`",
        ),
        ("requires", "mv == x", "cannot compare enum `Mode`"),
        ("requires", "mv == M.1", "cannot compare enum `Mode`"),
        ("requires", "mv == mv.tag", "cannot compare enum `Mode`"),
        ("requires", "s.mode == 1", "cannot compare enum `Mode`"),
        (
            "requires",
            "s.inner.mode == x",
            "cannot compare enum `Mode`",
        ),
        ("requires", "mv < Mode::B", "support only `==` and `!=`"),
        ("requires", "mv <= Mode::B", "support only `==` and `!=`"),
        ("requires", "mv > mv2", "support only `==` and `!=`"),
        ("requires", "mv + 1 == 2", "support only `==` and `!=`"),
        ("requires", "mv ^ mv2 == 0", "support only `==` and `!=`"),
        ("requires", "mv && x < 3", "support only `==` and `!=`"),
        ("requires", "s.mode < Mode::B", "support only `==` and `!=`"),
        ("requires", "-mv == 0", "expected a scalar value"),
        ("requires", "~mv == 0", "expected a scalar value"),
        ("requires", "!mv", "expected a scalar value"),
        ("ensures", "old(mv) == 1", "cannot compare enum `Mode`"),
        (
            "ensures",
            "old(mv) == Other::X",
            "cannot compare enum `Mode` with enum `Other`",
        ),
        ("ensures", "old(mv) + 1 == 2", "support only `==` and `!=`"),
        ("ensures", "old(mv) < Mode::B", "support only `==` and `!=`"),
        ("ensures", "old(s.mode) == 1", "cannot compare enum `Mode`"),
        ("ensures", "old(mv) < mv", "support only `==` and `!=`"),
    ] {
        rejects(
            &format!("fn f() {side} {cond} {{}}"),
            Code::TypeMismatch,
            says,
        );
    }
}

#[test]
fn contract_enums_reject_bare_clauses_and_measures() {
    let says = "expected a scalar value, found enum `Mode`";
    for proc in [
        "fn f() requires mv {}",
        "fn f() requires (mv) {}",
        "fn f() requires s.mode {}",
        "fn f() requires s.inner.mode {}",
        "fn f() ensures old(mv) {}",
        "fn f() ensures old(s.mode) {}",
        "fn f(e: &Mode) requires e {}",
    ] {
        rejects(proc, Code::TypeMismatch, says);
    }
    for measure in ["mv", "old(mv)", "s.mode"] {
        rejects(
            &format!(
                "acc: u32\nfn run() {{\n  local i: u32 = 0 {{\n    from i == 0 decreases {measure} {{ acc += 1 }} loop {{ i += 1 }} until i == 3\n  }} delocal i = 3\n}}"
            ),
            Code::TypeMismatch,
            says,
        );
    }
}

#[test]
fn contract_enums_keep_nominal_rules_in_wide_contracts() {
    for (side, cond, says) in [
        ("requires", "mv == w64", "cannot compare enum `Mode`"),
        ("requires", "w64 == mv", "cannot compare enum `Mode`"),
        ("requires", "mv == i64v", "cannot compare enum `Mode`"),
        ("requires", "mv == BIG", "cannot compare enum `Mode`"),
        ("requires", "mv == 5000000000", "cannot compare enum `Mode`"),
        (
            "requires",
            "mv == 1 && w64 < 9",
            "cannot compare enum `Mode`",
        ),
        (
            "requires",
            "mv == Other::X && w64 < 9",
            "cannot compare enum `Mode` with enum `Other`",
        ),
        (
            "requires",
            "mv < Mode::B && w64 < 9",
            "support only `==` and `!=`",
        ),
        ("requires", "mv && w64 < 9", "support only `==` and `!=`"),
        ("requires", "w64 < 9 && !mv", "expected a scalar value"),
        ("ensures", "old(mv) == w64", "cannot compare enum `Mode`"),
        (
            "ensures",
            "old(mv) < mv && w64 < 9",
            "support only `==` and `!=`",
        ),
        (
            "ensures",
            "old(mv) == 1 && w64 == old(w64)",
            "cannot compare enum `Mode`",
        ),
    ] {
        rejects(
            &format!("fn f() {side} {cond} {{}}"),
            Code::TypeMismatch,
            says,
        );
    }
    for (side, wide, narrow) in [
        (
            "requires",
            "mv == Mode::A && w64 < 9",
            "mv.tag == 0 && w64 < 9",
        ),
        ("requires", "mv == M.0 && w64 < 9", "mv.tag == 1 && w64 < 9"),
        (
            "requires",
            "s.mode == mv2 && w64 < BIG",
            "s.mode.tag == mv2.tag && w64 < BIG",
        ),
        (
            "ensures",
            "mv == old(mv) && w64 == old(w64)",
            "mv.tag == old(mv.tag) && w64 == old(w64)",
        ),
        (
            "ensures",
            "old(mv) != Mode::B && w64 == old(w64)",
            "old(mv.tag) != 1 && w64 == old(w64)",
        ),
    ] {
        assert_eq!(
            clause(&format!("fn f() {side} {wide} {{}}")),
            clause(&format!("fn f() {side} {narrow} {{}}")),
            "{wide}"
        );
    }
}

#[test]
fn contract_enums_keep_tagged_enums_rejected() {
    for proc in [
        "fn f() requires tagged_v == Tagged::Off {}",
        "fn f() requires Tagged::Off == tagged_v {}",
        "fn f() requires tagged_v == tagged_v {}",
        "fn f() requires tagged_v == mv {}",
        "fn f() requires tagged_v {}",
        "fn f() ensures old(tagged_v) == Tagged::Off {}",
        "fn f() ensures tagged_v == old(tagged_v) {}",
        "fn f() requires s.tagged == Tagged::Off {}",
        "fn f() ensures old(s.tagged) == Tagged::Off {}",
        "fn f() requires tagged_v == Tagged::Off && w64 < 9 {}",
        "fn f(t: &Tagged) requires t == Tagged::Off {}",
        "fn f() requires s == s {}",
    ] {
        let errors = errors(proc);
        assert!(
            errors
                .iter()
                .any(|e| matches!(e.code, Code::StructKind | Code::TypeMismatch)),
            "{proc}\n{errors:?}"
        );
    }
    read("fn f() requires tagged_v.tag == Tagged::Off ensures old(tagged_v.tag) == 0 {}");
}

#[test]
fn contract_enums_keep_old_placement_and_scope_rules() {
    for proc in [
        "fn f() requires old(mv) == Mode::A {}",
        "fn f() requires mv == old(mv) {}",
        "fn f() requires old(s.mode) == Mode::A {}",
        "fn f() requires old(mv) == Mode::A && w64 < 9 {}",
    ] {
        rejects(proc, Code::MisplacedOld, "`old` in a `requires` clause");
    }
    rejects(
        "fn f() ensures old(M.0) == mv {}",
        Code::MisplacedOld,
        "`old` of a `const`",
    );
    for proc in [
        "fn f(v: &mut u32) requires mv == Mode::A {}",
        "fn f(v: &mut u32) ensures old(mv) == Mode::A {}",
        "fn f(v: &mut u32) ensures mv == old(mv) {}",
        "fn f(v: &mut u32) requires s.mode == Mode::A {}",
        "fn f(v: &mut u32) ensures s.inner.mode == old(s.inner.mode) {}",
        "fn f(e: &Mode) requires e == mv {}",
        "fn f(v: &mut u64) requires mv == Mode::A && v < 9 {}",
    ] {
        let errors = errors(proc);
        assert!(
            errors
                .iter()
                .all(|e| e.code == Code::ContractScope && e.message.contains("declared word")),
            "{proc}\n{errors:?}"
        );
    }
    rejects(
        "fn f() requires nope == Mode::A {}",
        Code::ContractScope,
        "`nope` is neither a parameter",
    );
    rejects(
        "fn f() ensures old(nope) == Mode::A {}",
        Code::ContractScope,
        "`nope` is neither a parameter",
    );
}

#[test]
fn contract_enums_read_imported_unit_enums() {
    let dir = std::env::temp_dir().join(format!(
        "recant-contract-enums-{}-{}",
        std::process::id(),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos()
    ));
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(
        dir.join("lib.rc"),
        "edition \"2027\"\nenum Mode { A, B }\nstruct Cfg { mode: Mode }\nconst M: (Mode, u8) = (Mode::B, 1)\n",
    )
    .unwrap();
    let main = dir.join("main.rc");
    let head = "edition \"2027\"\nimport \"lib.rc\" as lib\nenum Mode { A, B }\nmv: Mode\nlib_mv: lib::Mode\nlib_cfg: lib::Cfg\n";
    let program = |proc: &str| format!("{head}{proc}\nfn main() {{}}\n");
    let source = program(
        "fn f() requires lib_mv == lib::Mode::B && lib_mv == lib::M.0 ensures lib_mv == old(lib_mv) ensures lib_cfg.mode == old(lib_cfg.mode) && lib_cfg.mode != lib::Mode::A {}\nfn g(e: &lib::Mode) requires e == lib::Mode::A {}",
    );
    let read = parse_file(&main, &source).unwrap_or_else(|e| panic!("{source}\n{e:?}"));
    let clauses = &read.contracts[0].clauses;
    let shown = format!("{:?}", clauses[0].term);
    assert_eq!(shown.matches("Var(\"lib_mv__tag\")").count(), 2, "{shown}");
    assert_eq!(shown.matches("Lit(1)").count(), 2, "{shown}");
    assert_eq!(clauses[1].term, eq(var("lib_mv__tag"), old("lib_mv__tag")));
    assert_eq!(read.contracts[1].clauses[0].term, eq(var("e.tag"), lit(0)));
    for (proc, says) in [
        (
            "fn f() requires lib_mv == Mode::B {}",
            "cannot compare enum `lib::Mode` with enum `Mode`",
        ),
        (
            "fn f() requires mv == lib::Mode::B {}",
            "cannot compare enum `Mode` with enum `lib::Mode`",
        ),
        (
            "fn f() requires lib_mv == mv {}",
            "cannot compare enum `lib::Mode` with enum `Mode`",
        ),
        (
            "fn f() requires mv == lib::M.0 {}",
            "cannot compare enum `Mode` with enum `lib::Mode`",
        ),
        (
            "fn f() ensures old(lib_mv) == Mode::A {}",
            "cannot compare enum `lib::Mode` with enum `Mode`",
        ),
        (
            "fn f() requires lib_cfg.mode == Mode::A {}",
            "cannot compare enum `lib::Mode` with enum `Mode`",
        ),
        (
            "fn f() requires lib_mv == 1 {}",
            "cannot compare enum `lib::Mode` with a value",
        ),
    ] {
        let source = program(proc);
        let errors = parse_file(&main, &source).expect_err(&source);
        clean(&errors, &source);
        assert!(
            errors
                .iter()
                .any(|e| e.code == Code::TypeMismatch && e.message.contains(says)),
            "{source}\n{errors:?}"
        );
    }
    std::fs::remove_dir_all(&dir).unwrap();
}
