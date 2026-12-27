//! The parked stops of the branch pairs on a resident home register
//! (#784, `backend_flow_park`): memory modules branch directly on a
//! resident variable's register, whose flag may be parked. The parked
//! stop lemma states `TPark` at the first word that names it; with it no
//! path's words run, and the whole-run and simulation certificates prove
//! `SParked` as `TPark`, forward and backward.

use crate::backend_memory_near::refuted;
use crate::proof_helpers::prove_all;
use recant_backend::exec::Outcome;
use recant_backend::{Compiled, compile_mem};
use recant_emu::encoding::decode;
use recant_emu::isa::{Instr, Reg};
use recant_emu::machine::{Dir, Trap};
use recant_mir::ir::Module;
use recant_mir::lower::lower;
use recant_mir::wf;
use recant_smt::backend_flow::Placed;
use recant_smt::backend_flow_park::{ParkStop, lemma, lemma_with, lemmas, stops};
use recant_smt::backend_struct::check;
use recant_smt::sim_backend::{backward_fallbacks, fallbacks};

/// Memory modules (park flags) that branch directly on `x` in `r1`: a
/// parked `x` at a forward `if`, at a backward join (the backward run
/// undoes `wake x` first) and in an inverted `if`, and a loop (the
/// simulation's block starts hold a free flag per variable).
fn parks() -> Vec<(&'static str, Module, Compiled)> {
    [
        (
            "parked if",
            "x y\nprocedure main\n  park x;\n  if x then y += 1 else y += 2 fi x\n",
        ),
        (
            "parked join backward",
            "x y\nprocedure main\n  if x then y += 1 else y += 2 fi x;\n  wake x\n",
        ),
        (
            "loop with flags",
            "x y\nprocedure main\n  from x == 0 do x += 1 loop skip until x == 3;\n  park y\n",
        ),
        (
            "parked uncall",
            "x y\nprocedure f\n  if x then y += 1 else y += 2 fi x\nprocedure main\n  park x;\n  uncall f\n",
        ),
    ]
    .into_iter()
    .map(|(name, src)| {
        let p = recant_syntax::parse(src).expect("parses");
        let m = lower(&p).expect("lowers");
        let c = wf::check(&m).expect("checked");
        let comp = compile_mem(&c, 0).expect("compiles");
        assert!(comp.uses_memory(), "{name}: park flags");
        (name, m, comp)
    })
    .collect()
}

/// The placed pairs of `p` whose paths are lemmas (canonical).
fn placed(m: &Module, p: &Compiled) -> Vec<Placed> {
    let c = wf::check(m).expect("checked");
    let r = check(&c, p).expect("the structural check passes");
    r.flow_lemmas.into_iter().collect()
}

/// The parked stop lemmas `p`'s certificates carry (`lemmas`).
fn park_lemmas(m: &Module, p: &Compiled) -> Vec<recant_smt::cert::Certificate> {
    let c = wf::check(m).expect("checked");
    let r = check(&c, p).expect("the structural check passes");
    lemmas(&r.flow_placed, &r.flow_lemmas, p.layout.cond()).expect("built")
}

/// Each branches directly on `r1`, passes the structural check, has a
/// parked stop lemma for its direct pairs, and runs no path's words.
/// Light: no solver.
#[test]
fn parked_direct_branches_check_and_run_no_words() {
    for (name, m, p) in parks() {
        assert!(
            p.asm.contains("BNZ r1,"),
            "{name}: a direct branch on r1:\n{}",
            p.asm
        );
        let lemmas = park_lemmas(&m, &p);
        assert!(!lemmas.is_empty(), "{name}: a parked stop lemma");
        for l in &lemmas {
            assert!(l.name.ends_with(" parked stop"), "{}", l.name);
        }
        let c = wf::check(&m).expect("checked");
        for back in [false, true] {
            let f = fallbacks(&c, &p, back).unwrap_or_else(|e| panic!("{name}: {e}"));
            assert_eq!((f.spans, f.paths), (0, 0), "{name} back {back}");
        }
        let b = backward_fallbacks(&c, &p).unwrap_or_else(|e| panic!("{name}: {e}"));
        assert_eq!([b.spans, b.paths, b.links], [0; 3], "{name} backward form");
    }
}

/// A memory module whose pairs are all on the condition register (no
/// condition is a direct variable form) carries no parked stop lemma:
/// the canonical placements rename `c` to `r1`, so the choice is made on
/// the real placements (`lemmas`).
#[test]
fn pairs_on_the_condition_register_carry_no_parked_stop_lemma() {
    let src = "x y\nprocedure main\n  park y;\n  if x == 1 then y += 1 else y += 2 fi x == 1\n";
    let p = recant_syntax::parse(src).expect("parses");
    let m = lower(&p).expect("lowers");
    let c = wf::check(&m).expect("checked");
    let comp = compile_mem(&c, 0).expect("compiles");
    assert!(comp.uses_memory());
    let cond = comp.layout.cond();
    assert!(
        comp.asm.contains(&format!("BNZ {cond},")) && !comp.asm.contains("BNZ r1,"),
        "{}",
        comp.asm
    );
    assert!(!placed(&m, &comp).is_empty(), "branch pairs");
    assert!(park_lemmas(&m, &comp).is_empty());
    // a lemma for every canonical placement would be one per pair shape
    assert!(
        placed(&m, &comp)
            .iter()
            .any(|pl| lemma(pl).expect("built").is_some())
    );
}

/// Over the memory programs, some backward path end is a come-from stop
/// reached by a `BRA`: undone to the path's start with the flag parked
/// (R-STEP on the forward parked stop), not a stop; their simulation
/// certificates prove in the memory suites (`backend_memory_sim`).
#[test]
fn some_memory_path_end_is_undone_with_its_flag_parked() {
    let mut undone = 0;
    for (name, m, p) in crate::backend_memory::memory_programs() {
        let c = wf::check(&m).expect("checked");
        let r = check(&c, &p).unwrap_or_else(|e| panic!("{name}: {e}"));
        for pl in &r.flow_placed {
            let Some(f) = recant_backend::rules::flows::flow(&pl.inst.flow) else {
                continue;
            };
            for s in stops(f, pl, p.layout.cond()).expect("stops") {
                if s.undo {
                    assert_eq!(s.dir, recant_mir::ir::Dir::Backward, "{name}");
                    assert_eq!(s.at.1, 0, "{name}: to the path's start, BR 0");
                    undone += 1;
                }
            }
        }
    }
    assert!(undone > 0, "an undone end");
}

/// The real runs stop with `TPark` at the direct branch on `r1`, with the
/// store before it: forward at the `if`'s `BNZ` with `x` parked, backward
/// at the join's `CBNZ` (the first word that names `r1`) once `wake x`
/// is undone.
#[test]
fn parked_direct_branches_stop_with_tpark_at_the_branch() {
    let all = parks();
    for (k, dir) in [(0, Dir::Forward), (1, Dir::Backward)] {
        let (name, _, p) = &all[k];
        let Outcome::Trap(Trap::TPark, m) = p.run(p.load(&[5, 7], dir), 1000) else {
            panic!("{name}: no TPark");
        };
        let at = recant_emu::trace::step_pc(&m);
        assert!(
            matches!(
                (dir, decode(m.prog[at as usize])),
                (Dir::Forward, Instr::Bnz { s, .. }) | (Dir::Backward, Instr::Cbnz { s, .. })
                    if s == Reg::from_bits(1)
            ),
            "{name}: the stop at {at} is not the branch on r1:\n{}",
            p.asm
        );
        assert_eq!((m.regs[1], m.regs[2]), (5, 7), "{name}: the store");
    }
}

/// Every parked program's whole-run (but the loop's) and simulation
/// certificates prove, their parked stop lemmas with them: `SParked` as
/// `TPark`, forward and backward.
#[test]
#[ignore = "needs Z3: scripts/smt/setup.sh"]
fn parked_direct_branches_certificates_prove() {
    use recant_smt::backend_cert::{backend as whole_fwd, backend_back as whole_back};
    use recant_smt::sim_backend::{backend, backend_back, backend_backward};
    let mut certs = Vec::new();
    for (name, m, p) in parks() {
        let c = wf::check(&m).expect("checked");
        // the whole-run certificates refuse loops
        if !name.contains("loop") {
            certs.push(whole_fwd(&c, &p, &format!("{name} whole")).expect("whole fwd"));
            certs.push(whole_back(&p, &format!("{name} whole back")).expect("whole back"));
        }
        certs.push(backend(&c, &p, &format!("{name} sim")).expect("sim fwd"));
        certs.push(backend_back(&c, &p, &format!("{name} sim inv")).expect("sim inv"));
        certs.push(backend_backward(&c, &p, &format!("{name} sim bwd")).expect("sim bwd"));
    }
    let n = prove_all("parked-direct-branches", &certs, &|_, _| String::new());
    assert_eq!(n, certs.len());
}

/// The parked stop lemma of the parked `if`'s `cond-jump` proves, and its
/// near misses are refuted: without the premise that `c`'s flag is not
/// live, with the stop one word on, and with the wrong BR at the stop.
#[test]
#[ignore = "needs Z3: scripts/smt/setup.sh"]
fn parked_stop_near_misses_are_refuted() {
    let all = parks();
    let (_, m, p) = &all[0];
    let pl = placed(m, p)
        .into_iter()
        .find(|pl| pl.inst.flow == "cond-jump")
        .expect("a cond-jump");
    let f = recant_backend::rules::flows::flow(&pl.inst.flow).expect("the table's");
    let real = stops(f, &pl, p.layout.cond()).expect("stops");
    assert!(real.iter().any(|s| s.dir == recant_mir::ir::Dir::Forward));
    assert!(real.iter().any(|s| s.dir == recant_mir::ir::Dir::Backward));
    let good = lemma_with(f, &pl, &real, true)
        .expect("built")
        .expect("a stop");
    assert_eq!(prove_all("parked stop", &[good], &|_, _| String::new()), 1);
    let no_premise = lemma_with(f, &pl, &real, false)
        .expect("built")
        .expect("a stop");
    refuted(&no_premise);
    let moved = |g: &dyn Fn(ParkStop) -> ParkStop| -> Vec<ParkStop> {
        real.iter().map(|s| g(*s)).collect()
    };
    let wrong_pc = moved(&|s| ParkStop {
        at: (s.at.0 + 1, s.at.1),
        ..s
    });
    refuted(
        &lemma_with(f, &pl, &wrong_pc, true)
            .expect("built")
            .expect("a stop"),
    );
    let wrong_br = moved(&|s| ParkStop {
        at: (s.at.0, s.at.1 ^ 1),
        ..s
    });
    refuted(
        &lemma_with(f, &pl, &wrong_br, true)
            .expect("built")
            .expect("a stop"),
    );
}
