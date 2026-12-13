//! The idle stopped row (#363, `recant_core_model::stop`): only an idle
//! context whose state is released stops, never one that will run back
//! or whose result the host has yet to read; a released interval stops
//! exactly at the row's break-even and pays one stop and restart; #301's
//! figures are read for the pick they were run at.

use crate::support;

use recant_core_model::energy::{Gating, Hold, Ledger, Prices, Tables};
use recant_core_model::events::{Bits, Events};
use recant_core_model::lockstep::there_and_back;
use recant_core_model::pipeline::{Core, UnFetch};
use recant_core_model::stop::{Restart, Stops, breakeven, contexts};
use recant_emu::machine::{Machine, Res};
use recant_energy::calibrate::TYPICAL;
use support::{emu_programs, examples, groups, timing};

/// The step limit of a run.
const LIMIT: u64 = 200_000;

/// `a` is `b` within one part in 10^9.
fn eq(a: f64, b: f64) -> bool {
    (a - b).abs() <= 1e-9 * b.abs().max(1e-30)
}

fn named(list: Vec<(String, Machine)>, name: &str) -> Machine {
    let m = list.into_iter().find(|(n, _)| n == name);
    m.unwrap_or_else(|| panic!("no {name}")).1
}

#[test]
fn a_there_and_back_interval_is_never_stopped() {
    let n = timing().threads as u64;
    let mut longest = 0;
    for list in [examples(), emu_programs()] {
        for (names, ms) in groups(&list, timing().threads) {
            let k = ms.len() as u64;
            let r = there_and_back(timing(), UnFetch::Carried, ms, LIMIT).expect("equal");
            let e = &r.events;
            // only the contexts with no thread loaded are released
            let released: u64 = e.released_intervals().sum();
            assert_eq!(released, (n - k) * e.cycles, "{names:?}");
            longest = longest.max(e.cycles * n - e.live_contexts - released);
        }
    }
    // idle context-cycles with the state needed, well past every break-even
    assert!(longest > 1_000, "{longest}");
}

#[test]
fn an_interval_before_the_read_is_never_stopped() {
    let n = timing().threads as u64;
    let halt = named(emu_programs(), "op_halt");
    let long = named(examples(), "nested_loops.rc#0");
    let mut core = Core::new(timing(), UnFetch::Carried, vec![halt, long.clone()]);
    core.run(LIMIT, |_, _| {}).expect("no invariant fails");
    let e = core.events.clone();
    // thread 0 halts at once and waits for its result to be read
    let released: u64 = e.released_intervals().sum();
    assert_eq!(released, (n - 2) * e.cycles);
    assert!(e.cycles * n - e.live_contexts - released > 300);
    let s = Stops::of(&e, 1.0);
    assert_eq!((s.stops, s.cycles), (n - 2, (n - 2) * e.cycles));
    // once the host takes it, its idle cycles are released
    let first = e.cycles;
    core.take(0);
    core.load(1, long).expect("a drained thread");
    core.run(LIMIT, |_, _| {}).expect("no invariant fails");
    let e = &core.events;
    let released: u64 = e.released_intervals().sum();
    assert_eq!(released, (n - 2) * e.cycles + (e.cycles - first));
}

/// Released intervals around the break-even `be`: 3 cycles, one cycle
/// under it, at it (rounded up), 100 (above the row's break-even, below
/// #301's own), 9,000 and 10,000; and the ones that stop.
fn around(be: f64) -> (Events, Vec<u64>) {
    let (under, at) = (be.ceil() as u64 - 1, be.ceil() as u64);
    let ev = Events {
        cycles: 10_000,
        live_contexts: 10_000,
        released_ended: vec![3, under, 100, 9_000],
        released_open: vec![0, at, 10_000, 0, 0],
        ..Events::default()
    };
    (ev, vec![100, 9_000, at, 10_000])
}

#[test]
fn a_released_interval_stops_exactly_at_the_break_even_and_pays_once() {
    let t = Tables::committed().expect("the committed tables");
    let p = Prices::at(&t, 10e6, TYPICAL, "stage2-10MHz").expect("the 10 MHz prices");
    let bits = Bits::of(&timing(), 32, &[], 0);
    let r = p.restart;
    for &eta in p.etas() {
        let h = p.hold_at(eta);
        for (end, hold) in [h.0, h.1].into_iter().enumerate() {
            let be = breakeven(&r, hold);
            assert!(eq(be, r.charge() / (hold - r.stopped)));
            assert!(4.0 < be && be < 100.0 && 100.0 < r.breakeven_own(), "{be}");
            let (ev, stop) = around(be);
            let cycles: u64 = stop.iter().sum();
            let l = Ledger::of(&ev, &bits, &p, eta, Gating::Clocked, Hold::Stopped);
            let all = Ledger::of(&ev, &bits, &p, eta, Gating::Clocked, Hold::All);
            let used = [l.stopped.expect("stopped").0, l.stopped.expect("stopped").1][end];
            assert!(eq(used.breakeven, be));
            assert_eq!((used.stops.stops, used.stops.cycles), (4, cycles));
            let clocked = (5 * 10_000 - cycles) as f64 * hold;
            let stopped = cycles as f64 * r.stopped + 4.0 * r.charge();
            let want = 10_000.0 * 1184.0 * hold + 1119.0 * (clocked + stopped);
            assert!(
                eq([l.hold_core.0, l.hold_core.1][end], want),
                "η {eta}, end {end}"
            );
            assert!(eq(l.datapath.0, all.datapath.0));
            assert!([l.hold_core.0, l.hold_core.1][end] < [all.hold_core.0, all.hold_core.1][end]);
        }
    }
}

#[test]
fn the_restart_figures_are_read_for_their_pick() {
    let t = Tables::committed().expect("the committed tables");
    for (hz, name, flavor, vdd) in [
        (1e6, "stage2-1MHz", "SRAM", "0.60"),
        (10e6, "stage2-10MHz", "SRAM", "0.70"),
    ] {
        let p = Prices::at(&t, hz, TYPICAL, name).expect("the prices");
        let r = p.restart;
        assert_eq!(r.stages, 8);
        assert!(eq(r.charge(), r.restart + r.switches));
        assert_eq!(
            Restart::at(&t.restart, hz, TYPICAL, flavor, vdd, 8.0),
            Ok(r)
        );
        // the writer's break-even (`recant-s2lal --restart-tsv`, to 0.1 cycle)
        let row = t
            .restart
            .one(&[
                ("clock_hz", &format!("{hz}")),
                ("corner", "TT"),
                ("temp_c", "25"),
            ])
            .expect("the TT row");
        let written = row.num("breakeven_cycles").expect("a break-even");
        assert!((r.breakeven_own() - written).abs() <= 0.05, "{name}");
    }
    // a ring of another stage count, or another pick's supply, is refused
    assert!(Restart::at(&t.restart, 10e6, TYPICAL, "SRAM", "0.70", 9.0).is_err());
    assert!(Restart::at(&t.restart, 10e6, TYPICAL, "SRAM", "0.60", 8.0).is_err());
}

/// The context-cycles of `c`'s run released, beyond its `empty` contexts
/// with no thread loaded (released every cycle).
fn released_beyond(c: &Core, empty: u64) -> u64 {
    c.events.released_intervals().sum::<u64>() - empty * c.events.cycles
}

#[test]
fn a_load_or_set_dir_makes_a_taken_context_needed_again() {
    let halt = named(emu_programs(), "op_halt");
    let long = named(examples(), "nested_loops.rc#0");
    // taken, then loaded again: it halts and waits, needed, for the read
    let mut core = Core::new(timing(), UnFetch::Carried, vec![halt.clone(), long.clone()]);
    core.run(LIMIT, |_, _| {}).expect("no invariant fails");
    assert!(core.take(0).trap().is_some());
    core.load(0, halt.clone()).expect("a drained thread");
    core.load(1, long.clone()).expect("a drained thread");
    core.run(LIMIT, |_, _| {}).expect("no invariant fails");
    assert_eq!(released_beyond(&core, 3), 0);
    // taken, then restarted backward: needed while it runs back and waits
    let mut core = Core::new(timing(), UnFetch::Carried, vec![halt, long]);
    core.run(LIMIT, |_, _| {}).expect("no invariant fails");
    for t in 0..2 {
        let back = core.take(t).machine().dir.flip();
        core.set_dir(t, back).expect("a drained thread");
    }
    core.run(LIMIT, |_, _| {}).expect("no invariant fails");
    assert_eq!(released_beyond(&core, 3), 0);
}

#[test]
fn a_released_run_ends_at_a_load_and_starts_again_at_the_next_take() {
    let halt = named(emu_programs(), "op_halt");
    let long = named(examples(), "nested_loops.rc#0");
    let mut core = Core::new(timing(), UnFetch::Carried, vec![halt.clone(), long.clone()]);
    let again = |core: &mut Core| {
        core.load(1, long.clone()).expect("a drained thread");
        core.run(LIMIT, |_, _| {}).expect("no invariant fails");
        core.events.cycles
    };
    core.run(LIMIT, |_, _| {}).expect("no invariant fails");
    let c1 = core.events.cycles;
    core.take(0);
    let c2 = again(&mut core); // thread 0 released over the whole run
    assert_eq!(core.events.released_open[0], c2 - c1);
    core.load(0, halt).expect("a drained thread");
    let c3 = again(&mut core); // loaded: needed, its released run ended
    assert_eq!(core.events.released_ended, vec![c2 - c1]);
    assert_eq!(core.events.released_open[0], 0);
    core.take(0);
    let c4 = again(&mut core); // released again, from zero
    assert_eq!(core.events.released_ended, vec![c2 - c1]);
    assert_eq!(core.events.released_open[0], c4 - c3);
    assert_eq!(released_beyond(&core, 3), (c2 - c1) + (c4 - c3));
}

#[test]
fn a_running_thread_taken_is_not_released() {
    let short = named(examples(), "fibonacci.rc#0");
    let long = named(examples(), "nested_loops.rc#0");
    let mut core = Core::new(timing(), UnFetch::Carried, vec![long, short]);
    core.run(10, |_, _| {}).expect("no invariant fails");
    // the host reads thread 1 while it can still run; `run` resumes it
    assert!(matches!(core.take(1), Res::Run(_)));
    core.run(LIMIT, |_, _| {}).expect("no invariant fails");
    assert!(core.outcome(1).trap().is_some());
    let e = &core.events;
    // it stopped early and waits, needed, for its result to be read
    assert!(e.cycles * 5 - e.live_contexts - 3 * e.cycles > 100);
    assert_eq!(released_beyond(&core, 3), 0);
}

#[test]
fn an_interval_as_long_as_a_whole_break_even_stops() {
    // a held bit at 1 J per cycle against a charge of 50 J: break-even 50
    let r = Restart {
        stages: 8,
        clocked: 0.0,
        stopped: 0.0,
        restart: 0.0,
        switches: 50.0,
    };
    let bits = Bits::of(&timing(), 32, &[], 0);
    let ev = Events {
        cycles: 1_000,
        live_contexts: 1_000,
        released_ended: vec![49],
        released_open: vec![0, 50, 0, 0, 0],
        ..Events::default()
    };
    let s = contexts(&ev, &bits, &r, 1.0);
    assert_eq!(s.breakeven, 50.0);
    assert_eq!((s.stops.stops, s.stops.cycles), (1, 50));
}
