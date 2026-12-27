//! The code table: one row per code, in the order of the codes; stable,
//! distinct identifiers; each code in the family of the phase that reports
//! it; and spec/lang/DIAGNOSTICS.md written from the table.

use recant_ast::diag::{CODES, Code};

use recant_ast::check::check;
use recant_ast::diag::Kind;
use recant_syntax::lexer::lex;
use recant_syntax::parse;
use recant_syntax::parse_checked;
use recant_syntax::render::codes_markdown;
use std::collections::BTreeSet;

#[test]
fn rows_are_in_code_order_and_identifiers_are_distinct() {
    for (i, row) in CODES.iter().enumerate() {
        assert_eq!(row.code as usize, i, "{row:?}");
        assert_eq!(row.code.info(), row);
        assert!(!row.meaning.is_empty() && !row.name.is_empty());
    }
    let ids: BTreeSet<String> = CODES.iter().map(|r| r.code.id()).collect();
    let names: BTreeSet<&str> = CODES.iter().map(|r| r.name).collect();
    assert_eq!((ids.len(), names.len()), (CODES.len(), CODES.len()));
    // the numbers of a family are 1, 2, ...
    for kind in [
        Kind::Lexical,
        Kind::Syntax,
        Kind::WellFormed,
        Kind::Secret,
        Kind::Charge,
        Kind::Energy,
        Kind::Limit,
        Kind::Edition,
        Kind::Visibility,
        Kind::Effect,
        Kind::Generic,
        Kind::Trait,
        Kind::Spatial,
    ] {
        let numbers: Vec<u16> = CODES
            .iter()
            .filter(|r| r.kind == kind)
            .map(|r| r.number)
            .collect();
        let want: Vec<u16> = (1..=u16::try_from(numbers.len()).unwrap_or_default()).collect();
        assert_eq!(numbers, want, "{kind:?}");
    }
}

/// The diagnostics of each phase, from real mistakes, are in its family.
#[test]
fn each_phase_reports_its_family() {
    let path = format!(
        "{}/../../spec/lang/examples/call_swap.rc",
        env!("CARGO_MANIFEST_DIR")
    );
    let src = std::fs::read_to_string(path).expect("example");
    let lexical = lex(&src.replacen("  x0 += x1", "  x0 += 0x1z @ 18446744073709551616", 1));
    assert_eq!(lexical.errors.len(), 3);
    assert!(
        lexical
            .errors
            .iter()
            .all(|d| d.code.kind() == Kind::Lexical)
    );
    let syntax = parse(
        &src.replacen("fi x0", "x0", 1)
            .replacen("  call p", "  call", 1),
    );
    let syntax = syntax.expect_err("syntax errors");
    assert_eq!(syntax.len(), 2);
    assert!(syntax.iter().all(|d| d.code.kind() == Kind::Syntax));
    let deep = parse_checked(&src.replacen(
        "    x1 += 1",
        &format!("    x1 += {}1", "!".repeat(2000)),
        1,
    ));
    assert_eq!(deep.expect_err("too deep")[0].code, Code::TooDeep);
    assert_eq!(Code::TooDeep.kind(), Kind::Syntax);
    let bad = src
        .replacen("x0 x1", "x0 x1 x0", 1)
        .replacen("procedure main", "procedure p", 1)
        .replacen(
            "\n  x0 <=> x1",
            "\n  x0 <=> x0;\n  x2 += x0;\n  x1 += x1;\n  call q",
            1,
        );
    let p = parse(&bad).expect("parses");
    let wf = check(&p).err().expect("violations");
    let codes: Vec<Code> = wf.iter().map(|d| d.code).collect();
    assert!(
        wf.iter().all(|d| d.code.kind() == Kind::WellFormed),
        "{codes:?}"
    );
    assert_eq!(
        codes,
        [
            Code::Duplicate,
            Code::Duplicate,
            Code::NoMain,
            Code::SelfSwap,
            Code::Undeclared,
            Code::SelfUpdate,
            Code::UnknownProcedure
        ]
    );
    assert_eq!(Code::TooMany.kind(), Kind::Limit);
}

#[test]
fn diagnostics_md_is_written_from_the_table() {
    let path = format!(
        "{}/../../spec/lang/DIAGNOSTICS.md",
        env!("CARGO_MANIFEST_DIR")
    );
    let md = std::fs::read_to_string(path).expect("spec/lang/DIAGNOSTICS.md");
    assert_eq!(md, codes_markdown(), "stale: run scripts/generate/all.sh");
    for row in CODES {
        assert!(md.contains(&format!("| `{}` | `{}` |", row.code.id(), row.name)));
    }
}
