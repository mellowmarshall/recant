//! The program size recounted for one changed procedure
//! (`recant_backend::size`, issue #185): where the counts kept are the
//! whole compile's, the recount takes the local path and gives the whole
//! compile's count; in each case where they may not be, it takes the
//! whole compile. The real programs never change a target after a
//! spilling one (`crates/recant-smt/tests/certs/costing.rs` compares the
//! two on their candidates), so these programs make each case.

use recant_backend::size::Sizes;
use recant_backend::{Error, compile};
use recant_mir::ir::Module;
use recant_mir::{lower::lower, wf};

fn module(src: &str) -> Module {
    lower(&recant_syntax::parse(src).expect("parses")).expect("lowers")
}

/// `n` variables `v0 ..`, procedures `p` and `q`, and `main`.
fn program(n: usize, p: &str, q: &str, main: &str) -> Module {
    let vars: Vec<String> = (0..n).map(|i| format!("v{i}")).collect();
    module(&format!(
        "{}\nprocedure p\n  {p}\nprocedure q\n  {q}\nprocedure main\n  {main}\n",
        vars.join(" ")
    ))
}

/// The whole compile's instruction count.
fn whole(m: &Module) -> Result<usize, Error> {
    compile(&wf::check(m).expect("checked")).map(|c| c.program.machine.prog.len())
}

fn sizes(m: &Module) -> Sizes {
    Sizes::of(&wf::check(m).expect("checked")).expect("compiles")
}

/// Procedure `p` (index 0) changed from `a` to `b`: the local recount, and
/// the recount (local or whole), checked against the whole compile.
fn recount(a: &Module, b: &Module) -> Option<usize> {
    let base = sizes(a);
    assert_eq!(Ok(base.len()), whole(a), "the base");
    let got = base.recount(&wf::check(b).expect("checked"), Some(0));
    assert_eq!(got.as_ref().map(Sizes::len).ok(), whole(b).ok(), "recount");
    base.local(b, Some(0)).map(|s| s.len())
}

/// 27 variables fit the registers, but `main`'s product needs more
/// temporaries than are left, so the program is spilled from `main` on,
/// the first target. A change in `p`, after it, is recounted locally, with
/// `p`'s frame words read through the spilled layout.
#[test]
fn a_change_after_the_first_spilling_target_is_recounted_locally() {
    let main = "call p;\n  v0 += (v1 + v2) * (v3 + v4)";
    let a = program(27, "v25 += v26", "skip", main);
    let b = program(27, "v25 += v26 ^ v24;\n  v23 -= v26", "skip", main);
    assert!(
        compile(&wf::check(&a).expect("checked"))
            .expect("compiles")
            .layout
            .is_spilled()
    );
    assert_eq!(recount(&a, &b).map(Ok), Some(whole(&b)), "the local path");
}

/// A registers-only program stays one when the change fits: local.
#[test]
fn a_change_that_fits_the_registers_is_recounted_locally() {
    let a = program(27, "v5 += v6", "skip", "call p");
    let b = program(27, "v5 += v6 ^ v7", "skip", "call p");
    assert_eq!(recount(&a, &b).map(Ok), Some(whole(&b)));
}

/// Each case where the counts kept may not be the whole compile's takes
/// the whole compile.
#[test]
fn each_case_that_may_change_the_rest_takes_the_whole_compile() {
    let spill = "call p;\n  v0 += (v1 + v2) * (v3 + v4)";
    let deep = (0..12).fold("v1".to_string(), |e, k| {
        format!("(({e} + v2) * (v3 + {k}))")
    });
    let cases: Vec<(&str, Module, Module)> = vec![
        // the new target does not fit the registers: the layout changes
        (
            "spills",
            program(27, "v5 += v6", "skip", "call p"),
            program(27, "v0 += (v1 + v2) * (v3 + v4)", "skip", "call p"),
        ),
        // the changed target is the first spilling one (`main` after `p`)
        (
            "before the first spill",
            program(
                27,
                "v0 += (v1 + v2) * (v3 + v4)",
                "skip",
                "call p;\n  v9 += 1",
            ),
            program(
                27,
                "v0 += (v1 + v2) * (v3 ^ v4)",
                "skip",
                "call p;\n  v9 += 1",
            ),
        ),
        // more temporary slots than any target had: the frame changes
        (
            "slots",
            program(27, "v25 += v26", "skip", spill),
            program(27, &format!("v0 += {deep}"), "skip", spill),
        ),
        // the new target calls another target
        (
            "calls",
            program(27, "v5 += v6", "v7 += 1", "call p"),
            program(27, "v5 += v6;\n  call q", "v7 += 1", "call p"),
        ),
        // a call offset no longer fits its 16 bits
        (
            "offset",
            program(2, "v1 += 1", "skip", "call p;\n  v0 += 1"),
            program(
                2,
                &vec!["v1 += 1"; 33_000].join(";\n  "),
                "skip",
                "call p;\n  v0 += 1",
            ),
        ),
        // the variables differ
        (
            "variables",
            program(27, "v5 += v6", "skip", "call p"),
            program(28, "v5 += v6 ^ v7", "skip", "call p"),
        ),
    ];
    for (what, a, b) in &cases {
        assert_eq!(recount(a, b), None, "{what}: the whole compile");
    }
    let offset = whole(&cases[4].2);
    assert!(matches!(offset, Err(Error::TooFar { .. })), "{offset:?}");
}

/// A conditional pair past its 16-bit field takes the far form in the
/// changed target's own fixpoint, as in the whole compile's: local.
#[test]
fn a_change_with_far_labels_is_recounted_locally() {
    let fill = |n: usize| vec!["v1 += 1"; n].join(";\n  ");
    let main = |n: usize| format!("if v0 == 0 then\n  {}\n  else skip fi v0 == 0", fill(n));
    let a = module(&format!("v0 v1\nprocedure main\n  {}\n", main(33_000)));
    let b = module(&format!("v0 v1\nprocedure main\n  {}\n", main(33_001)));
    let base = sizes(&a);
    assert_eq!(Ok(base.len()), whole(&a), "the base");
    let local = base.local(&b, None).map(|s| s.len());
    assert_eq!(local.map(Ok), Some(whole(&b)), "the local path");
}
