#![doc = "The state at a 64-bit division's `SAssert` stop in the whole-run backend certificate (#2087): PISA-T must stop at the division's check with the state before the statement. A near miss that adds 1 to the target before the check and takes it away after the division gives the same words when it does not stop, so only the claim on the stop's state (the stop's site, `rmir_state::Side::needs_snap`) refutes it, with a zero divisor. The real code is not decided at the attempt limit (the 64-step restoring division against `bvudiv`), so only the near miss is a test."]

use crate::backend_memory_near::{changed, outcome};
use crate::backend_memory_sim_near::parsed;
use recant_backend::compile;
use recant_mir::wf;
use recant_smt::backend_cert::backend;
use recant_smt::cert::Outcome;
use recant_smt::model::Val;

const SRC: &str =
    "a0 a1 b0 b1 x y\nprocedure main\n  y += 1;\n  x ^= udiv64.lo(a0, a1, b0, b1) & 0\n";

fn around(asm: &str) -> String {
    let (start, end) = ("main_b0_s1:\n", "main_halt:");
    assert!(asm.contains(start) && asm.contains(end), "{asm}");
    asm.replace(start, &format!("{start}    ADDI r5, 1\n"))
        .replace(end, &format!("    ADDI r5, -1\n{end}"))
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
    let word = |id: &str| cex.iter().find(|(k, _)| k == id).map(|(_, v)| v.clone());
    assert_eq!(word("x2"), Some(Val::Bv(0)), "a zero divisor: {cex:?}");
    assert_eq!(word("x3"), Some(Val::Bv(0)), "a zero divisor: {cex:?}");
}
