//! The energy ledger adds up: each part of a real run's ledger is its
//! event count times its per-event price times its bit count, the bit
//! counts and the class prices are checked as literals, and one price is
//! checked against the committed tables' numbers; the idle stopped row
//! (#363) stops an idle interval only at the break-even and pays once.

mod support;

use recant_core_model::energy::{Gating, Hold, Ledger, Prices, Tables};
use recant_core_model::events::{Bits, Events, thread_bits};
use recant_core_model::lockstep::there_and_back;
use recant_core_model::pipeline::UnFetch;
use recant_core_model::stop::{Stops, breakeven};
use support::{examples, groups, timing};

/// `a` is `b` within one part in 10^9.
fn eq(a: f64, b: f64) -> bool {
    (a - b).abs() <= 1e-9 * b.abs().max(1e-30)
}

fn eq2(a: (f64, f64), b: (f64, f64)) -> bool {
    eq(a.0, b.0) && eq(a.1, b.1)
}

#[test]
fn the_core_holds_n_contexts_and_its_latches() {
    let b = Bits::of(&timing(), 32, &[3, 0, 7], 100);
    assert_eq!(thread_bits(32), 31 * 32 + 31 * 2 + 32 + 32 + 1);
    assert_eq!(b.context, 1119);
    assert_eq!(b.contexts, 5);
    assert_eq!(b.latches, 64 + 5 * 224);
    assert_eq!(b.core(), 6779);
    assert_eq!(b.mem, 10 * 32);
    assert_eq!(b.imem, 100 * 32);
}

#[test]
fn the_ledger_parts_add_up_from_events_prices_and_bits() {
    let t = Tables::committed().expect("the committed tables");
    let p = Prices::at(&t, 10e6, "stage2-10MHz").expect("the 10 MHz prices");
    // the [I] memory class and E_CMOS of the set, as literals
    assert_eq!(p.memory_k, (1.14, 1.29));
    assert!(eq2(p.cmos, (15.14e-12, 39.20e-12)), "{:?}", p.cmos);
    // a held bit per cycle at η 0.9858: the RF row's hold 77.336 aJ plus
    // (1 − η)·r·delivered, r 3.4628..3.6516 (the #18 bank), as numbers
    assert!(eq2(
        p.hold_at(0.9858),
        (3.275157872960518e-16, 3.411509245091586e-16)
    ));
    let named = examples();
    let (_, ms) = groups(&named, timing().threads).swap_remove(0);
    let nregs = ms[0].regs.len();
    let words = ms[0].prog.len();
    let r = there_and_back(timing(), UnFetch::Carried, ms, 200_000).expect("equal");
    let e = &r.events;
    assert!(e.mem_accesses > 0 && e.live_contexts > 0);
    let bits = Bits::of(&timing(), nregs, &[40, 40], words);
    for &eta in p.etas() {
        let (pass, hold) = (p.pass_at(eta), p.hold_at(eta));
        let times = |x: (f64, f64), n: f64| (x.0 * n, x.1 * n);
        let class = |n: u64| (n as f64 * 1.14 * 15.14e-12, n as f64 * 1.29 * 39.20e-12);
        let l = Ledger::of(e, &bits, &p, eta, Gating::Clocked, Hold::All);
        assert!(eq2(l.datapath, times(pass, e.cycles as f64)));
        assert!(eq2(l.hold_core, times(hold, (e.cycles * 6779) as f64)));
        assert!(eq2(l.hold_mem, times(hold, (e.cycles * 80 * 32) as f64)));
        assert!(eq2(l.memory, class(e.mem_accesses)));
        assert!(eq2(l.imem_reads, class(e.fetches)));
        assert!(eq2(
            l.imem_hold,
            times(hold, (e.cycles * words as u64 * 32) as f64)
        ));
        assert!(eq2(l.pc_add, times(pass, e.decodes as f64)));
        let c = l.core();
        assert!(eq2(
            c,
            (l.datapath.0 + l.hold_core.0, l.datapath.1 + l.hold_core.1)
        ));
        let i = Ledger::of(e, &bits, &p, eta, Gating::Ideal, Hold::Live);
        assert!(eq2(i.datapath, times(pass, e.data_passes() as f64)));
        let live = e.cycles * bits.latches + e.live_contexts * 1119;
        assert!(eq2(i.hold_core, times(hold, live as f64)));
        let f = Ledger::full_barrel(&bits, &p, eta);
        assert!(eq2(f, (pass.0 + 6779.0 * hold.0, pass.1 + 6779.0 * hold.1)));
    }
}

#[test]
fn the_idle_intervals_cover_the_idle_context_cycles() {
    let named = examples();
    let (_, ms) = groups(&named, timing().threads).swap_remove(0);
    let r = there_and_back(timing(), UnFetch::Carried, ms, 200_000).expect("equal");
    let e = &r.events;
    let idle: u64 = e.idle_intervals().sum();
    assert_eq!(idle, e.cycles * timing().threads as u64 - e.live_contexts);
    assert_eq!(e.idle_open.len(), timing().threads);
    assert!(e.idle_intervals().all(|n| n > 0));
}

#[test]
fn the_restart_figures_are_read_from_301s_table() {
    let t = Tables::committed().expect("the committed tables");
    for (hz, name) in [(1e6, "stage2-1MHz"), (10e6, "stage2-10MHz")] {
        let p = Prices::at(&t, hz, name).expect("the prices");
        let r = p.restart;
        assert_eq!(r.stages, 8);
        assert!(eq(r.charge(), r.restart + r.switches));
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
}

#[test]
fn an_idle_interval_stops_only_at_the_break_even_and_pays_once() {
    let t = Tables::committed().expect("the committed tables");
    let p = Prices::at(&t, 10e6, "stage2-10MHz").expect("the 10 MHz prices");
    let bits = Bits::of(&timing(), 32, &[], 0);
    let ev = Events {
        cycles: 10_000,
        live_contexts: 10_000,
        idle_ended: vec![3, 9_000],
        idle_open: vec![0, 0, 10_000, 9, 0],
        ..Events::default()
    };
    let r = p.restart;
    for &eta in p.etas() {
        let h = p.hold_at(eta);
        let l = Ledger::of(&ev, &bits, &p, eta, Gating::Clocked, Hold::Stopped);
        let all = Ledger::of(&ev, &bits, &p, eta, Gating::Clocked, Hold::All);
        let end = |h: f64| {
            let be = breakeven(&r, h);
            // 3 and 9 cycles stay clocked, 9,000 and 10,000 stop
            assert!(9.0 < be && be < 9_000.0, "{be}");
            assert!(eq(be, r.charge() / (h - r.stopped)));
            let stopped = 19_000.0 * r.stopped + 2.0 * r.charge();
            let clocked = (5 * 10_000 - 19_000) as f64 * h;
            10_000.0 * 1184.0 * h + 1119.0 * (clocked + stopped)
        };
        assert!(eq2(l.hold_core, (end(h.0), end(h.1))));
        assert!(eq2(l.datapath, all.datapath));
        assert!(l.hold_core.0 < all.hold_core.0 && l.hold_core.1 < all.hold_core.1);
        let s = Stops::of(&ev, breakeven(&r, h.0));
        assert_eq!((s.stops, s.cycles), (2, 19_000));
    }
}
