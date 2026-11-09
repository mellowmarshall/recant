//! The workloads `dual.rs` runs single and dual issue (#404): crc32's
//! optimized step (#338), #388's table crc32 (and with its tables in ROM,
//! #392), and ChaCha20 (#401); each workload's events and bits both ways.

use recant_core_model::energy::{Baseline, Tables};
use recant_core_model::events::{Bits, Events};
use recant_core_model::lockstep::there_and_back_on;
use recant_core_model::report::Workload;
use recant_emu::machine::Machine;
use recant_mir::wf;

use super::crc_table::{TABLES, baseline_inputs, compiled, module};
use super::kernels::{LIMIT, crc32_on_core, optimized};
use super::{core, groups, timing};

/// `named` in groups of N there and back in lockstep with the emulator,
/// with dual issue: every instruction compared, the passes the emulator's.
pub fn lockstep_dual(named: &[(String, Machine)]) {
    for (names, ms) in groups(named, timing().threads) {
        let two = there_and_back_on(core(timing(), ms, true), LIMIT)
            .unwrap_or_else(|e| panic!("{names:?}, dual issue: {e}"));
        assert_eq!(two.events.passes, two.emu_classes, "{names:?}");
        assert_eq!(two.events.mem_ticks, 5 * two.emu_mem, "{names:?}");
    }
}

/// One workload's run single and dual: events and bits each.
pub struct Both {
    pub name: &'static str,
    pub how: &'static str,
    pub units: (f64, &'static str),
    pub b: Baseline,
    pub one: (Events, Bits),
    pub two: (Events, Bits),
}

impl Both {
    pub fn work(&self, dual: bool) -> Workload<'_> {
        let (ev, bits) = if dual { &self.two } else { &self.one };
        Workload {
            name: self.name,
            how: self.how,
            runs: 1.0,
            units: self.units,
            events: ev,
            bits: *bits,
        }
    }
}

/// The same run single and dual: the same instructions, passes and memory
/// accesses; fewer cycles; more bits held every cycle.
pub fn same_work(w: &Both) {
    let (a, b) = (&w.one.0, &w.two.0);
    assert_eq!(a.retired, b.retired, "{}", w.name);
    assert_eq!(a.passes, b.passes, "{}", w.name);
    assert_eq!(
        (a.mem_accesses, a.rom_reads),
        (b.mem_accesses, b.rom_reads),
        "{}",
        w.name
    );
    assert_eq!(
        (a.bundles, a.unpaired, w.one.1.lane2),
        (0, 0, 0),
        "{}",
        w.name
    );
    assert!(b.cycles < a.cycles && b.bundles > 0, "{}", w.name);
    assert!(w.two.1.core() > w.one.1.core(), "{}", w.name);
    assert_eq!(w.two.1.core() - w.one.1.core(), w.two.1.lane2);
}

/// crc32's byte step optimized under the lifter's contract (#338), Baseline
/// A's inputs one run per byte, each input in a thread of its own; with
/// dual issue every byte's run also there and back in lockstep.
pub fn crc32_step(t: &Tables) -> Both {
    let (l, c, _) = optimized("kernels::crc32_byte", true);
    let one = crc32_on_core(timing(), 1, (&l, &c), false);
    let two = crc32_on_core(timing(), 1, (&l, &c), true);
    let named: Vec<(String, Machine)> = two
        .2
        .iter()
        .enumerate()
        .map(|(k, m)| (format!("byte run {k}"), m.clone()))
        .collect();
    lockstep_dual(&named);
    let bytes: usize = baseline_inputs().iter().map(|i| i.len()).sum();
    Both {
        name: "crc32 by the optimized byte step (#338)",
        how: "one run: each input in a thread of its own, one run per byte",
        units: (bytes as f64, "byte"),
        b: Baseline::of(t, "crc32").expect("Baseline A's crc32 row"),
        one: (one.0, one.1),
        two: (two.0, two.1),
    }
}

/// #388's table crc32, each input a whole run in a thread of its own, the
/// tables in the data banks; and with them in the read-only region (#392),
/// whose core figure is the same: the region changes no core event.
pub fn crc32_table() -> Both {
    let m = module();
    let p = compiled(&wf::check(&m).expect("checked"));
    let run = |rom, dual| {
        let (ev, bits, _, _) = super::crc_table::on_core(&p, &m, rom, dual);
        (ev, bits)
    };
    let (one, two) = (run(0..0, false), run(0..0, true));
    let rom = run(TABLES, true);
    assert_eq!(
        (rom.0.cycles, rom.0.bundles, rom.1.core()),
        (two.0.cycles, two.0.bundles, two.1.core())
    );
    assert_eq!(rom.0.mem_accesses + rom.0.rom_reads, two.0.mem_accesses);
    let bytes: usize = baseline_inputs().iter().map(|i| i.len()).sum();
    Both {
        name: "crc32 by table (#388; the same core figure with its tables in ROM, #392)",
        how: "one run: each input a whole run in a thread of its own",
        units: (bytes as f64, "byte"),
        b: Baseline::crc32_table().expect("Baseline A's crc32_table row"),
        one,
        two,
    }
}

/// ChaCha20 as #401 runs it: two blocks, each the lifted rounds then the
/// finish on a thread of its own, each stage there and back in lockstep.
pub fn chacha20(t: &Tables) -> Both {
    use super::chacha::{baseline_a, blocks, emitted, on_core};
    let (key, counter, nonce, data) = baseline_a();
    let bl = blocks(key, counter, nonce, data);
    let run = |dual| {
        let r = on_core(&bl, dual);
        assert_eq!(r.out, emitted(key, counter, nonce, data));
        assert_eq!(r.back, r.retired);
        (r.events, r.bits)
    };
    Both {
        name: "ChaCha20, the lifted rounds and the finish (#401)",
        how: "one run: each block a thread of its own",
        units: (data.len() as f64, "byte"),
        b: Baseline::of(t, "chacha20").expect("Baseline A's chacha20 row"),
        one: run(false),
        two: run(true),
    }
}
