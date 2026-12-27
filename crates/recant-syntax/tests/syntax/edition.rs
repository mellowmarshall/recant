use crate::check_harness::TempDir;
use recant_ast::diag::{CODES, Code};
use recant_ast::lower::lower;
use recant_ast::span::Span;
use recant_syntax::contracts;
use recant_syntax::edition::{DEFAULT_EDITION, EDITIONS, is_supported, lookup};
use recant_syntax::laws::{LAWS, Status};
use recant_syntax::parse;
use recant_syntax::parse_file_checked;

const EXAMPLE: &str = include_str!("../../../../spec/lang/examples/scoped/loop_inductive.rc");
const HEADER: &str = "edition \"2026\"\n";

#[test]
fn l12_is_enforced_and_every_law_has_an_implementation() {
    let law = LAWS.iter().find(|law| law.id == "L12").unwrap();
    assert_eq!(law.status, Status::Enforced);
    assert_eq!(law.codes, [Code::UnknownEdition]);
    assert_eq!(
        LAWS.iter()
            .filter(|law| law.status == Status::Enforced)
            .count(),
        8
    );
    assert_eq!(
        LAWS.iter()
            .filter(|law| law.status == Status::Partial)
            .count(),
        5
    );
    assert!(LAWS.iter().all(|law| law.status != Status::Planned));
}

#[test]
fn the_example_defaults_to_2026_and_erases_the_explicit_declaration() {
    let plain = EXAMPLE.replacen(HEADER, "", 1);
    assert_ne!(plain, EXAMPLE);
    assert_eq!(DEFAULT_EDITION, "2026");
    assert_eq!(lookup(DEFAULT_EDITION), EDITIONS.first());
    assert!(is_supported(DEFAULT_EDITION));
    for source in [EXAMPLE, plain.as_str()] {
        assert_eq!(contracts::parse(source).unwrap().edition, DEFAULT_EDITION);
    }
    let explicit = parse(EXAMPLE).unwrap();
    let omitted = parse(&plain).unwrap();
    assert_eq!(explicit.unspanned(), omitted.unspanned());
    assert_eq!(lower(&explicit).unwrap(), lower(&omitted).unwrap());
}

#[test]
fn unsupported_editions_point_to_the_literal_and_list_the_supported_editions() {
    for name in ["2025", "2099", ""] {
        assert!(!is_supported(name));
        let literal = format!("{name:?}");
        let source = EXAMPLE.replacen("\"2026\"", &literal, 1);
        let start = source.find(&literal).unwrap();
        let diagnostics = parse(&source).unwrap_err();
        let [diagnostic] = diagnostics.as_slice() else {
            panic!("{diagnostics:?}");
        };
        assert_eq!(diagnostic.code, Code::UnknownEdition);
        assert_eq!(diagnostic.span, Span::new(start, start + literal.len()));
        assert_eq!(diagnostic.expected, ["2026", "2027", "2028"]);
    }

    for future in [
        "edition \"2099\"\nprocedure main\n  x == 1",
        "edition \"2099\"\n@future\nprocedure main\n  skip",
    ] {
        let diagnostics = parse(future).unwrap_err();
        let [diagnostic] = diagnostics.as_slice() else {
            panic!("{diagnostics:?}");
        };
        assert_eq!(diagnostic.code, Code::UnknownEdition);
        assert_eq!(diagnostic.span, Span::new(8, 14));
        assert_eq!(diagnostic.expected, ["2026", "2027", "2028"]);
    }
}

#[test]
fn the_declaration_must_be_first_and_may_appear_only_once() {
    let after_decl = EXAMPLE
        .replacen(HEADER, "", 1)
        .replace("procedure sum_to", "edition \"2026\"\nprocedure sum_to");
    let inside_proc = EXAMPLE.replace(
        "  requires n < 65536",
        "  edition \"2026\"\n  requires n < 65536",
    );
    for source in [
        format!("{HEADER}{EXAMPLE}"),
        format!("import \"lib.rc\"\n{EXAMPLE}"),
        after_decl,
        inside_proc,
    ] {
        let diagnostics = parse(&source).unwrap_err();
        assert_eq!(diagnostics[0].code, Code::Syntax, "{diagnostics:?}");
    }
}

#[test]
fn edition_is_still_a_valid_identifier() {
    let source = format!("{HEADER}edition\nprocedure main\n  edition += 1");
    let program = recant_syntax::parse_checked(&source).unwrap();
    assert_eq!(program.vars[0].text, "edition");
    assert_eq!(
        &source[program.vars[0].span.start..program.vars[0].span.end],
        "edition"
    );
}

#[test]
fn modules_import_each_other_across_editions() {
    let dir = TempDir::new("mixed-editions");
    dir.write(
        "old.rc",
        "edition \"2026\"\nprocedure bump(&mut u32 n) n += 2",
    );
    dir.write(
        "new.rc",
        "edition \"2027\";\nimport \"old.rc\";\nfn add(n: &mut u32) { cant bump(&mut n) }",
    );
    let old = "edition \"2026\"\nimport \"new.rc\"\nu32 n\nprocedure main call add(&mut n)";
    let modern = "edition \"2027\";\nimport \"new.rc\";\nn: u32;\nfn main() { cant add(&mut n) }";
    let old_path = dir.write("legacy_main.rc", old);
    let new_path = dir.write("modern_main.rc", modern);
    let parse_pinned = |path: &std::path::Path, src: &str, edition: &str| {
        dir.write(
            "recant.toml",
            &format!("[package]\nname = \"mixed\"\nversion = \"0.1.0\"\nedition = {edition:?}"),
        );
        parse_file_checked(path, src).unwrap().unspanned()
    };
    assert_eq!(
        parse_pinned(&old_path, old, "2026"),
        parse_pinned(&new_path, modern, "2027")
    );
}

#[test]
fn modern_keywords_remain_legacy_identifiers() {
    for spelling in ["fn", "cant", "recant", "in"] {
        let var = format!("edition \"2026\"\n{spelling}\nprocedure main {spelling} += 1");
        let proc = format!("procedure {spelling} skip\nprocedure main call {spelling}");
        recant_syntax::parse_checked(&var).unwrap();
        recant_syntax::parse_checked(&proc).unwrap();
    }
    for modern in [
        "fn main() {}",
        "procedure main cant main()",
        "procedure main recant main()",
        "procedure main for i in 0..2 { skip }",
    ] {
        assert_eq!(
            parse(&format!("{HEADER}{modern}")).unwrap_err()[0].code,
            Code::Syntax
        );
    }
}

#[test]
fn each_imported_module_validates_its_own_edition() {
    let dir = TempDir::new("edition");
    let root = format!("{HEADER}import \"lib.rc\"\nx\nprocedure main\n  call bump(x)");
    let path = dir.write("main.rc", &root);
    let library = "import \"constants.rc\"\nprocedure bump(x)\n  x += STEP";
    dir.write("lib.rc", &format!("{HEADER}{library}"));
    dir.write("constants.rc", "const STEP = 1");
    let explicit = parse_file_checked(&path, &root).unwrap();
    dir.write("lib.rc", library);
    dir.write("constants.rc", &format!("{HEADER}const STEP = 1"));
    assert_eq!(parse_file_checked(&path, &root).unwrap(), explicit);

    for (file, body) in [("lib.rc", library), ("constants.rc", "const STEP = 1")] {
        for name in ["2025", "2099", ""] {
            dir.write(file, &format!("edition {name:?}\n{body}"));
            let diagnostics = parse_file_checked(&path, &root).unwrap_err();
            let [diagnostic] = diagnostics.as_slice() else {
                panic!("{diagnostics:?}");
            };
            assert_eq!(diagnostic.code, Code::UnknownEdition);
            assert_eq!(diagnostic.expected, ["2026", "2027", "2028"]);
            assert_eq!(
                &root[diagnostic.span.start..diagnostic.span.end],
                "import \"lib.rc\""
            );
            assert!(diagnostic.message.contains(&format!("`{file}` (1:9)")));
        }
        dir.write(file, body);
    }

    dir.write(
        "a.rc",
        "import \"b.rc\"\nimport \"c.rc\"\nprocedure bump(x)\n  x += STEP",
    );
    dir.write("b.rc", "import \"bad.rc\"");
    dir.write("c.rc", "import \"bad.rc\"");
    dir.write("bad.rc", "edition \"2099\"\nconst STEP = 1");
    let diamond_root = format!("{HEADER}import \"a.rc\"\nx\nprocedure main\n  call bump(x)");
    let diamond_path = dir.write("diamond.rc", &diamond_root);
    let diagnostics = parse_file_checked(&diamond_path, &diamond_root).unwrap_err();
    let [diagnostic] = diagnostics.as_slice() else {
        panic!("expected a single deduplicated R-EDT-001: {diagnostics:?}");
    };
    assert_eq!(diagnostic.code, Code::UnknownEdition);
    assert!(diagnostic.message.contains("`bad.rc` (1:9)"));
}

#[test]
fn diagnostic_identifiers_and_names_are_permanent() {
    let baseline = [
        (Code::BadCharacter, "R-LEX-001", "bad-character"),
        (Code::BadLiteral, "R-LEX-002", "bad-literal"),
        (Code::Syntax, "R-SYN-001", "syntax"),
        (Code::TooDeep, "R-SYN-002", "too-deep"),
        (Code::Duplicate, "R-WF-001", "duplicate"),
        (Code::NoMain, "R-WF-002", "no-main"),
        (Code::Undeclared, "R-WF-003", "undeclared"),
        (Code::SelfUpdate, "R-WF-004", "self-update"),
        (Code::SelfSwap, "R-WF-005", "self-swap"),
        (Code::UnknownProcedure, "R-WF-006", "unknown-procedure"),
        (Code::Shadow, "R-WF-007", "shadow"),
        (Code::UnmatchedDelocal, "R-WF-008", "unmatched-delocal"),
        (Code::IndexWrite, "R-WF-009", "index-write"),
        (Code::ForBounds, "R-WF-010", "for-bounds"),
        (Code::WrongArity, "R-WF-011", "wrong-arity"),
        (Code::AliasedArgument, "R-WF-012", "aliased-argument"),
        (Code::ParamRecursion, "R-WF-013", "param-recursion"),
        (Code::ArraySize, "R-WF-014", "array-size"),
        (Code::RawMemoryMix, "R-WF-015", "raw-memory-mix"),
        (Code::ArrayKind, "R-WF-016", "array-kind"),
        (Code::InvalidConst, "R-WF-017", "invalid-const"),
        (Code::UnknownStruct, "R-WF-018", "unknown-struct"),
        (Code::UnknownField, "R-WF-019", "unknown-field"),
        (Code::StructKind, "R-WF-020", "struct-kind"),
        (Code::ContractScope, "R-WF-021", "contract-scope"),
        (Code::ContractEffect, "R-WF-022", "contract-effect"),
        (Code::MisplacedOld, "R-WF-023", "misplaced-old"),
        (Code::MemoryRead, "R-WF-024", "memory-read"),
        (Code::Import, "R-WF-025", "import"),
        (Code::IfConditionWrite, "R-WF-026", "if-condition-write"),
        (Code::TypeMismatch, "R-WF-027", "type-mismatch"),
        (Code::WithUncompute, "R-WF-028", "with-uncompute"),
        (Code::EnumDefinition, "R-WF-029", "enum-definition"),
        (Code::MatchPattern, "R-WF-030", "match-pattern"),
        (Code::SecretControl, "R-SEC-001", "secret-control"),
        (Code::SecretAddress, "R-SEC-002", "secret-address"),
        (Code::SecretOperation, "R-SEC-003", "secret-operation"),
        (Code::SecretFlow, "R-SEC-004", "secret-flow"),
        (Code::ParkedAccess, "R-CHG-001", "parked-access"),
        (Code::WakeLive, "R-CHG-002", "wake-live"),
        (Code::WakeMode, "R-CHG-003", "wake-mode"),
        (Code::ParkParked, "R-CHG-004", "park-parked"),
        (Code::JoinFlags, "R-CHG-005", "join-flags"),
        (Code::LoopFlags, "R-CHG-006", "loop-flags"),
        (Code::CallFlags, "R-CHG-007", "call-flags"),
        (Code::EndParked, "R-CHG-008", "end-parked"),
        (Code::StatementEvents, "R-NRG-001", "statement-events"),
        (Code::Unbounded, "R-NRG-002", "unbounded"),
        (Code::OverBudget, "R-NRG-003", "over-budget"),
        (Code::ThermodynamicLoss, "R-NRG-004", "thermodynamic-loss"),
        (Code::TooMany, "R-LIM-001", "too-many"),
        (Code::UnknownEdition, "R-EDT-001", "unknown-edition"),
    ];
    assert!(CODES.len() >= baseline.len());
    for (actual, (code, id, name)) in CODES.iter().zip(baseline) {
        assert_eq!(
            (actual.code, actual.code.id().as_str(), actual.name),
            (code, id, name)
        );
    }
    let mut next = std::collections::BTreeMap::new();
    for row in CODES {
        let number = next.entry(row.kind).or_insert(1);
        assert_eq!(row.number, *number, "{}", row.code.id());
        *number += 1;
    }
}
