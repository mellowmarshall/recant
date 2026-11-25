//! The core model against the PISA-T emulator on real programs, forward
//! and backward, compared after every retired instruction and at every
//! stop (`recant_core_model::lockstep`): the emulator's hand-written
//! programs (every opcode and every trap) and the compiled language
//! examples, run as barrel threads five at a time.

use crate::support;

use std::collections::BTreeSet;

use recant_core_model::invariants::Invariant;
use recant_core_model::lockstep::{Lockstep, there_and_back};
use recant_core_model::pipeline::{Core, UnFetch};
use recant_core_model::timing::{EX_LEVELS, EX_SELECT_LEVELS, TICKS, Timing};
use recant_core_model::uop::Class;
use recant_emu::machine::Trap;
use support::{emu_programs, examples, groups, timing};

/// The step limit of each leg.
const LIMIT: u64 = 200_000;

/// Run every group of `machines` there and back; the results.
fn lockstep_all(
    t: Timing,
    u: UnFetch,
    named: &[(String, recant_emu::machine::Machine)],
) -> Vec<Lockstep> {
    groups(named, t.threads)
        .into_iter()
        .map(|(names, ms)| {
            there_and_back(t, u, ms, LIMIT).unwrap_or_else(|e| panic!("{names:?}: {e}"))
        })
        .collect()
}

/// The event counts agree with what the emulator ran: one pass per data
/// instruction by class, one access of five ticks per EXCH or MXOR, one
/// un-fetch per retired instruction, one decode per retired or ID-trapped
/// instruction.
fn counts_agree(r: &Lockstep) {
    let e = &r.events;
    assert_eq!(e.passes, r.emu_classes, "passes by class");
    let ex = timing().ex as u64;
    for c in Class::ALL {
        assert_eq!(e.ex_subcycles[c.index()], ex * e.passes[c.index()], "{c:?}");
    }
    assert_eq!(e.mem_accesses, r.emu_mem, "MEM accesses");
    assert_eq!(e.mem_ticks, 5 * r.emu_mem, "MEM ticks");
    assert_eq!(e.retired, r.emu_classes.iter().sum::<u64>(), "retired");
    assert_eq!(e.unfetch_carried + e.imem_rereads, e.retired, "un-fetches");
    assert_eq!(e.fetches, e.decodes, "every fetched word is decoded");
    let legs = r.legs.iter().flatten();
    assert_eq!(e.traps, legs.count() as u64, "one trap per leg");
}

#[test]
fn the_shape_is_the_same_at_every_pick() {
    let t = timing();
    assert_eq!((t.ex, t.mem, t.depth(), t.threads), (2, 1, 6, 5));
    for (hz, ..) in recant_energy::calibrate::PICKS {
        assert_eq!(Timing::at(hz).expect("a shape"), t, "{hz}");
    }
}

#[test]
fn ex_depth_uses_levels_not_cell_count() {
    use recant_energy::calibrate::{PICKS, SLICE_LEVELS, WORD_LEVELS};
    use recant_spice::lal2_prefix::STAGES;

    let max_level = STAGES
        .iter()
        .map(|s| s.1)
        .max()
        .expect("prefix slice has stages");
    assert_eq!(max_level as f64, SLICE_LEVELS, "slice depth is max level");
    assert_ne!(
        STAGES.len() as f64,
        SLICE_LEVELS,
        "cell count (9) is not circuit depth (4)"
    );
    assert_eq!(WORD_LEVELS, 7.0);
    assert!(
        WORD_LEVELS <= f64::from(TICKS),
        "adder alone fits in one 8-tick cycle"
    );
    assert_eq!(EX_LEVELS, WORD_LEVELS + EX_SELECT_LEVELS);
    for (hz, ..) in PICKS {
        let t = Timing::at(hz).expect("pick shape");
        assert_eq!((t.ex, t.mem, t.depth(), t.threads), (2, 1, 6, 5), "{hz}");
    }
    assert!(Timing::at(42.0).is_err(), "non-pick frequency refused");
    assert!(Timing::at(f64::NAN).is_err(), "NaN frequency refused");
}

#[test]
fn emulator_programs_run_equal_there_and_back() {
    let named = emu_programs();
    assert!(named.len() >= 100, "{} programs", named.len());
    let rs = lockstep_all(timing(), UnFetch::Carried, &named);
    let mut traps = BTreeSet::new();
    for r in &rs {
        counts_agree(r);
        traps.extend(
            r.legs
                .iter()
                .flatten()
                .filter_map(|l| l.trap.map(|t| t.to_string())),
        );
    }
    let all: BTreeSet<_> = Trap::ALL.iter().map(|t| t.to_string()).collect();
    assert_eq!(traps, all, "every trap is met");
}

#[test]
fn language_examples_run_equal_there_and_back() {
    let named = examples();
    assert!(named.len() >= 15, "{} runs", named.len());
    let gs = groups(&named, timing().threads);
    let rs = lockstep_all(timing(), UnFetch::Carried, &named);
    for ((names, _), r) in gs.into_iter().zip(rs) {
        counts_agree(&r);
        // `loop_stops.rc` tests a direct loop entry assertion (`CBNZ r1, ...`
        // at PC 0, #692) that traps immediately with 0 retired instructions.
        for (name, l) in names.iter().zip(&r.legs) {
            let zero_ok = name.starts_with("loop_stops.rc#")
                && l[0].trap == Some(Trap::TCome)
                && l[1].trap == Some(Trap::TPc)
                && l[0].retired == 0
                && l[1].retired == 0;
            assert!(
                (l[0].retired > 0 && l[1].retired > 0) || zero_ok,
                "{name}: {l:?}"
            );
        }
    }
}

/// The fallback un-fetch (a second IMEM read) gives the same runs, with
/// one re-read per retired instruction in place of the carried bits.
#[test]
fn the_imem_reread_fallback_runs_equal() {
    let named: Vec<_> = emu_programs().into_iter().take(20).collect();
    for r in lockstep_all(timing(), UnFetch::Reread, &named) {
        counts_agree(&r);
        assert_eq!(r.events.unfetch_carried, 0);
        assert_eq!(r.events.imem_rereads, r.events.retired);
    }
}

/// With one thread fewer than the hazards need, a thread's ID reads a
/// register its previous instruction writes back in the same cycle:
/// invariant 1 stops the run (no bypass makes it legal).
#[test]
fn one_thread_too_few_breaks_invariant_1() {
    let mut t = timing();
    t.threads -= 1;
    let named = examples();
    let mut core = Core::new(t, UnFetch::Carried, vec![named[0].1.clone()]);
    let v = core.run(LIMIT, |_, _| {}).expect_err("a hazard");
    assert_eq!(v.invariant, Invariant::Interleave, "{v}");
}

/// A single thread issues every N cycles: its CPI is N, and the busy
/// barrel's aggregate is near 1.
#[test]
fn cpi_is_n_for_one_thread_and_near_one_for_a_full_barrel() {
    let t = timing();
    let named = examples();
    let one = there_and_back(t, UnFetch::Carried, vec![named[0].1.clone()], LIMIT).unwrap();
    // N cycles per issue slot (the trapping fetches included), and the
    // drain of each leg
    let (n, e) = (t.threads as u64, &one.events);
    let slots = e.retired + e.traps;
    let drain = 2 * u64::from(t.depth());
    assert!(
        (n * (slots - 2)..=n * slots + drain).contains(&e.cycles),
        "one thread: {} cycles for {} retired",
        e.cycles,
        e.retired
    );
    let full: Vec<_> = (0..t.threads).map(|_| named[0].1.clone()).collect();
    let all = there_and_back(t, UnFetch::Carried, full, LIMIT).unwrap();
    let cpi = all.events.cycles as f64 / all.events.retired as f64;
    assert!(cpi < 1.05, "full barrel: CPI {cpi}");
}
