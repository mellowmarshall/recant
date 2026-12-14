#![doc = "The state at a 64-bit division's `SAssert` stop in the whole-run backend certificate (#2087, #2110). The division check is an `AssertZero`, whose trap is the `CBRA` after its `BNZ`; both stop clauses count it as `SAssert`, so the real code is proved at a zero divisor. A near miss that adds 1 to the target before the division's step and takes it away at the end stops at the same trap, so the stop clauses hold for it too: only the claim on the stop's state (`rmir_state::Side::needs_snap`) refutes it, at a zero divisor. (A 32-bit division is refused by the R-MIR encoding, `arithmetic assertion`, so no whole-run certificate meets its `AssertZero`.)"]

use crate::backend_memory_near::{changed, outcome};
use crate::backend_memory_sim_near::parsed;
use recant_backend::compile;
use recant_mir::wf;
use recant_smt::backend_cert::backend;
use recant_smt::cert::{Certificate, Outcome};
use recant_smt::model::Val;

const SRC: &str =
    "a0 a1 b0 b1 x y\nprocedure main\n  y += 1;\n  x ^= udiv64.lo(a0, a1, b0, b1) & 0\n";

fn around(asm: &str) -> String {
    let (start, end) = ("main_b0_s1:\n", "main_halt:");
    assert!(asm.contains(start) && asm.contains(end), "{asm}");
    asm.replace(start, &format!("    ADDI r5, 1\n{start}"))
        .replace(end, &format!("    ADDI r5, -1\n{end}"))
}

fn at_zero_divisor(mut cert: Certificate) -> Certificate {
    let at = cert.query.rfind("(check-sat)").expect("a claim check");
    let zero = "(assert (= x2 (_ bv0 32)))\n(assert (= x3 (_ bv0 32)))\n";
    cert.query.insert_str(at, zero);
    cert
}

#[test]
#[ignore = "needs Z3: scripts/smt/setup.sh"]
fn the_real_code_is_proved_at_a_zero_divisor_by_the_whole_run_backend() {
    let m = parsed(SRC);
    let c = wf::check(&m).expect("checked");
    let p = compile(&c).expect("compiles");
    let cert = at_zero_divisor(backend(&c, &p, "a division stop").expect("built"));
    assert_eq!(outcome(&cert), Outcome::Proved, "{}", cert.name);
}

#[test]
#[ignore = "needs Z3: scripts/smt/setup.sh"]
fn a_target_changed_before_a_division_stop_is_refuted_by_the_whole_run_backend() {
    let m = parsed(SRC);
    let c = wf::check(&m).expect("checked");
    let p = compile(&c).expect("compiles");
    let near = changed(&p, &around);
    let cert = backend(&c, &near, "near: target changed before a division stop").expect("built");
    let Outcome::Refuted(cex) = outcome(&cert) else {
        panic!("{}: not refuted", cert.name);
    };
    let word = |id: &str| cex.iter().find(|(k, _)| k == id).map(|(_, v)| *v);
    assert_eq!(word("x2"), Some(Val::Bv(0)), "a zero divisor: {cex:?}");
    assert_eq!(word("x3"), Some(Val::Bv(0)), "a zero divisor: {cex:?}");
}
