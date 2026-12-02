//! `#[deny(thermodynamic_loss)]` (#52, #1015) on the real example
//! `scoped/signed.rc`, which puts its `main` under it: the reader names the
//! procedure at its name, erases the attribute (the program, its print and
//! its core terms are those of the source without it), keeps the
//! procedure's span from `procedure`; any other attribute (naming the two
//! the reader knows, `budget_attrs` tests the other), a malformed one and
//! one after the header are syntax errors at the exact place.

use recant_syntax::attrs::{BUDGET_FORM, DENY_LOSS};
use recant_syntax::contracts;
use recant_syntax::diag::Code;
use recant_syntax::lower::lower;
use recant_syntax::print::print;
use recant_syntax::span::Lines;
use recant_syntax::{parse, parse_checked};

fn signed() -> String {
    let path = format!(
        "{}/../../spec/lang/examples/scoped/signed.rc",
        env!("CARGO_MANIFEST_DIR")
    );
    std::fs::read_to_string(path).expect("signed.rc")
}

/// `src` with its attribute line (not the comment that names it) as
/// `line`.
fn with_line(src: &str, line: &str) -> String {
    let attr = format!("\n{DENY_LOSS}\nprocedure main\n");
    assert_eq!(src.matches(&attr).count(), 1);
    src.replacen(&attr, &format!("\n{line}\nprocedure main\n"), 1)
}

/// The 1-based line and column of byte `at` of `src`.
fn at(src: &str, at: usize) -> (u32, u32) {
    let p = Lines::new(src).pos(at);
    (p.line, p.col)
}

#[test]
fn signed_main_is_denied_at_its_name_and_the_attribute_is_erased() {
    let src = signed();
    let attr_line = src
        .lines()
        .position(|l| l == DENY_LOSS)
        .expect("the attribute")
        + 1;
    let c = contracts::parse(&src).expect("signed.rc checks");
    let names: Vec<&str> = c.denied.iter().map(|n| n.text.as_str()).collect();
    assert_eq!(names, ["main"]);
    assert_eq!(&src[c.denied[0].span.start..c.denied[0].span.end], "main");
    assert_eq!(at(&src, c.denied[0].span.start).0 as usize, attr_line + 1);
    // the procedure's span starts at `procedure`, not at the attribute
    let main = c.program.procs.last().expect("main");
    assert!(src[main.span.start..].starts_with("procedure main"));
    // erased: the same program as the source without the attribute
    let plain = with_line(&src, "");
    assert_eq!(plain.lines().count(), src.lines().count());
    let p = parse_checked(&plain).expect("without the attribute");
    assert_eq!(c.program.unspanned(), p.unspanned());
    assert!(contracts::parse(&plain).expect("checks").denied.is_empty());
    assert_eq!(lower(&c.program), lower(&p));
    // the printer writes it without the attribute, and it reads back
    let printed = print(&c.program);
    assert!(!printed.contains('#'), "{printed}");
    assert_eq!(parse(&printed).expect("printed").unspanned(), p.unspanned());
}

#[test]
fn another_attribute_is_a_syntax_error_at_the_attribute() {
    let src = signed();
    let line = src
        .lines()
        .position(|l| l == DENY_LOSS)
        .expect("the attribute") as u32
        + 1;
    for other in [
        "#[deny(thermal_loss)]",
        "#[warn(thermodynamic_loss)]",
        "#[allow(dead_code)]",
    ] {
        let bad = with_line(&src, other);
        let ds = parse(&bad).expect_err(other);
        assert_eq!(ds.len(), 1, "{other}: {ds:?}");
        let d = &ds[0];
        assert_eq!(d.code, Code::Syntax, "{other}");
        assert_eq!(&bad[d.span.start..d.span.end], other);
        assert_eq!(at(&bad, d.span.start), (line, 1), "{other}");
        let inner = &other[2..other.len() - 1];
        assert!(d.message.contains(&format!("`#[{inner}]`")), "{d:?}");
        assert!(d.message.contains(DENY_LOSS), "{d:?}");
        assert!(d.message.contains(BUDGET_FORM), "{d:?}");
        assert_eq!(d.expected, [DENY_LOSS, BUDGET_FORM]);
    }
}

#[test]
fn a_malformed_or_misplaced_attribute_is_a_syntax_error() {
    let src = signed();
    let line = src
        .lines()
        .position(|l| l == DENY_LOSS)
        .expect("the attribute") as u32
        + 1;
    for (bad, col, found, expected) in [
        (
            "#[deny thermodynamic_loss]",
            8,
            "`thermodynamic_loss`",
            "\"(\"",
        ),
        ("#deny(thermodynamic_loss)]", 2, "`deny`", "\"[\""),
        ("#[deny(thermodynamic_loss)", 1, "`procedure`", "\"]\""),
        ("#[deny()]", 8, "`)`", "identifier"),
    ] {
        let text = with_line(&src, bad);
        let ds = parse(&text).expect_err(bad);
        let d = &ds[0];
        assert_eq!(d.code, Code::Syntax, "{bad}: {ds:?}");
        let (l, c) = at(&text, d.span.start);
        let want_line = if found == "`procedure`" {
            line + 1
        } else {
            line
        };
        assert_eq!((l, c), (want_line, col), "{bad}: {d:?}");
        assert!(
            d.message.contains(&format!("found {found}")),
            "{bad}: {d:?}"
        );
        assert!(d.expected.iter().any(|e| e == expected), "{bad}: {d:?}");
    }
    // after the header, where a contract clause or the body goes
    let after = with_line(&src, "").replacen(
        "\nprocedure main\n",
        &format!("\nprocedure main {DENY_LOSS}\n"),
        1,
    );
    let ds = parse(&after).expect_err("after the header");
    assert_eq!(ds[0].code, Code::Syntax, "{ds:?}");
    assert!(ds[0].message.contains("found `#`"), "{ds:?}");
}

#[test]
fn attribute_works_on_a_later_procedure_and_stops_recovery() {
    let dir = format!("{}/../../spec/lang/examples", env!("CARGO_MANIFEST_DIR"));
    for rel in ["rec_in_loop.rc", "memory/call_memory.rc"] {
        let plain = std::fs::read_to_string(format!("{dir}/{rel}")).expect(rel);
        let src = plain.replacen(
            "\n\nprocedure main\n",
            &format!("\n{DENY_LOSS}\nprocedure main\n"),
            1,
        );
        assert_ne!(src, plain, "{rel}");
        let c = contracts::parse(&src).expect(rel);
        let names: Vec<&str> = c.denied.iter().map(|n| n.text.as_str()).collect();
        assert_eq!(names, ["main"], "{rel}");
        assert_eq!(&src[c.denied[0].span.start..c.denied[0].span.end], "main");
        assert_eq!(
            c.program.unspanned(),
            parse_checked(&plain).expect("plain").unspanned(),
            "{rel}"
        );
    }
    // recovery skips a broken statement in the earlier procedure and stops
    // at `#` so the attributed later procedure still parses cleanly
    let cm = std::fs::read_to_string(format!("{dir}/memory/call_memory.rc")).expect("call_memory");
    let broken = cm.replacen("  t <=> m[a]", "  t <=>", 1).replacen(
        "\n\nprocedure main\n",
        &format!("\n{DENY_LOSS}\nprocedure main\n"),
        1,
    );
    let ds = parse(&broken).expect_err("broken earlier procedure");
    assert_eq!(ds.len(), 1, "{ds:?}");
    assert_eq!(ds[0].code, Code::Syntax);
    assert!(ds[0].message.contains("found `#`"), "{ds:?}");
}
