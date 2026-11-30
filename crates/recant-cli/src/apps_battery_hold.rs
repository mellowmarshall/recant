//! App 4's EXCH-RAM standing hold (#54, #1001): a working set held in the
//! #740 bank, against App 3's compute on `qcnn` at each set whose pick
//! has a bank slice. The hold per bit and cycle is the set's own
//! ([`Prices::memory`], the `omitted` line of its params: the bank's
//! standing hold at the memory class's ends) [SIM on I]; the stopped bit
//! is #301's domain stop and restart ([`Prices::restart`]; `switches_j`
//! [I]) standing in for a stopped EXCH sub-column [I].
//!
//! Over one App 3 window of `n` cycles (busy and ring-up, the event's
//! active time at the set's clock), `b` bits cost `b · hold · n` held and
//! `b · (stopped · n + restart + switches)` stopped; held continuously at
//! the clock `f` they draw `b · hold · f` and `b · stopped · f`.

use std::fmt::Write;

use recant_energy::calibrate::Pair;
use recant_engine::prices::Prices;

use crate::apps_auv::pair;
use crate::apps_battery::{Event, VIB_APP};
use crate::apps_battery_md::band;
use crate::apps_battery_radio::piezo;

/// The working sets of the table, KiB [I].
pub const WORKING_KIB: [u32; 4] = [1, 4, 16, 64];

/// Bits in one KiB.
pub const KIB_BITS: f64 = 8.0 * 1024.0;

/// The hold of `bits` held bits over `cycles` at hold `h` per bit and
/// cycle, J (low..high).
pub fn held_j(h: Pair, bits: f64, cycles: f64) -> Pair {
    (bits * h.0 * cycles, bits * h.1 * cycles)
}

/// The cost of `bits` stopped bits over `cycles` at `p`: each bit's
/// stopped cycles and one restart with its switches, J.
pub fn stopped_j(p: &Prices, bits: f64, cycles: f64) -> f64 {
    let r = &p.restart;
    bits * (r.stopped * cycles + r.restart + r.switches)
}

/// App 3's window at `p`, cycles: its active time at the set's clock.
pub fn window(p: &Prices, e: &Event) -> f64 {
    (e.recant_s * p.hz).round()
}

/// The working set whose hold over `cycles` equals `budget_j` at hold `h`,
/// KiB (low..high: the low budget at the high hold first).
pub fn cap_kib(h: Pair, budget: Pair, cycles: f64) -> Pair {
    (
        budget.0 / (h.1 * cycles) / KIB_BITS,
        budget.1 / (h.0 * cycles) / KIB_BITS,
    )
}

fn table(s: &mut String, p: &Prices, h: Pair, e: &Event) {
    let n = window(p, e);
    let r = &p.restart;
    let _ = writeln!(
        s,
        "\n#### {} ({})\n\nHold {} aJ per held bit per cycle with its bank share (the set's `omitted` standing hold, from crates/recant-energy/data/lal2_exch_hier.tsv) [SIM on I]; stopped {:.3} aJ per bit per cycle, restart {:.3} aJ and switches {:.1} aJ per stop (#301, `lal2_restart.tsv`; switches [I]). App 3 window: {n} cycles (busy and ring-up) = {:.4} ms at {} MHz; App 3 compute {} nJ.\n\n| Working set (KiB) | Bits | Held per window (nJ) | Held / App 3 compute | Held continuous (mW) | Stopped per window (nJ) | Stopped continuous (µW) |\n|---|---|---|---|---|---|---|",
        p.name,
        p.label(),
        pair(h, 1e18, 1),
        r.stopped * 1e18,
        r.restart * 1e18,
        r.switches * 1e18,
        e.recant_s * 1e3,
        p.hz / 1e6,
        pair(e.recant_j, 1e9, 3),
    );
    for kib in WORKING_KIB {
        let bits = f64::from(kib) * KIB_BITS;
        let held = held_j(h, bits, n);
        let mw = held_j(h, bits, p.hz);
        let _ = writeln!(
            s,
            "| {kib} | {bits} | {} | {} | {} | {:.3} | {:.3} |",
            pair(held, 1e9, 1),
            band((held.0 / e.recant_j.1, held.1 / e.recant_j.0)),
            pair(mw, 1e3, 3),
            stopped_j(p, bits, n) * 1e9,
            bits * r.stopped * p.hz * 1e6,
        );
    }
    let w = piezo();
    let _ = writeln!(
        s,
        "\nCap: held unstopped, a working set of {} KiB costs one App 3 window as much as App 3's whole compute, and {} KiB held continuously draws the whole {} harvest ({} µW). A larger working set held unstopped costs more than the compute it serves: it must stop its idle sub-columns (#301).",
        pair(cap_kib(h, e.recant_j, n), 1.0, 2),
        pair(cap_kib(h, (w.watts, w.watts), p.hz), 1.0, 2),
        w.name,
        w.watts * 1e6,
    );
}

/// The standing-hold section at every set of `prices` with a bank slice,
/// against App 3 on `qcnn` of `events`.
pub fn section(prices: &[Prices], events: &[Event]) -> String {
    let mut s = String::from(
        "\n## EXCH-RAM standing hold against App 3's window [SIM on I]\n\nA working set held in the #740 EXCH-RAM bank, priced at each set whose pick has a bank slice (the sets without one keep the [I] memory class and are not shown). Held: every bit pays the bank's standing hold every cycle; stopped: every bit pays #301's stopped cycles and one restart. The bank's select and routing between slices are not priced [I] (as the set's `omitted` line states).\n",
    );
    for p in prices {
        let (Some(w), Some(e)) = (
            &p.memory,
            events.iter().find(|e| e.app == VIB_APP && e.set == p.name),
        ) else {
            continue;
        };
        table(&mut s, p, w.hold, e);
    }
    s
}
