//! Dual issue (#404, `recant_core_model::bundle`): 2-wide bundles paired in
//! ID by #2 §6 invariant 9 and checked at run time by an independent
//! computation. Off by default; with it on, every program equals the
//! emulator instruction by instruction, forward and backward; a pair that
//! shares a written register, a park flag, BR or a memory word never issues
//! together, and a deliberately wrong pairing is caught by the check.

use crate::support;

use recant_core_model::bundle::pairs;
use recant_core_model::invariants::{Invariant, NOT_CHECKED, Violation};
use recant_core_model::lockstep::{Lockstep, there_and_back, there_and_back_on};
use recant_core_model::pipeline::{Core, UnFetch};
use recant_emu::asm::assemble;
use recant_emu::isa::Instr;
use recant_emu::machine::Machine;
use support::{emu_programs, examples, groups, timing};

const LIMIT: u64 = 200_000;

/// `src` assembled: its first two instructions' controls and its machine.
fn program(src: &str) -> (Instr, Instr, Machine) {
    let m = assemble(src).unwrap_or_else(|e| panic!("{e}")).machine;
    let i = |k: usize| recant_emu::encoding::decode(m.prog[k]);
    (i(0), i(1), m)
}

/// `m` alone on a core paired by `rule` (the default pairing if `None`):
/// the run's violation, or its bundles.
fn on_core(m: Machine, rule: Option<fn(Instr, Instr) -> bool>) -> Result<u64, Violation> {
    let core = Core::new(timing(), UnFetch::Carried, vec![m]);
    let mut core = match rule {
        Some(r) => core.with_pairing(r),
        None => core.with_dual_issue(),
    };
    core.run(LIMIT, |_, _| {})?;
    Ok(core.events.bundles)
}

/// Pairs anything: the wrong pairing the run-time check must catch.
fn any(_: Instr, _: Instr) -> bool {
    true
}

/// The near misses, each pair first in its program (registers start at 0):
/// what the pair shares or breaks, and what the run-time check must name.
const NEAR: [(&str, &str, &str); 7] = [
    ("a written register", "ADDI r1, 1\nADDI r1, 2\nHALT", "Reg("),
    ("a park flag", "PARK r1\nXOR r2, r1\nHALT", "Flag("),
    (
        "BR, a taken branch",
        "BRA 3\nADDI r2, 1\nHALT\nCBRA 3\nHALT",
        "Br",
    ),
    (
        "a branch not taken",
        "BNZ r1, 3\nADDI r2, 1\nHALT",
        "a branch",
    ),
    (
        "a memory word, EXCH then MXOR",
        ".mem 4\n.data 0, 5, 6, 7, 8\nEXCH r1, [r2]\nMXOR r3, [r2]\nHALT",
        "Mem(0)",
    ),
    (
        "the bank port, two MXORs of one word",
        ".mem 4\n.data 0, 5, 6, 7, 8\nMXOR r1, [r2]\nMXOR r3, [r2]\nHALT",
        "two data-memory accesses",
    ),
    ("a horizon", "OUT_COMMIT r1\nADDI r2, 1\nHALT", "horizon"),
];

#[test]
fn dual_issue_is_off_by_default_and_invariant_9_is_checked() {
    let core = Core::new(timing(), UnFetch::Carried, Vec::new());
    assert!(!core.dual_issue());
    assert!(core.with_dual_issue().dual_issue());
    assert!(NOT_CHECKED.iter().all(|(n, _)| *n != 9));
    assert_eq!(Invariant::Bundle.number(), 9);
}

/// The pairing rule, statically: each near miss is refused, an
/// independent pair pairs, and a branch pairs in neither slot.
#[test]
fn the_pairing_refuses_every_near_miss() {
    for (what, src, _) in NEAR {
        let (a, b, _) = program(src);
        assert!(!pairs(a, b), "{what}: {a:?} with {b:?}");
        assert!(!pairs(b, a), "{what}, the other order: {b:?} with {a:?}");
    }
    let (a, b, _) = program("ADDI r1, 1\nXOR r3, r4\nHALT");
    assert!(pairs(a, b) && pairs(b, a));
    let (bnz, add, _) = program("BNZ r1, 2\nADDI r2, 1\nHALT");
    assert!(!pairs(bnz, add) && !pairs(add, bnz), "a branch is alone");
    let (swapbr, add, _) = program("SWAPBR r1\nADDI r2, 1\nHALT");
    assert!(
        !pairs(swapbr, add) && !pairs(add, swapbr),
        "SWAPBR is alone"
    );
    let (halt, add, _) = program("HALT\nADDI r2, 1");
    assert!(!pairs(add, halt) && !pairs(halt, add), "HALT is alone");
    let (exch, add, _) = program("EXCH r1, [r2]\nADDI r3, 1\nHALT");
    assert!(pairs(exch, add) && pairs(add, exch), "one access pairs");
}

/// On the core: no near miss issues as a bundle with the default pairing,
/// and each one, paired anyway by a wrong rule, stops the run with
/// invariant 9, naming the resource (the memory word by its address: the
/// check's sets are not the pairing's, which sees no address).
#[test]
fn a_wrong_pairing_is_caught_by_the_run_time_check() {
    for (what, src, names) in NEAR {
        let (a, b, m) = program(src);
        let paired = on_core(m.clone(), None).unwrap_or_else(|v| panic!("{what}: {v}"));
        assert_eq!(paired, 0, "{what}: {a:?}, {b:?} issued together");
        let v = on_core(m, Some(any)).expect_err(what);
        assert_eq!(v.invariant, Invariant::Bundle, "{what}: {v}");
        assert!(v.detail.contains(names), "{what}: {v}");
    }
}

/// A pair that meets the rule issues as a bundle; a lone thread of
/// independent pairs takes about half the cycles, forward and backward.
#[test]
fn independent_pairs_halve_a_lone_threads_cycles() {
    let mut src = String::new();
    for k in 0..40 {
        src += &format!(
            "ADDI r{}, {k}\nXOR r{}, r{}\n",
            1 + k % 3,
            4 + k % 3,
            7 + k % 3
        );
    }
    src += "HALT\n";
    let m = assemble(&src).unwrap_or_else(|e| panic!("{e}")).machine;
    let single = there_and_back(timing(), UnFetch::Carried, vec![m.clone()], LIMIT).unwrap();
    let core = Core::new(timing(), UnFetch::Carried, vec![m]).with_dual_issue();
    let dual = there_and_back_on(core, LIMIT).unwrap();
    assert_eq!(dual.legs, single.legs);
    assert_eq!(dual.events.retired, 160);
    // each leg: 40 bundles; its HALT and the trapping fetch issue alone
    assert_eq!(dual.events.bundles, 80);
    assert_eq!(dual.events.passes, single.events.passes);
    let n = timing().threads as u64;
    let slots = |e: &recant_core_model::events::Events| e.retired - e.bundles + e.traps;
    assert!(dual.events.cycles <= n * slots(&dual.events) + 2 * u64::from(timing().depth()));
    assert!(2 * dual.events.cycles < single.events.cycles + 4 * n * 4);
}

/// Both members of a bundle write back P − 2 cycles after their ID, and the
/// thread's next ID is N = P − 1 cycles after it: no forwarding. With one
/// thread fewer, a bundle's register is read in the cycle it writes back,
/// and invariant 1 stops the run.
#[test]
fn the_barrel_spacing_removes_cross_bundle_hazards() {
    let src = "ADDI r1, 1\nADDI r2, 2\nADD r3, r1\nADD r4, r2\nHALT";
    let (a, b, m) = program(src);
    assert!(pairs(a, b));
    assert_eq!(on_core(m.clone(), None).unwrap(), 2);
    let mut t = timing();
    t.threads -= 1;
    let mut core = Core::new(t, UnFetch::Carried, vec![m]).with_dual_issue();
    let v = core.run(LIMIT, |_, _| {}).expect_err("a hazard");
    assert_eq!(v.invariant, Invariant::Interleave, "{v}");
}

/// `named` as barrel threads with dual issue, there and back in lockstep;
/// each group's result beside its single-issue run.
fn both(named: &[(String, Machine)]) -> Vec<(Lockstep, Lockstep)> {
    groups(named, timing().threads)
        .into_iter()
        .map(|(names, ms)| {
            let single = there_and_back(timing(), UnFetch::Carried, ms.clone(), LIMIT)
                .unwrap_or_else(|e| panic!("{names:?}: {e}"));
            let core = Core::new(timing(), UnFetch::Carried, ms).with_dual_issue();
            let dual = there_and_back_on(core, LIMIT).unwrap_or_else(|e| panic!("{names:?}: {e}"));
            assert_eq!(dual.events.passes, dual.emu_classes, "{names:?}");
            assert_eq!(dual.events.mem_ticks, 5 * dual.emu_mem, "{names:?}");
            // the same instructions retired, each compared; never more cycles
            assert_eq!(dual.legs, single.legs, "{names:?}");
            assert_eq!(dual.events.passes, single.events.passes, "{names:?}");
            assert!(dual.events.cycles <= single.events.cycles, "{names:?}");
            // single issue: no bundle, no second word
            assert_eq!((single.events.bundles, single.events.unpaired), (0, 0));
            (single, dual)
        })
        .collect()
}

/// Every emulator program and every language example (the traps' programs
/// included) equals the emulator with dual issue on, forward and backward,
/// with the same instructions retired as single issue and some bundles.
#[test]
fn every_program_runs_equal_there_and_back_with_dual_issue() {
    let mut named = emu_programs();
    named.extend(examples());
    let runs = both(&named);
    let bundles: u64 = runs.iter().map(|r| r.1.events.bundles).sum();
    let retired: u64 = runs.iter().map(|r| r.1.events.retired).sum();
    assert!(
        bundles > 0 && 2 * bundles < retired,
        "{bundles} of {retired}"
    );
}

/// A second word that pairs by the rule but traps in ID (XOR r2, r2:
/// `TAlias`) stops the thread after the first, as the emulator's step does;
/// it is decoded, and counted as fetched and not issued, never as a bundle.
#[test]
fn a_paired_second_member_that_traps_stops_the_thread_after_the_first() {
    let (a, b, m) = program("ADDI r1, 1\nXOR r2, r2\nHALT");
    assert!(pairs(a, b));
    let mut core = Core::new(timing(), UnFetch::Carried, vec![m.clone()]).with_dual_issue();
    core.run(LIMIT, |_, _| {}).expect("no invariant fails");
    let want = recant_emu::step::run(LIMIT, recant_emu::machine::Res::Run(m));
    assert_eq!(core.outcome(0), want);
    assert_eq!(want.trap(), Some(recant_emu::machine::Trap::TAlias));
    let e = &core.events;
    assert_eq!(
        (e.retired, e.bundles, e.unpaired, e.traps, e.decodes),
        (1, 0, 1, 1, 2)
    );
}
