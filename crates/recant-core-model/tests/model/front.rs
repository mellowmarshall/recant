//! The front end (#410) adds up: the ISA's facts derived from the encoding
//! and the decoder are the ISA's, each block's [I] count is its gate
//! structure on them, a pass is exactly 504 logic stages at every pick,
//! and each front-end line of a real run is its count times its price.

use crate::support;

use recant_core_model::energy::{Gating, Hold, Ledger, Prices, Tables};
use recant_core_model::events::{
    Bits, SECOND_LANE_PORTS, second_lane_latch_bits, second_lane_proxy_bits,
};
use recant_core_model::front::{Front, IdParts, Isa, Lines, READ_SE, port_decoder, thread_select};
use recant_core_model::lockstep::there_and_back_on;
use recant_core_model::report::{dual_verdict, pays_at};
use recant_energy::WORD_BITS;
use recant_energy::calibrate::TYPICAL;
use support::{examples, groups, timing};

/// `a` is `b` within one part in 10^9.
fn eq(a: f64, b: f64) -> bool {
    (a - b).abs() <= 1e-9 * b.abs().max(1e-30)
}

fn eq2(a: (f64, f64), b: (f64, f64)) -> bool {
    eq(a.0, b.0) && eq(a.1, b.1)
}

fn times(x: (f64, f64), n: f64) -> (f64, f64) {
    (x.0 * n, x.1 * n)
}

fn add(a: (f64, f64), b: (f64, f64)) -> (f64, f64) {
    (a.0 + b.0, a.1 + b.1)
}

#[test]
fn the_isa_facts_are_derived_from_the_encoding_and_the_decoder() {
    let i = Isa::get();
    assert_eq!(
        (i.legal, i.opcode_bits, i.field_bits, i.reg_bits),
        (33, 6, 26, 5)
    );
    // the encoding table's rows with one used-bit mask each: F1 F2 (6), F1
    // F2 F3 (5), F1 (9), F1 sh (2), F1 F2 sh (2), F1 imm16 (6), off26 (2),
    // HALT (1)
    let mut formats = i.formats.clone();
    formats.sort_unstable();
    assert_eq!(formats, [1, 2, 2, 2, 5, 6, 6, 9]);
    assert_eq!(i.reserving.len(), 26);
    // reads in ID, writes and uncomputes in WB: CSWAP/ANDX, SWAP, ANDX
    assert_eq!((i.reads, i.writes, i.uncomputes, i.ports()), (3, 2, 2, 7));
    // invariant 2's aliasing: (F1, F2), (F1, F3), (F2, F3)
    assert_eq!(i.alias_pairs, 3);
    assert_eq!(i.users, [30, 13, 5, 21, 2, 21, 4]);
    assert_eq!(i.fields, [1, 1, 1, 2, 2, 2, 1]);
    assert_eq!(i.traps, 12);
}

#[test]
fn each_block_is_its_gate_structure_on_the_isa_and_the_shape() {
    let id = IdParts::of(Isa::get());
    assert_eq!(
        id,
        IdParts {
            opcode: 65 + 10,
            canonical: 25 + 80 + 26 + 25 + 1,
            enables: 89 + 3 * 5,
            immediates: 32 + 6,
            traps: 24 + 6 + 8 + 27 + 3 + 2 + 62 + 2 + 11,
            br_checks: 31 + 63,
            resolve: 32 + 96 + 32 + 32,
        }
    );
    assert_eq!((id.lane1(), id.lane2()), (805, 519));
    let f = Front::of(&timing(), 32);
    // 7 ports, each a 5 → 31 decoder (51) and 31 × N = 155 thread selects
    assert_eq!((f.ports, f.rows), (7 * (51 + 155), 7 * 155));
    assert_eq!((f.id, f.redecode, f.bits), (805, 3 * 65, 5 + 6 + 5 + 5 * 4));
    assert_eq!((f.lane2, f.lane2_bits), (0, 0));
    // a stop code of 4 bits (12 traps and none); 31 rows of 34 bits read;
    // 3 reads and 2 uncomputes per lane
    assert_eq!((f.stop_bits, f.read_bits, f.read_ports), (4, 31 * 34, 5));
    let two = f.with_second_lane(&timing());
    let bundle = 12 * 9 + 12 + 23;
    assert_eq!(two.lane2, 519 + 7 * 206 + 3 * 65 + bundle);
    assert_eq!((two.lane2_rows, two.lane2_bits), (7 * 155, 6 + 5));
    assert_eq!(two.read_ports, 10);
    let bare = two.without_thread_select();
    assert_eq!((bare.ports, bare.rows), (7 * 51, 0));
    assert_eq!(bare.lane2, two.lane2 - 7 * 155);
    // the bits carry the counts; the second lane takes off #404's proxy
    let b = Bits::of(&timing(), 32, &[], 0);
    assert_eq!((b.front, b.lane2_proxy), (f, 0));
    let b2 = b.with_second_lane(&timing(), 32);
    assert_eq!(
        (b2.front, b2.lane2, b2.lane2_proxy),
        (two, 1583, 5 * 63 + 12 * 6 + 12)
    );
}

#[test]
fn a_pass_is_504_logic_stages_at_every_pick() {
    let t = Tables::committed().expect("the committed tables");
    for p in Prices::all(&t).expect("prices at every pick") {
        let n = 32.0 * 7.0 / 4.0 * 9.0;
        assert!(eq2(p.pass, times(p.stage, n)), "{}", p.name);
        assert!(eq2(p.pass_dlv, times(p.stage_dlv, n)), "{}", p.name);
        for &eta in p.etas() {
            assert!(eq2(p.pass_at(eta), times(p.stage_at(eta), n)), "{}", p.name);
            // the front end's lines of one clocked cycle (no read), fJ (an SE
            // in aJ), beside the core's clocked cycle with every context held
            // and the share it adds (%)
            let one = Bits::of(&timing(), 32, &[], 0);
            for (bits, issue) in [
                (one, "single"),
                (one.with_second_lane(&timing(), 32), "dual"),
            ] {
                let c = Lines::of(&one_cycle(), &bits, &p, eta, Gating::Clocked);
                let f = |x: (f64, f64)| format!("{:.1}–{:.1}", x.0 * 1e15, x.1 * 1e15);
                let core = Ledger::full_barrel(&bits, &p, eta);
                println!(
                    "| {} | {eta} | {issue} | {} | {} | {} | {} | {} | {} | {} | {} | {} | {} |",
                    p.name,
                    f(times(p.stage_at(eta), 1e3)),
                    f(c.id),
                    f(c.pc_add),
                    f(c.rf_ports),
                    f(c.control),
                    f(c.lane2),
                    f(times(c.lane2_proxy, -1.0)),
                    f(c.added()),
                    f(core),
                    f((c.added().0 / core.0 * 1e-13, c.added().1 / core.1 * 1e-13)),
                );
            }
        }
    }
}

/// One cycle, nothing read.
fn one_cycle() -> recant_core_model::events::Events {
    recant_core_model::events::Events {
        cycles: 1,
        ..Default::default()
    }
}

#[test]
fn the_front_lines_are_counts_times_prices() {
    let t = Tables::committed().expect("the committed tables");
    let p = Prices::at(&t, 10e6, TYPICAL, "stage2-10MHz").expect("the 10 MHz prices");
    let named = examples();
    let (_, ms) = groups(&named, timing().threads).swap_remove(0);
    let nregs = ms[0].regs.len();
    let one = Bits::of(&timing(), nregs, &[40], 10);
    let two = one.with_second_lane(&timing(), nregs);
    for (bits, dual) in [(one, false), (two, true)] {
        let core = support::core(timing(), ms.clone(), dual);
        let e = there_and_back_on(core, 200_000).expect("equal").events;
        assert!(e.id_reads > 0 && e.wb_uncomputes > 0 && e.rf_writes > 0);
        assert!(e.id_reads >= e.wb_uncomputes + e.rf_writes);
        assert_eq!(e.bundles > 0, dual);
        let f = bits.front;
        let reads = ((e.id_reads + e.wb_uncomputes) * READ_SE) as f64;
        let c = e.cycles as f64;
        for &eta in p.etas() {
            let (s, h, pass) = (p.stage_at(eta), p.hold_at(eta), p.pass_at(eta));
            let l = Ledger::of(&e, &bits, &p, eta, Gating::Clocked, Hold::All);
            let x = l.front;
            assert!(eq2(x.id, times(s, c * 805.0)));
            assert!(eq2(x.pc_add, times(pass, c)));
            assert!(eq2(x.rf_ports, times(s, c * 1442.0 + reads)));
            assert!(eq2(x.control, add(times(s, c * 195.0), times(h, c * 36.0))));
            let lane2 = (f.lane2 as f64, f.lane2_bits as f64);
            assert!(eq2(
                x.lane2,
                add(times(s, c * lane2.0), times(h, c * lane2.1))
            ));
            assert!(eq2(x.lane2_proxy, times(h, c * bits.lane2_proxy as f64)));
            let sum = [x.id, x.pc_add, x.rf_ports, x.control, x.lane2]
                .into_iter()
                .fold(times(x.lane2_proxy, -1.0), add);
            assert!(eq2(l.core_restated(), add(l.core(), sum)));
            // ideal: each lane's front end per instruction it decodes
            let i = Lines::of(&e, &bits, &p, eta, Gating::Ideal);
            let n1 = (e.decodes - e.bundles) as f64;
            assert!(eq2(i.id, times(s, n1 * 805.0)));
            assert!(eq2(i.pc_add, times(pass, n1)));
            assert!(eq2(
                i.lane2,
                add(times(s, e.bundles as f64 * lane2.0), times(h, c * lane2.1))
            ));
            // a full barrel's slot: the clocked cycle with its front end,
            // over the instructions per slot, and the reads per instruction
            let k = e.per_slot();
            let r = (e.id_reads + e.wb_uncomputes) as f64 / e.retired as f64;
            let cycle = add(
                Ledger::full_barrel_per_slot(&bits, &p, eta, 1.0),
                Lines::cycle(&bits, &p, eta),
            );
            let want = add(times(cycle, 1.0 / k), times(s, r * READ_SE as f64));
            assert!(eq2(
                Ledger::full_barrel_restated(&bits, &p, eta, k, r),
                want
            ));
            let one_cycle = Lines::of(
                &recant_core_model::events::Events {
                    cycles: 1,
                    ..Default::default()
                },
                &bits,
                &p,
                eta,
                Gating::Clocked,
            );
            assert!(eq2(Lines::cycle(&bits, &p, eta), one_cycle.added()));
        }
    }
}

/// With idle contexts stopped the front end stays clocked: its lines are
/// those of every context held; the per-context share it would save, were
/// it to stop with its contexts, is the thread-select rows and stop code
/// of each context-cycle stopped; the further read gates' upper side is a
/// share of the contexts' hold as held.
#[test]
fn under_idle_stopped_the_front_end_stays_clocked() {
    let t = Tables::committed().expect("the committed tables");
    let p = Prices::at(&t, 10e6, TYPICAL, "stage2-10MHz").expect("the 10 MHz prices");
    let named = examples();
    // three machines on five contexts: two have no thread loaded, released
    let (_, ms) = groups(&named, 3).swap_remove(0);
    let nregs = ms[0].regs.len();
    let one = Bits::of(&timing(), nregs, &[40], 10);
    let two = one.with_second_lane(&timing(), nregs);
    for (bits, dual, rows) in [(one, false, 7.0 * 31.0), (two, true, 14.0 * 31.0)] {
        let core = support::core(timing(), ms.clone(), dual);
        let e = there_and_back_on(core, 200_000).expect("equal").events;
        let c = e.cycles as f64;
        for &eta in p.etas() {
            let (s, h) = (p.stage_at(eta), p.hold_at(eta));
            let all = Ledger::of(&e, &bits, &p, eta, Gating::Clocked, Hold::All);
            let st = Ledger::of(&e, &bits, &p, eta, Gating::Clocked, Hold::Stopped);
            let (a, x) = (all.front, st.front);
            let parts = |l: Lines| {
                [
                    l.id,
                    l.pc_add,
                    l.rf_ports,
                    l.control,
                    l.lane2,
                    l.lane2_proxy,
                ]
            };
            assert_eq!(parts(a), parts(x));
            assert!(eq2(
                add(st.core_restated(), times(st.core(), -1.0)),
                a.added()
            ));
            let (lo, hi) = st.stopped.expect("stopped");
            assert!(lo.stops.cycles > 0 && hi.stops.cycles > 0);
            let per = |i: usize| rows * [s.0, s.1][i] + 4.0 * [h.0, h.1][i];
            let saved = (
                per(0) * lo.stops.cycles as f64,
                per(1) * hi.stops.cycles as f64,
            );
            assert!(eq2(x.stoppable, saved));
            assert_eq!(a.stoppable, (0.0, 0.0));
            assert!(eq2(
                st.core_context_share_stopped(),
                add(st.core_restated(), times(saved, -1.0))
            ));
            // the read gates' upper side: 2 of the ring's 8 stages per
            // further read-type port, on the 31 × 34 read bits of 1,119
            let ports = if dual { 9.0 } else { 4.0 };
            let share = 2.0 / 8.0 * ports * 1054.0 / 1119.0;
            let latches = times(h, c * (bits.latches + bits.lane2) as f64);
            for l in [all, st] {
                let ctx = add(l.hold_core, times(latches, -1.0));
                assert!(eq2(l.front.read_gates, times(ctx, share)));
                assert!(eq2(
                    l.core_read_gates(),
                    add(l.core_restated(), times(ctx, share))
                ));
            }
        }
    }
}

/// #413: #404's second lane priced the first lane's way. #404's proxy
/// counts each of its 5 ports a 32-bit data latch (the 160 bits the second
/// lane's stage latches already hold as operand copies and results) and
/// its word lines, with no thread select and no WB uncompute port; the
/// first lane's functions give the 7 ports with the thread select, the ID,
/// the re-decodes and the bundle check as logic. The one line is the
/// restated core's and #413's figure's: #413's core is the restated core
/// less the first lane's front end, and the core itself for single issue.
#[test]
fn the_second_lane_is_priced_the_first_lanes_way() {
    let isa = Isa::get();
    let f = Front::of(&timing(), 32);
    let two = f.with_second_lane(&timing());
    // #404's proxy: 5 ports × (32 data-latch bits + 31 word lines), and the
    // bundle check's 12 compares of 5 index bits and an equal bit, and 12 flags
    let (ports404, latch404) = (
        SECOND_LANE_PORTS * (31 + WORD_BITS),
        SECOND_LANE_PORTS * WORD_BITS,
    );
    assert_eq!((ports404, latch404), (315, 160));
    assert_eq!(second_lane_proxy_bits(32), ports404 + 12 * 6 + 12);
    assert_eq!(second_lane_latch_bits(&timing()), 1184);
    // #413: the 7 ports are #404's 5 and the 2 uncomputes, each its decoder
    // and its thread select; no data latch
    assert_eq!(isa.ports(), SECOND_LANE_PORTS + isa.uncomputes);
    assert_eq!(
        f.ports,
        isa.ports() * (port_decoder(isa, 32) + thread_select(32, 5))
    );
    let bundle = two.lane2 - IdParts::of(isa).lane2() - f.ports - f.redecode;
    assert_eq!((bundle, two.lane2, two.lane2_bits), (143, 2299, 11));
    let t = Tables::committed().expect("the committed tables");
    println!(
        "#413: the second lane per clocked cycle, fJ, low to high: #404 as merged (1,583 held bits [I] and an EX \
         pass) against the first lane's way (its 1,184 latch bits, its front end's 2,299 SE and 11 held bits, \
         and an EX pass); the ports alone, #404's 315 proxy bits against the 7 ports' 1,442 SE.\n\n\
         | pick | η | #404 as merged | of it, the ports | #413 | of it, latches | ports | ID | re-decodes | \
         bundle check | control bits | EX pass | #413 / #404 | ports, #413 / #404 |\n\
         |---|---|---|---|---|---|---|---|---|---|---|---|---|---|"
    );
    let bits = Bits::of(&timing(), 32, &[], 0).with_second_lane(&timing(), 32);
    for p in Prices::all(&t).expect("prices at every pick") {
        for &eta in p.etas() {
            let (s, h, pass) = (p.stage_at(eta), p.hold_at(eta), p.pass_at(eta));
            let fj = |x: (f64, f64)| format!("{:.1}–{:.1}", x.0 * 1e15, x.1 * 1e15);
            let k = |x: (f64, f64), y: (f64, f64)| format!("{:.2}–{:.2}", x.0 / y.0, x.1 / y.1);
            let was = add(times(h, bits.lane2 as f64), pass);
            let lines = Lines::of(&one_cycle(), &bits, &p, eta, Gating::Clocked);
            let latches = times(h, (bits.lane2 - bits.lane2_proxy) as f64);
            let now = add(add(times(h, bits.lane2 as f64), lines.lane2_added()), pass);
            assert!(eq2(now, add(add(latches, lines.lane2), pass)));
            let ports = (times(h, ports404 as f64), times(s, f.ports as f64));
            println!(
                "| {} | {eta} | {} | {} | {} | {} | {} | {} | {} | {} | {} | {} | {} | {} |",
                p.name,
                fj(was),
                fj(ports.0),
                fj(now),
                fj(latches),
                fj(ports.1),
                fj(times(s, IdParts::of(isa).lane2() as f64)),
                fj(times(s, f.redecode as f64)),
                fj(times(s, bundle as f64)),
                fj(times(h, two.lane2_bits as f64)),
                fj(pass),
                k(now, was),
                k(ports.1, ports.0),
            );
        }
    }
    // one source: on a real run, #413's core is the core with the second
    // lane's line for #404's proxy, the restated core less the first lane's
    // front end; for single issue the core
    let p = Prices::at(&t, 10e6, TYPICAL, "stage2-10MHz").expect("the 10 MHz prices");
    let named = examples();
    let (_, ms) = groups(&named, timing().threads).swap_remove(0);
    let nregs = ms[0].regs.len();
    let one = Bits::of(&timing(), nregs, &[40], 10);
    for (bits, dual) in [(one, false), (one.with_second_lane(&timing(), nregs), true)] {
        let e = there_and_back_on(support::core(timing(), ms.clone(), dual), 200_000)
            .expect("equal")
            .events;
        let (k, r) = (
            e.per_slot(),
            (e.id_reads + e.wb_uncomputes) as f64 / e.retired as f64,
        );
        for &eta in p.etas() {
            for hold in [Hold::All, Hold::Stopped] {
                let l = Ledger::of(&e, &bits, &p, eta, Gating::Clocked, hold);
                let x = l.front;
                let lane2 = add(x.lane2, times(x.lane2_proxy, -1.0));
                assert!(eq2(l.core_lane2(), add(l.core(), lane2)));
                assert!(eq2(l.core_restated(), add(l.core_lane2(), x.lane1())));
                if !dual {
                    assert_eq!(l.core_lane2(), l.core());
                }
            }
            let c = Lines::of(&one_cycle(), &bits, &p, eta, Gating::Clocked);
            let barrel = Ledger::full_barrel_per_slot(&bits, &p, eta, 1.0);
            let fb = Ledger::full_barrel_lane2(&bits, &p, eta, k);
            assert!(eq2(fb, times(add(barrel, c.lane2_added()), 1.0 / k)));
            let re = add(
                times(c.lane1(), 1.0 / k),
                times(p.stage_at(eta), r * READ_SE as f64),
            );
            assert!(eq2(
                Ledger::full_barrel_restated(&bits, &p, eta, k, r),
                add(fb, re)
            ));
        }
    }
}

/// ρ* = 2·(1 − e₁/e₂) at each end: 0 when dual issue costs no more per
/// cycle, 1 when it costs twice as much (every instruction paired halves
/// the cycles), above 1 beyond, below 0 when it costs less; and the
/// verdict from the ratios, whichever way round each range is.
#[test]
fn the_break_even_and_the_verdict_follow_their_figures() {
    assert_eq!(pays_at((1.0, 3.0), (1.0, 3.0)), (0.0, 0.0));
    assert_eq!(pays_at((1.0, 3.0), (2.0, 6.0)), (1.0, 1.0));
    assert_eq!(pays_at((1.0, 3.0), (4.0, 4.0)), (1.5, 0.5));
    assert_eq!(pays_at((2.0, 2.0), (1.0, 1.0)), (-2.0, -2.0));
    assert_eq!(dual_verdict(&[(1.2, 1.1), (1.01, 1.3)]), "costs energy");
    assert_eq!(dual_verdict(&[(0.9, 0.8), (0.99, 0.7)]), "saves energy");
    assert_eq!(dual_verdict(&[(1.2, 1.1), (0.995, 1.004)]), "breaks even");
    assert_eq!(dual_verdict(&[(1.2, 1.1), (1.0, 1.1)]), "breaks even");
}
