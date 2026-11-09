//! Dual issue on the core-model workloads (#404, part of #36): every
//! program the core-model tests run equal to the emulator with 2-wide
//! bundles, forward and backward in lockstep; and each workload's energy
//! with the second lane priced [I], beside its single-issue rows, against
//! Baseline A's measured run as run, idle stopped (#363) and with a full
//! barrel, at every pick and η. Retired counts and passes stay the same;
//! cycles fall; the bits held every cycle rise by the second lane's.

mod support;

use recant_core_model::energy::{Baseline, Gating, Hold, Ledger, Prices, Tables};
use recant_core_model::events::{Bits, Events};
use recant_core_model::lockstep::{there_and_back, there_and_back_on};
use recant_core_model::pipeline::UnFetch;
use recant_core_model::report::{Workload, assumptions, dual_assumptions};
use recant_emu::machine::Machine;
use recant_mir::wf;
use support::configs::{CONFIGS, f, m_plus, rows};
use support::crc_table::{TABLES, baseline_inputs, compiled, module};
use support::kernels::{LIMIT, crc32_on_core, kernel_runs, optimized};
use support::{core, groups, timing};

/// `ms` in groups of N there and back in lockstep with dual issue, beside
/// single issue: the same instructions retired, each compared, the same
/// passes, never more cycles. Instructions retired, bundles, and cycles
/// single and dual.
fn lockstep_both(named: &[(String, Machine)]) -> (u64, u64, u64, u64) {
    let mut sum = (0, 0, 0, 0);
    for (names, ms) in groups(named, timing().threads) {
        let one = there_and_back(timing(), UnFetch::Carried, ms.clone(), LIMIT)
            .unwrap_or_else(|e| panic!("{names:?}: {e}"));
        let two = there_and_back_on(core(timing(), ms, true), LIMIT)
            .unwrap_or_else(|e| panic!("{names:?}, dual issue: {e}"));
        assert_eq!(two.legs, one.legs, "{names:?}");
        assert_eq!(two.events.passes, two.emu_classes, "{names:?}");
        assert_eq!(two.events.passes, one.events.passes, "{names:?}");
        assert_eq!(two.events.mem_ticks, 5 * two.emu_mem, "{names:?}");
        assert!(two.events.cycles <= one.events.cycles, "{names:?}");
        sum.0 += two.events.retired;
        sum.1 += two.events.bundles;
        sum.2 += one.events.cycles;
        sum.3 += two.events.cycles;
    }
    sum
}

#[test]
#[ignore = "tier2"]
fn tier2_dual_issue_lifted_kernels_run_equal_there_and_back() {
    let _budget = recant_meter::budget!();
    let named = kernel_runs();
    let (retired, bundles, one, two) = lockstep_both(&named);
    println!(
        "lifted kernels with dual issue: {} runs there and back, {retired} instructions compared, {bundles} \
         bundles (pairing rate {:.3}); {one} cycles single issue, {two} dual",
        named.len(),
        2.0 * bundles as f64 / retired as f64,
    );
    assert_eq!((retired, bundles, one, two), KERNELS_RUN);
}

/// The lifted kernels' run pinned: instructions retired, bundles, cycles
/// single and dual.
const KERNELS_RUN: (u64, u64, u64, u64) = (205_148, 44_580, 314_132, 247_752);

/// One workload's run single and dual: events and bits each.
struct Both {
    name: &'static str,
    how: &'static str,
    units: (f64, &'static str),
    b: Baseline,
    one: (Events, Bits),
    two: (Events, Bits),
}

impl Both {
    fn work(&self, dual: bool) -> Workload<'_> {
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
fn same_work(w: &Both) {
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
fn crc32_step(t: &Tables) -> Both {
    let (l, c, _) = optimized("kernels::crc32_byte", true);
    let one = crc32_on_core(timing(), 1, (&l, &c), false);
    let two = crc32_on_core(timing(), 1, (&l, &c), true);
    let named: Vec<(String, Machine)> = two
        .2
        .iter()
        .enumerate()
        .map(|(k, m)| (format!("byte run {k}"), m.clone()))
        .collect();
    lockstep_both(&named);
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
fn crc32_table() -> Both {
    let m = module();
    let p = compiled(&wf::check(&m).expect("checked"));
    let run = |rom, dual| {
        let (ev, bits, _, _) = support::crc_table::on_core(&p, &m, rom, dual);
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
fn chacha20(t: &Tables) -> Both {
    use support::chacha::{baseline_a, blocks, emitted, on_core};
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

/// `x` joules as nJ.
fn nj(x: (f64, f64)) -> (f64, f64) {
    (x.0 * 1e9, x.1 * 1e9)
}

/// The workload's head and its table at every pick and η; the pinned
/// figures: by pick and η, the dual core energy per run (nJ), M of each
/// configuration of [`CONFIGS`], and the pairing rate at which dual issue
/// pays as run and idle stopped.
fn table(w: &Both, prices: &[Prices]) -> Vec<[(f64, f64); 6]> {
    let (a, b) = (&w.one.0, &w.two.0);
    let held = |x: &Bits| x.core();
    println!(
        "\n#### {} ({})\n\n\
         Single issue: {} instructions retired in {} cycles; dual issue [I]: the same {} in {} cycles ({:.3}×), \
         {} bundles, pairing rate {:.3} (the share of instructions issued in a bundle), {:.3} instructions per \
         issue slot, {} second words fetched and not issued. Bits held every cycle: {} single, {} dual (+{} of the \
         second lane [I]). Baseline A: {:.3} nJ, {} instructions per run.\n\n\
         Core only, nJ per run and M, UNCALIBRATED; MEM and IMEM apart on both sides, as #401's rows: Baseline \
         A's figure is the PicoRV32 netlist alone. The dual-issue figures carry the second lane's [I] prices \
         (its latches, ports and bundle check as held bits, its EX clocked every cycle). `+ MEM [I]`: the MEM \
         accesses added at the [I] `memory` class (an upper bound), the same count single and dual. `pays at`: the \
         pairing rate ρ* = 2·(1 − e₁/e₂), e the configuration's core energy per cycle single (e₁) and dual \
         (e₂) as this run has it, at which a lone thread's cycles, 1 − ρ/2 of single issue's, pay for the \
         second lane; above 1 dual issue never pays, even with every instruction paired.\n\n\
         | pick | η | configuration | single nJ | single M | dual [I] nJ | dual [I] M | dual / single | \
         single + MEM [I] M | dual [I] + MEM [I] M | pays at ρ* [I] |\n|---|---|---|---|---|---|---|---|---|---|---|",
        w.name,
        w.how,
        a.retired,
        a.cycles,
        b.retired,
        b.cycles,
        b.cycles as f64 / a.cycles as f64,
        b.bundles,
        b.pairing_rate(),
        b.per_slot(),
        b.unpaired,
        held(&w.one.1),
        held(&w.two.1),
        w.two.1.lane2,
        w.b.energy * 1e9,
        w.b.retired,
    );
    let (one, two) = (w.work(false), w.work(true));
    let mut pins = Vec::new();
    let mut rhos = Vec::new();
    let mut apart = String::new();
    for p in prices {
        for &eta in p.etas() {
            let (r1, r2) = (rows(&one, &w.b, p, eta), rows(&two, &w.b, p, eta));
            let l1 = Ledger::of(a, &w.one.1, p, eta, Gating::Clocked, Hold::All);
            let l2 = Ledger::of(b, &w.two.1, p, eta, Gating::Clocked, Hold::All);
            for (k, cfg) in CONFIGS.iter().enumerate() {
                let (x, y) = (r1[k], r2[k]);
                let rho = |e1: f64, e2: f64| 2.0 * (1.0 - e1 / e2);
                let pays = (
                    rho(x.per_cycle.0, y.per_cycle.0),
                    rho(x.per_cycle.1, y.per_cycle.1),
                );
                println!(
                    "| {} | {eta} | {cfg} | {} | {} | {} | {} | {} | {} | {} | {} |",
                    p.name,
                    f(x.run, 1e9, 2),
                    f(x.m_run, 1.0, 3),
                    f(y.run, 1e9, 2),
                    f(y.m_run, 1.0, 3),
                    f((y.run.0 / x.run.0, y.run.1 / x.run.1), 1.0, 3),
                    f(m_plus(&w.b, x.run, l1.memory), 1.0, 3),
                    f(m_plus(&w.b, y.run, l2.memory), 1.0, 3),
                    f(pays, 1.0, 3),
                );
                rhos.push(pays);
            }
            apart += &format!(
                "| {} | {eta} | {} | {} | {} | {} | {} |\n",
                p.name,
                f(l1.memory, 1e9, 2),
                f(l1.imem_reads, 1e9, 2),
                f(l2.imem_reads, 1e9, 2),
                f(l1.hold_mem, 1e9, 2),
                f(l2.hold_mem, 1e9, 2),
            );
            pins.push([
                nj(r2[0].run),
                r2[0].m_run,
                r2[1].m_run,
                r2[2].m_run,
                rhos[0],
                rhos[1],
            ]);
            rhos.clear();
        }
    }
    println!(
        "\nApart from the core, nJ per run, clocked, all contexts held: MEM accesses and IMEM reads at the [I] \
         `memory` class (an upper bound; dual issue reads a second IMEM word per slot, issued or not), the data \
         banks' words held every cycle of the run [I].\n\n\
         | pick | η | MEM [I], {} accesses | IMEM reads [I], single ({}) | IMEM reads [I], dual ({}) | banks held \
         [I], single | banks held [I], dual |\n|---|---|---|---|---|---|---|\n{apart}",
        a.mem_accesses, a.fetches, b.fetches,
    );
    pins
}

#[test]
#[ignore = "tier2"]
fn tier2_dual_issue_energy_against_baseline_a() {
    let _budget = recant_meter::budget!();
    let t = Tables::committed().expect("the committed tables");
    let prices = Prices::all(&t).expect("prices at every pick");
    let all = [crc32_step(&t), crc32_table(), chacha20(&t)];
    // single issue as the core-model pins state it (lifted.rs's RETIRED and
    // RUN, chacha.rs's RETIRED): the option off changes nothing
    assert_eq!(
        (all[0].one.0.retired, all[2].one.0.retired),
        (3_120, 35_475)
    );
    let top = prices[0].etas().iter().copied().fold(0.0, f64::max);
    let x = all[0]
        .work(false)
        .row(&all[0].b, &prices[0], top, Gating::Clocked, Hold::All);
    assert!(
        support::crc_table::near(x.run, (30.2543e-9, 31.9492e-9)),
        "{:?}",
        x.run
    );
    let mut got = Vec::new();
    let mut runs = Vec::new();
    for w in &all {
        same_work(w);
        got.push(table(w, &prices));
        runs.push((
            w.one.0.cycles,
            w.two.0.cycles,
            w.two.0.bundles,
            w.two.0.unpaired,
        ));
    }
    println!("\n{}\n{}", dual_assumptions(), assumptions(&prices));
    println!("pinned: {runs:?}\n{got:?}");
    assert_eq!(runs, RUNS);
    for (g, want) in got.iter().zip(PINNED) {
        assert_eq!(g.len(), want.len());
        for (row, w) in g.iter().zip(want) {
            for (a, b) in row.iter().zip(w) {
                assert!(support::crc_table::near(*a, b), "{got:?}");
            }
        }
    }
}

/// By workload (crc32 step, crc32 table, ChaCha20): cycles single and dual,
/// bundles, second words not issued.
const RUNS: [(u64, u64, u64, u64); 3] = [
    (13_117, 12_257, 208, 2704),
    (8737, 7407, 328, 1421),
    (88_751, 81_586, 2862, 29_728),
];

/// By workload, then pick and η: the dual-issue core energy per run as run
/// (nJ); M as run, idle stopped and with a full barrel; and the pairing rate
/// at which dual issue pays as run and idle stopped; low to high, every
/// figure UNCALIBRATED and carrying the second lane's [I] prices.
const PINNED: [[[(f64, f64); 6]; 6]; 3] = [
    [
        [
            (113.097, 120.995),
            (0.506023, 0.541357),
            (0.947202, 1.02983),
            (2.12992, 2.27864),
            (0.417729, 0.428289),
            (0.794808, 0.801837),
        ],
        [
            (50.9341, 54.3361),
            (1.1268, 1.20206),
            (2.10528, 2.28597),
            (4.74286, 5.05965),
            (0.416444, 0.428108),
            (0.79229, 0.800173),
        ],
        [
            (35.6829, 37.982),
            (1.61197, 1.71584),
            (3.00738, 3.2622),
            (6.78501, 7.22219),
            (0.415444, 0.427966),
            (0.790333, 0.798877),
        ],
        [
            (66.3248, 70.1299),
            (0.873038, 0.923123),
            (1.63404, 1.74964),
            (3.67473, 3.88555),
            (0.417075, 0.425481),
            (0.790692, 0.796539),
        ],
        [
            (45.9682, 48.2995),
            (1.26763, 1.33192),
            (2.37166, 2.52086),
            (5.33563, 5.60623),
            (0.416116, 0.423923),
            (0.787834, 0.793389),
        ],
        [
            (36.2082, 37.8329),
            (1.61833, 1.69094),
            (3.02673, 3.19637),
            (6.81175, 7.11741),
            (0.415274, 0.422538),
            (0.78533, 0.790592),
        ],
    ],
    [
        [
            (68.3456, 73.118),
            (0.134591, 0.143989),
            (0.25114, 0.273008),
            (0.552613, 0.5912),
            (0.417729, 0.428289),
            (0.791943, 0.799054),
        ],
        [
            (30.7799, 32.8357),
            (0.299704, 0.319722),
            (0.557726, 0.605459),
            (1.23055, 1.31274),
            (0.416444, 0.428108),
            (0.789232, 0.797211),
        ],
        [
            (21.5634, 22.9528),
            (0.428749, 0.456375),
            (0.796194, 0.863411),
            (1.76039, 1.87382),
            (0.415444, 0.427966),
            (0.787127, 0.795778),
        ],
        [
            (40.0806, 42.38),
            (0.232209, 0.24553),
            (0.433166, 0.463751),
            (0.953419, 1.00812),
            (0.417075, 0.425481),
            (0.78782, 0.793731),
        ],
        [
            (27.7789, 29.1878),
            (0.337162, 0.354261),
            (0.628455, 0.667897),
            (1.38434, 1.45455),
            (0.416116, 0.423923),
            (0.78489, 0.790506),
        ],
        [
            (21.8809, 22.8627),
            (0.430438, 0.449754),
            (0.801761, 0.846573),
            (1.76733, 1.84663),
            (0.415274, 0.422538),
            (0.782325, 0.787644),
        ],
    ],
    [
        [
            (752.807, 805.373),
            (0.130647, 0.13977),
            (0.207084, 0.223957),
            (0.326833, 0.349655),
            (0.417729, 0.428289),
            (0.669405, 0.678927),
        ],
        [
            (339.031, 361.676),
            (0.290923, 0.310355),
            (0.460875, 0.497555),
            (0.727785, 0.776396),
            (0.416444, 0.428108),
            (0.667733, 0.678293),
        ],
        [
            (237.515, 252.819),
            (0.416187, 0.443004),
            (0.659032, 0.710513),
            (1.04115, 1.10824),
            (0.415444, 0.427966),
            (0.666432, 0.677797),
        ],
        [
            (441.476, 466.804),
            (0.225405, 0.238337),
            (0.35731, 0.381017),
            (0.563883, 0.596232),
            (0.417075, 0.425481),
            (0.66683, 0.674541),
        ],
        [
            (305.977, 321.495),
            (0.327283, 0.343882),
            (0.51884, 0.549411),
            (0.818745, 0.860269),
            (0.416116, 0.423923),
            (0.664904, 0.672126),
        ],
        [
            (241.012, 251.826),
            (0.417827, 0.436577),
            (0.662416, 0.697133),
            (1.04525, 1.09216),
            (0.415274, 0.422538),
            (0.663214, 0.669979),
        ],
    ],
];
