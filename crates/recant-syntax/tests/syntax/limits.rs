//! Deep and long programs give a diagnostic or succeed; none crashes. The
//! inputs are the review's reproductions of #110 (each overflowed the
//! stack before the depth limit), and the same shapes just inside the
//! limit, which every pass (check, print, lower) must handle.

use recant_ast::diag::Code;
use recant_ast::lower::lower;
use recant_syntax::parse;
use recant_syntax::parse_checked;
use recant_syntax::print::print;

fn program(body: &str) -> String {
    format!("x y\n\nprocedure main\n  {body}\n")
}

/// Refused as too deep, with a message that says what it counts.
fn too_deep(body: &str) {
    match parse_checked(&program(body)) {
        Ok(_) => panic!("accepted"),
        Err(ds) => {
            assert_eq!(ds.len(), 1, "{ds:?}");
            assert_eq!(ds[0].code, Code::TooDeep, "{}", ds[0]);
            let m = &ds[0].message;
            assert!(
                m.contains("1000 grammar productions deep") || m.contains("1000 operators"),
                "{m}"
            );
        }
    }
}

/// Parses, checks, prints back to the same tree and lowers.
fn passes(body: &str) {
    let p = parse_checked(&program(body)).unwrap_or_else(|ds| panic!("{}", ds[0]));
    let again = parse(&print(&p)).unwrap_or_else(|d| panic!("{d:?}"));
    assert_eq!(p.unspanned(), again.unspanned());
    lower(&p).unwrap_or_else(|ds| panic!("{}", ds[0]));
}

#[test]
fn deep_parentheses() {
    too_deep(&format!("x += {}y{}", "(".repeat(700), ")".repeat(700)));
    passes(&format!("x += {}y{}", "(".repeat(89), ")".repeat(89)));
}

#[test]
fn many_nots() {
    too_deep(&format!("x += {}y", "!".repeat(10_000)));
    passes(&format!("x += {}y", "!".repeat(900)));
}

#[test]
fn nested_ifs() {
    let nest = |n: usize| {
        format!(
            "{}skip{}",
            "if x == 0 then ".repeat(n),
            " else skip fi x == 0".repeat(n)
        )
    };
    too_deep(&nest(2_000));
    passes(&nest(325));
}

#[test]
fn long_operator_chain() {
    too_deep(&format!("x += y{}", " + y".repeat(5_000)));
    passes(&format!("x += y{}", " + y".repeat(900)));
}

#[test]
fn flat_body_inside_limit() {
    passes(&vec!["x += y"; 2_000].join(";\n  "));
}

#[test]
#[ignore = "tier2"]
fn tier2_long_flat_body() {
    let _budget = recant_meter_budgets::budget!();
    passes(&vec!["x += y"; 40_000].join(";\n  "));
}
