//! The energy ledger adds up: each part of a real run's ledger is its
//! event count times its per-event price times its bit count, the bit
//! counts and the class prices are checked as literals, and one price is
//! checked against the committed tables' numbers.

use crate::support;

use recant_core_model::energy::{Gating, Hold, Ledger, Prices, Tables};
use recant_core_model::events::{Bits, thread_bits};
use recant_core_model::lockstep::there_and_back;
use recant_core_model::pipeline::UnFetch;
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
    // a held bit per cycle at η 0.985: the RF row's hold 77.336 aJ plus
    // (1 − η)·r·delivered, r 3.4546..3.6667 (the #18 bank), as numbers
    let h = p.hold_at(0.985);
    assert!(
        eq2(h, (3.4218425721419283e-16, 3.6208178559338545e-16)),
        "{h:?}"
    );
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

/// The second lane of dual issue (#404), every part [I]: its latches as
/// wide as the first lane's, five register-file ports (32 data bits and a
/// word line per stored register each), the bundle check (12 compares of
/// 5 index bits and an equal bit, 12 flags); held every cycle, its EX
/// clocked every cycle, and a full barrel's slot issuing the run's
/// instructions per slot.
#[test]
fn the_second_lane_is_priced_as_held_bits_and_a_second_datapath() {
    let t = Tables::committed().expect("the committed tables");
    let p = Prices::at(&t, 10e6, "stage2-10MHz").expect("the 10 MHz prices");
    let one = Bits::of(&timing(), 32, &[3], 100);
    let two = one.with_second_lane(&timing(), 32);
    assert_eq!((one.lane2, one.lanes()), (0, 1));
    assert_eq!(
        two.lane2,
        (64 + 5 * 224) + 5 * (32 + 31) + 12 * (5 + 1) + 12
    );
    assert_eq!((two.lane2, two.lanes(), two.core()), (1583, 2, 6779 + 1583));
    let named = examples();
    let (_, ms) = groups(&named, timing().threads).swap_remove(0);
    let core = support::core(timing(), ms, true);
    let r = recant_core_model::lockstep::there_and_back_on(core, 200_000).expect("equal");
    let e = &r.events;
    assert!(e.bundles > 0 && e.per_slot() > 1.0);
    for &eta in p.etas() {
        let (pass, hold) = (p.pass_at(eta), p.hold_at(eta));
        let times = |x: (f64, f64), n: f64| (x.0 * n, x.1 * n);
        for h in [Hold::All, Hold::Live] {
            let (a, b) = (
                Ledger::of(e, &one, &p, eta, Gating::Clocked, h),
                Ledger::of(e, &two, &p, eta, Gating::Clocked, h),
            );
            assert!(eq2(b.datapath, times(pass, (2 * e.cycles) as f64)));
            let extra = times(hold, (e.cycles * 1583) as f64);
            assert!(eq2(
                b.hold_core,
                (a.hold_core.0 + extra.0, a.hold_core.1 + extra.1)
            ));
        }
        let k = e.per_slot();
        let f = Ledger::full_barrel_per_slot(&two, &p, eta, k);
        let cycle = |i: usize| [pass.0, pass.1][i] * 2.0 + 8362.0 * [hold.0, hold.1][i];
        assert!(eq2(f, (cycle(0) / k, cycle(1) / k)));
    }
}
