#![doc = "Constant records, tuples, arrays, scalar limits and const fn calls in contracts."]
use recant_ast::ast::BinOp;
use recant_ast::contracts::{Contracted, Side, Term};
use recant_ast::diag::Code;
use recant_syntax::contracts::{parse, parse_file};

const HEAD: &str = "edition \"2027\"
struct Inner { limit: u32 }
struct Config { limit: u32, small: u8, big: u64, inner: Inner, weights: [u32; 3] }
struct Row { val: u32 }
enum Mode { A, B }
enum Other { X, Y }
enum Tagged { Off, On(u32) }
const CFG: Config = Config { limit: 100, small: 7, big: 5000000000, inner: Inner { limit: 9 }, weights: [1, 2, 3] }
const BOUNDS: (u32, u32) = (1, 100)
const PAIR: (Inner, u32) = (Inner { limit: 4 }, 2)
const TABLE: [u32; 4] = [10, 20, 30, 40]
const MAT: [[u32; 2]; 2] = [[1, 2], [3, 4]]
const ROWS: [Row; 2] = [Row { val: 5 }, Row { val: 6 }]
const TROWS: [(u32, [u32; 2]); 2] = [(1, [2, 3]), (4, [5, 6])]
const WIDE_TBL: [u64; 2] = [5000000000, 6000000000]
const FLAG = true
const ON: bool = true
const SMALL: u8 = 9
const M: (Mode, u8) = (Mode::B, 1)
const fn limit(n: u32) -> u32 { n * 10 }
const fn step_const(n: u32) -> u32 { n + 1 }
const fn wide_fn(n: u64) -> u64 { n * 5000000000 }
const fn bad(n: u32) -> u32 { 100 / n }
";

fn source(proc: &str) -> String {
    format!("{HEAD}{proc}\nfn main() {{}}\n")
}

fn read(proc: &str) -> Contracted {
    let source = source(proc);
    parse(&source).unwrap_or_else(|e| panic!("{source}\n{e:?}"))
}

fn clause(proc: &str) -> Term {
    let read = read(proc);
    read.contracts[0].clauses[0].term.clone()
}

fn compares(term: &Term, op: BinOp, word: &str, bound: u32) -> bool {
    *term
        == Term::Bin(
            op,
            Box::new(Term::Var(word.into())),
            Box::new(Term::Lit(bound)),
        )
}

fn rejects(proc: &str, code: Code, says: &str) {
    let source = source(proc);
    let errors = parse(&source).expect_err(&source);
    assert!(
        errors
            .iter()
            .any(|e| e.code == code && e.message.contains(says)),
        "{source}\n{errors:?}"
    );
}

#[test]
fn contract_consts_fold_fields_tuples_and_arrays_to_literals() {
    for (bound, value) in [
        ("CFG.limit", 100),
        ("BOUNDS.0", 1),
        ("BOUNDS.1", 100),
        ("CFG.inner.limit", 9),
        ("PAIR.0.limit", 4),
        ("PAIR.1", 2),
        ("TABLE[0]", 10),
        ("TABLE[3]", 40),
        ("MAT[0][1]", 2),
        ("MAT[1][0]", 3),
        ("ROWS[0].val", 5),
        ("ROWS[1].val", 6),
        ("TROWS[0].1[1]", 3),
        ("TROWS[1].0", 4),
        ("CFG.weights[1]", 2),
        ("limit(4)", 40),
        ("step_const(2)", 3),
        ("TABLE.len()", 4),
        ("len(TABLE)", 4),
        ("u32::MAX", u32::MAX),
        ("u32::MIN", 0),
        ("u8::BITS", 8),
        ("u8::BYTES", 1),
        ("u64::BITS", 64),
        ("u64::BYTES", 8),
        ("u32::MAX.wrapping_add(2)", 1),
        ("limit(TABLE[1])", 200),
        ("TABLE[BOUNDS.0]", 20),
    ] {
        let term = clause(&format!("fn f(v: &u32) requires v < {bound} {{}}"));
        assert!(compares(&term, BinOp::Lt, "v", value), "{bound}: {term:?}");
    }
    let term = clause("fn f(v: &u32) requires v < CFG.limit + limit(2) * 2 {}");
    assert!(!format!("{term:?}").contains("CFG"), "{term:?}");
}

#[test]
fn contract_consts_keep_typed_scalar_limits_strict() {
    for (ty, bound, value) in [
        ("u8", "u8::MAX", 255),
        ("u8", "u8::MIN", 0),
        ("u8", "CFG.small", 7),
        ("u8", "M.1", 1),
        ("u8", "SMALL", 9),
        ("u8", "u8::MAX.wrapping_sub(1)", 254),
        ("u16", "u16::MAX", 65535),
    ] {
        let term = clause(&format!("fn f(v: &{ty}) requires v < {bound} {{}}"));
        assert!(compares(&term, BinOp::Lt, "v", value), "{bound}: {term:?}");
    }
    for (ty, bound) in [
        ("i8", "i8::MIN"),
        ("i8", "i8::MAX"),
        ("i16", "i16::MIN"),
        ("i32", "i32::MIN"),
        ("i32", "i32::MAX"),
    ] {
        read(&format!("fn f(v: &{ty}) requires v >=$ {bound} {{}}"));
        rejects(
            &format!("fn f(v: &{ty}) requires v >= {bound} {{}}"),
            Code::TypeMismatch,
            "signed",
        );
    }
    for (ty, bound) in [
        ("u32", "CFG.small"),
        ("u32", "u8::MAX"),
        ("u32", "M.1"),
        ("u32", "SMALL"),
        ("u8", "u16::MAX"),
        ("u32", "i32::MAX"),
        ("u32", "ON"),
        ("u32", "CFG.big"),
        ("u32", "u64::MAX"),
        ("u32", "WIDE_TBL[0]"),
        ("u32", "wide_fn(3)"),
    ] {
        rejects(
            &format!("fn f(v: &{ty}) requires v == {bound} {{}}"),
            Code::TypeMismatch,
            "",
        );
    }
    rejects(
        "fn f(v: &u32) requires v + CFG.limit {}",
        Code::TypeMismatch,
        "condition cannot have type",
    );
}

#[test]
fn contract_consts_fold_booleans_and_unit_enum_fields() {
    assert_eq!(clause("fn f(v: &u32) requires FLAG {}"), Term::Lit(1));
    assert_eq!(clause("fn f(v: &u32) requires ON {}"), Term::Lit(1));
    let term = clause("fn f(v: &u32) requires M.0 == Mode::B && M.1 == 1 {}");
    assert!(!format!("{term:?}").contains("Var"), "{term:?}");
    let rev = clause("fn f(v: &u32) requires Mode::B == M.0 && M.0 != Mode::A {}");
    assert!(!format!("{rev:?}").contains("Var"), "{rev:?}");
    let grouped = clause("fn f(v: &u32) requires (M.0) == Mode::B {}");
    assert!(!format!("{grouped:?}").contains("Var"), "{grouped:?}");
    let variant = clause("fn f(v: &u32) requires v == Mode::B {}");
    assert!(format!("{variant:?}").contains("Var"), "{variant:?}");
    for (body, text) in [
        (
            "fn f(v: &u32) requires v == M.0 {}",
            "cannot compare enum `Mode`",
        ),
        (
            "fn f(v: &u32) requires M.0 == Other::X {}",
            "cannot compare enum `Mode` with enum `Other`",
        ),
        (
            "fn f(v: &u32) requires M.0 == Tagged::Off {}",
            "cannot compare enum `Mode` with enum `Tagged`",
        ),
        (
            "fn f(v: &u32) requires M.0 == 1 {}",
            "cannot compare enum `Mode`",
        ),
        (
            "fn f(v: &u32) requires M.0 < 5 {}",
            "support only `==` and `!=`",
        ),
        (
            "fn f(v: &u32) requires M.0 + 1 == 2 {}",
            "support only `==` and `!=`",
        ),
        (
            "fn f(v: &u32) requires !M.0 {}",
            "expected a scalar value, found enum `Mode`",
        ),
        (
            "fn f(v: &u64) requires v == M.0 {}",
            "cannot compare enum `Mode`",
        ),
    ] {
        rejects(body, Code::TypeMismatch, text);
    }
}

#[test]
fn contract_consts_fold_wide_constants_in_wide_contracts() {
    for bound in [
        "u64::MAX",
        "u64::MIN",
        "CFG.big",
        "WIDE_TBL[0]",
        "WIDE_TBL[1]",
        "wide_fn(3)",
        "CFG.big + WIDE_TBL[1]",
        "u64::MAX.wrapping_sub(1)",
    ] {
        let term = clause(&format!("fn f(v: &u64) requires v <= {bound} {{}}"));
        let shown = format!("{term:?}");
        assert!(shown.contains("Var"), "{bound}: {shown}");
        for name in ["CFG", "WIDE_TBL", "wide_fn"] {
            assert!(!shown.contains(name), "{bound}: {shown}");
        }
    }
    read("fn f(v: &i64) requires v >=$ i64::MIN && v <=$ i64::MAX {}");
    rejects(
        "fn f(v: &i64) requires v >= i64::MIN {}",
        Code::TypeMismatch,
        "signedness",
    );
    assert_ne!(
        clause("fn f(v: &u64) requires v <= CFG.big {}"),
        clause("fn f(v: &u64) requires v <= WIDE_TBL[1] {}")
    );
    assert_eq!(
        clause("fn f(v: &u64) requires v <= CFG.big {}"),
        clause("fn f(v: &u64) requires v <= 5000000000 {}")
    );
    assert_eq!(
        clause("fn f(v: &u64) requires v <= wide_fn(3) {}"),
        clause("fn f(v: &u64) requires v <= 15000000000 {}")
    );
}

#[test]
fn contract_consts_fold_in_ensures_invariant_and_decreases() {
    let source = format!(
        "{HEAD}acc: u32\nfn step(v: &mut u32)\n  requires v <= CFG.limit\n  ensures v == old(v) + step_const(2) * CFG.weights[2]\n  ensures v >= BOUNDS.0 && v <= BOUNDS.1 + TABLE[3]\n{{ v += 9 }}\nfn main() {{\n  local i: u32 = 0 {{\n    from i == 0 invariant i <= CFG.weights[2] invariant i < TABLE[0] decreases TABLE.len() - 1 - i {{ acc += TABLE[0] }} loop {{ i += 1 }} until i == CFG.weights[2]\n  }} delocal i = CFG.weights[2]\n}}\n"
    );
    let read = parse(&source).unwrap_or_else(|e| panic!("{source}\n{e:?}"));
    let contract = &read.contracts[0];
    let sides: Vec<Side> = contract.clauses.iter().map(|c| c.side).collect();
    assert_eq!(sides, [Side::Requires, Side::Ensures, Side::Ensures]);
    let spec = read.loops["main"][0].as_ref().unwrap();
    assert_eq!(spec.invariants.len(), 2);
    assert!(
        format!("{:?}", spec.invariants[0]).contains("Lit(3)"),
        "{spec:?}"
    );
    assert!(
        format!("{:?}", spec.invariants[1]).contains("Lit(10)"),
        "{spec:?}"
    );
    let shown = format!("{:?} {spec:?}", contract.clauses);
    for name in ["CFG", "TABLE", "BOUNDS", "step_const", "limit"] {
        assert!(!shown.contains(name), "{shown}");
    }
    let Some(Term::Bin(BinOp::Sub, bound, _)) = &spec.decreases else {
        panic!("{spec:?}");
    };
    assert_eq!(
        **bound,
        Term::Bin(BinOp::Sub, Box::new(Term::Lit(4)), Box::new(Term::Lit(1)))
    );
    for clause in [
        "invariant i <= TABLE[9]",
        "decreases TABLE[9] - i",
        "invariant i <= CFG",
        "decreases CFG.weights - i",
        "invariant i <= TABLE[i]",
        "decreases old(CFG.limit) - i",
        "invariant i <= CFG.small",
    ] {
        let bad = source.replace("invariant i < TABLE[0]", clause);
        assert!(parse(&bad).is_err(), "{clause}");
    }
}

#[test]
fn contract_consts_fold_in_generic_procedures() {
    let read = read(
        "x: u32\nfn scaled<const N: u32>(v: &u32) requires v < TABLE[N - 1] && v <= CFG.limit {}\nfn run() { cant scaled::<4>(&x); cant scaled::<1>(&x) }",
    );
    let shown = format!("{:?}", read.contracts);
    assert!(
        shown.contains("Lit(40)") && shown.contains("Lit(10)"),
        "{shown}"
    );
    assert!(shown.contains("Lit(100)"), "{shown}");
    rejects(
        "x: u32\nfn scaled<const N: u32>(v: &u32) requires v < TABLE[N] {}\nfn run() { cant scaled::<4>(&x) }",
        Code::ArraySize,
        "out of bounds",
    );
}

#[test]
fn contract_consts_fold_imported_constants() {
    let dir = std::env::temp_dir().join(format!(
        "recant-contract-consts-{}-{}",
        std::process::id(),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos()
    ));
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(
        dir.join("lib.rc"),
        "edition \"2027\"\nenum Mode { A, B }\nstruct Config { limit: u32, big: u64 }\nconst CFG: Config = Config { limit: 100, big: 5000000000 }\nconst BOUNDS: (u32, u32) = (1, 100)\nconst TABLE: [u32; 4] = [10, 20, 30, 40]\nconst M: (Mode, u8) = (Mode::B, 1)\nconst SMALL: u8 = 9\nconst fn limit(n: u32) -> u32 { n * 10 }\n",
    )
    .unwrap();
    let main = dir.join("main.rc");
    for (alias, prefix) in [("", ""), (" as lib", "lib::")] {
        for (ty, bound, shown) in [
            ("u32", "CFG.limit", "Lit(100)"),
            ("u32", "BOUNDS.1", "Lit(100)"),
            ("u32", "TABLE[0]", "Lit(10)"),
            ("u32", "limit(4)", "Lit(40)"),
            ("u64", "CFG.big", "Lit(705032704)"),
        ] {
            let source = format!(
                "edition \"2027\"\nimport \"lib.rc\"{alias}\nfn f(v: &{ty}) requires v <= {prefix}{bound} {{}}\nfn main() {{}}\n"
            );
            let read = parse_file(&main, &source).unwrap_or_else(|e| panic!("{source}\n{e:?}"));
            let term = format!("{:?}", read.contracts[0].clauses[0].term);
            assert!(term.contains(shown), "{source}\n{term}");
        }
        let source = format!(
            "edition \"2027\"\nimport \"lib.rc\"{alias}\nfn f(v: &u32) requires v <= {prefix}TABLE[4] {{}}\nfn main() {{}}\n"
        );
        let errors = parse_file(&main, &source).expect_err(&source);
        assert!(
            errors.iter().any(|e| e.code == Code::ArraySize),
            "{errors:?}"
        );
        let ok = format!(
            "edition \"2027\"\nimport \"lib.rc\"{alias}\nfn f(v: &u8) requires v == {prefix}SMALL && {prefix}M.0 == {prefix}Mode::B {{}}\nfn main() {{}}\n"
        );
        parse_file(&main, &ok).unwrap_or_else(|e| panic!("{ok}\n{e:?}"));
        for (body, text) in [
            (
                format!(
                    "edition \"2027\"\nimport \"lib.rc\"{alias}\nfn f(v: &u32) requires v == {prefix}M.0 {{}}\nfn main() {{}}\n"
                ),
                "cannot compare enum",
            ),
            (
                format!(
                    "edition \"2027\"\nimport \"lib.rc\"{alias}\nfn f(v: &u32) requires v == {prefix}SMALL {{}}\nfn main() {{}}\n"
                ),
                "cannot compare",
            ),
        ] {
            let errors = parse_file(&main, &body).expect_err(&body);
            assert!(
                errors
                    .iter()
                    .any(|e| e.code == Code::TypeMismatch && e.message.contains(text)),
                "{body}\n{errors:?}"
            );
        }
    }
    let cross = "edition \"2027\"\nimport \"lib.rc\" as lib\nenum Mode { A, B }\nfn f(v: &u32) requires lib::M.0 == Mode::B {}\nfn main() {}\n";
    let errors = parse_file(&main, cross).expect_err(cross);
    assert!(
        errors
            .iter()
            .any(|e| e.code == Code::TypeMismatch && e.message.contains("cannot compare enum")),
        "{errors:?}"
    );
    std::fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn contract_consts_reject_bad_indices_shapes_and_calls() {
    for bound in [
        "TABLE[99]",
        "TABLE[4]",
        "MAT[2][0]",
        "MAT[0][2]",
        "CFG.weights[3]",
        "ROWS[2].val",
    ] {
        let source = source(&format!("fn f(v: &u32) requires v < {bound} {{}}"));
        let errors = parse(&source).expect_err(&source);
        assert!(
            errors.iter().any(|e| e.message.contains("out of bounds")),
            "{source}\n{errors:?}"
        );
    }
    rejects(
        "fn f(v: &u64) requires v < WIDE_TBL[2] {}",
        Code::ArraySize,
        "out of bounds",
    );
    for (bound, found) in [
        ("CFG", "a constant record or tuple"),
        ("CFG.inner", "a constant record or tuple"),
        ("BOUNDS", "a constant record or tuple"),
        ("TABLE", "a constant array"),
        ("MAT[0]", "a constant array"),
        ("ROWS[0]", "a constant record or tuple"),
        ("CFG.weights", "a constant array"),
    ] {
        rejects(
            &format!("fn f(v: &u32) requires v == {bound} {{}}"),
            Code::InvalidConst,
            found,
        );
    }
    rejects(
        "fn f(v: &u64) requires v == CFG {}",
        Code::InvalidConst,
        "a constant record or tuple",
    );
    for bound in ["CFG.nope", "BOUNDS.7", "ROWS[0].nope"] {
        rejects(
            &format!("fn f(v: &u32) requires v < {bound} {{}}"),
            Code::InvalidConst,
            "unknown constant field",
        );
    }
    for bound in [
        "TABLE[i]",
        "MAT[i][0]",
        "ROWS[i].val",
        "CFG.weights[i]",
        "limit(i)",
        "TROWS[i].1[0]",
    ] {
        rejects(
            &format!("fn f(v: &u32, i: &u32) requires v < {bound} {{}}"),
            Code::InvalidConst,
            "closed constant expression",
        );
    }
    rejects(
        "fn f(v: &u64, i: &u32) requires v < WIDE_TBL[i] {}",
        Code::InvalidConst,
        "closed constant expression",
    );
    rejects(
        "fn f(v: &u32) requires v < bad(0) {}",
        Code::InvalidConst,
        "division or remainder by zero",
    );
    rejects(
        "fn f(v: &u32) requires v < limit(1, 2) {}",
        Code::InvalidConst,
        "",
    );
}

#[test]
fn contract_consts_keep_old_restrictions() {
    for inner in ["CFG.limit", "BOUNDS.0", "TABLE[0]", "ROWS[0].val", "CFG"] {
        rejects(
            &format!("fn f(v: &u32) ensures v <= old({inner}) {{}}"),
            Code::MisplacedOld,
            "`old` of a `const`",
        );
    }
    rejects(
        "fn f(v: &u64) ensures v <= old(CFG.big) {}",
        Code::MisplacedOld,
        "`old` of a `const`",
    );
    rejects(
        "fn f(v: &u32) requires old(v) <= CFG.limit {}",
        Code::MisplacedOld,
        "`old` in a `requires` clause",
    );
    assert!(parse(&source("fn f(v: &u32) ensures v <= old(limit(4)) {}")).is_err());
    assert!(parse(&source("fn f(v: &u32) ensures v <= old(u32::MAX) {}")).is_err());
    assert!(parse(&source("fn f(v: &u32) ensures v <= old(v + CFG.limit) {}")).is_err());
    read("fn f(v: &mut u32) requires v < CFG.limit ensures v == old(v) + BOUNDS.0 { v += 1 }");
}

#[test]
fn contract_consts_respect_parameters_and_statement_forms() {
    let term = clause("struct Box { limit: u32 }\nfn f(v: &u32, c: &Box) requires v <= c.limit {}");
    assert!(
        format!("{term:?}").contains("c.limit") || format!("{term:?}").matches("Var").count() == 2,
        "{term:?}"
    );
    rejects(
        "fn f(v: &u32) requires v = CFG.limit {}",
        Code::ContractEffect,
        "write `x == e`",
    );
    rejects(
        "fn f(v: &u32) requires v <= NOPE.limit {}",
        Code::ContractScope,
        "NOPE",
    );
}
