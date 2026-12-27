//! The lifted kernels (`crates/recant-lift-kernels`, lifted from rustc's
//! LLVM IR and compiled by the backend) on the core model: equal to the
//! emulator forward and backward, and Baseline A's crc32 workload run
//! through the lifted byte step, with its energy against Baseline A's
//! measured run: as lifted, and optimized by `recant-opt` under the
//! lifter's entry contract (#336), that program proved by the `lift`
//! certificate in an opt-in test (Z3 is no Tier 1 or Tier 2 tool,
//! scripts/ship/tiers.md; #393); and against Baseline A's measured
//! table-driven crc32 (#341), with the lifter's table kernel on the core
//! too.

use crate::support;

#[cfg(feature = "opt-in")]
use recant_backend::{At, Compiled, Target};
#[cfg(feature = "opt-in")]
use recant_core_model::energy::Baseline;
use recant_core_model::energy::{Gating, Hold, Ledger, Prices, Tables};
use recant_core_model::events::Bits;
#[cfg(feature = "opt-in")]
use recant_core_model::events::Events;
use recant_core_model::lockstep::{there_and_back, there_and_back_on};
#[cfg(feature = "opt-in")]
use recant_core_model::pipeline::Core;
use recant_core_model::pipeline::UnFetch;
#[cfg(feature = "opt-in")]
use recant_core_model::report::{Row, Workload, assumptions, markdown};
#[cfg(feature = "opt-in")]
use recant_core_model::timing::Timing;
#[cfg(feature = "opt-in")]
use recant_core_model::uop::Class;
#[cfg(feature = "opt-in")]
use recant_emu::machine::{Dir, Res, Trap};
#[cfg(feature = "opt-in")]
use recant_emu::step::run;
use recant_lift::Lifted;
#[cfg(feature = "opt-in")]
use recant_mir::ir::Instr;
#[cfg(feature = "opt-in")]
use recant_opt::pass::Method;
use recant_smt::cert::{self, Outcome, Verdict};
use recant_smt::cert_lift::{self, Io};
use recant_smt::solver::Z3;
use recant_smt::{llvm_ir, llvm_unroll};
#[cfg(feature = "opt-in")]
use std::cmp::Ordering;
#[cfg(feature = "opt-in")]
use support::crc_table::STEP_AGAINST_TABLE;
use support::ir;
#[cfg(feature = "opt-in")]
use support::kernels::{STEP_RETIRED, STEP_RUN, compiled, crc32_on_core};
use support::kernels::{kernel_runs, optimized};
use support::lane2::{self, Got, Point, Sums};
use support::lane2_pins;
#[cfg(feature = "opt-in")]
use support::restated;
#[cfg(feature = "opt-in")]
use support::restated_pins_crc32 as pins;
#[cfg(feature = "opt-in")]
use support::{TABLE_LOOP_PER_BYTE, table_loop};
use support::{groups, timing};

/// The step limit of each leg.
const LIMIT: u64 = 2_000_000;

/// Where the PISA-T instructions of a straight-line lifted `main` come
/// from (its one block runs once per run, so these are per run too).
#[cfg(feature = "opt-in")]
#[derive(Debug, Default)]
struct Split {
    /// The statements before the copy out (`out ^= ...`).
    compute: usize,
    /// The copy out.
    copy: usize,
    /// The statements after it (the uncompute).
    uncompute: usize,
    /// Of all of them, `EXCH` and `MXOR` (moves to and from data memory).
    mem: usize,
    /// Of all of them, `MAC` (the selects' products).
    mac: usize,
}

/// `c`'s rule instances in `main`'s block 0 by statement, split at `l`'s
/// copy out (the update of `out`'s head value).
#[cfg(feature = "opt-in")]
fn split(l: &Lifted, c: &Compiled) -> Split {
    let b = &l.module.main.blocks[0];
    let out = b.head.values().at(l.out());
    let copy = b
        .body
        .iter()
        .position(|i| matches!(i, Instr::Update { src, .. } if *src == out))
        .expect("a copy out");
    let mut sp = Split::default();
    for st in c
        .steps
        .iter()
        .filter(|s| s.target == Target::Main && s.block == 0)
    {
        let At::Stmt(j) = st.at else { continue };
        let n = st.insts.len();
        match j.cmp(&copy) {
            Ordering::Less => sp.compute += n,
            Ordering::Equal => sp.copy += n,
            Ordering::Greater => sp.uncompute += n,
        }
        let named = |p: &str| st.insts.iter().filter(|i| i.rule.starts_with(p)).count();
        sp.mem += named("exch") + named("mxor");
        sp.mac += named("mac");
    }
    sp
}

/// The lifted kernels there and back in lockstep with the emulator, single
/// issue and with dual issue (#404): the same instructions retired, the
/// same passes, never more cycles; and their core energy as run (clocked,
/// all held), dual over single at every pick and η, the second lane priced
/// [I]. The kernels have no Baseline A row, so no M.
#[test]
#[ignore = "tier2"]
fn tier2_lifted_kernels_run_equal_there_and_back() {
    let _budget = recant_meter_budgets::budget!();
    let named = kernel_runs();
    let t = Tables::committed().expect("the committed tables");
    let prices = Prices::all(&t).expect("prices at every pick");
    let points: Vec<(&Prices, f64)> = prices
        .iter()
        .flat_map(|p| p.etas().iter().map(move |e| (p, *e)))
        .collect();
    let mut energy = vec![[(0.0, 0.0); 2]; points.len()];
    let mut sums = vec![[Sums::default(); 2]; points.len()];
    let (mut retired, mut bundles, mut cycles) = (0, 0, [0, 0]);
    for (names, ms) in groups(&named, timing().threads) {
        let nregs = ms.iter().map(|m| m.regs.len()).max().unwrap_or(0);
        let r = there_and_back(timing(), UnFetch::Carried, ms.clone(), LIMIT)
            .unwrap_or_else(|e| panic!("{names:?}: {e}"));
        assert_eq!(r.events.passes, r.emu_classes, "{names:?}");
        assert_eq!(r.events.mem_ticks, 5 * r.emu_mem, "{names:?}");
        let d = there_and_back_on(support::core(timing(), ms, true), LIMIT)
            .unwrap_or_else(|e| panic!("{names:?}, dual issue: {e}"));
        assert_eq!(d.legs, r.legs, "{names:?}");
        assert_eq!(d.events.passes, r.events.passes, "{names:?}");
        assert_eq!(d.events.mem_ticks, 5 * d.emu_mem, "{names:?}");
        assert!(d.events.cycles <= r.events.cycles, "{names:?}");
        let one = Bits::of(&timing(), nregs, &[], 0);
        let two = one.with_second_lane(&timing(), nregs);
        for (k, (p, eta)) in points.iter().enumerate() {
            let core = |ev, bits| Ledger::of(ev, bits, p, *eta, Gating::Clocked, Hold::All).core();
            for (sum, x) in energy[k]
                .iter_mut()
                .zip([core(&r.events, &one), core(&d.events, &two)])
            {
                *sum = (sum.0 + x.0, sum.1 + x.1);
            }
            sums[k][0].add(&r.events, &one, p, *eta);
            sums[k][1].add(&d.events, &two, p, *eta);
        }
        retired += r.events.retired;
        bundles += d.events.bundles;
        cycles[0] += r.events.cycles;
        cycles[1] += d.events.cycles;
    }
    let ratios: Vec<(f64, f64)> = energy.iter().map(|[a, b]| (b.0 / a.0, b.1 / a.1)).collect();
    println!(
        "lifted kernels: {} runs there and back, {retired} instructions compared; with dual issue {bundles} \
         bundles (pairing rate {:.3}), {} cycles single issue, {} dual ({:.4}×)",
        named.len(),
        2.0 * bundles as f64 / retired as f64,
        cycles[0],
        cycles[1],
        cycles[1] as f64 / cycles[0] as f64,
    );
    println!(
        "\nCore energy as run (clocked, all held), dual over single, the second lane priced [I]; UNCALIBRATED:\n"
    );
    println!("| pick | η | dual / single [I] |\n|---|---|---|");
    for ((p, eta), x) in points.iter().zip(&ratios) {
        let (lo, hi) = (x.0.min(x.1), x.0.max(x.1));
        println!("| {} | {eta} | {lo:.4}–{hi:.4} |", p.name);
    }
    println!("pinned: {ratios:?}");
    assert_eq!((retired, bundles, cycles), KERNELS_RUN);
    assert_eq!(ratios.len(), KERNELS_RATIO.len());
    for (x, want) in ratios.iter().zip(KERNELS_RATIO) {
        assert!(near(*x, want), "{ratios:?}");
    }
    // #413: the same run with the second lane priced the first lane's way,
    // beside #404's as merged (whose as-run ratio is the one above)
    let points: Vec<Point> = points
        .iter()
        .zip(&sums)
        .map(|((p, eta), [one, two])| Point {
            p,
            eta: *eta,
            one: *one,
            two: *two,
        })
        .collect();
    let name = "the lifted kernels as lifted";
    let got = lane2::print(name, &points, None);
    for (g, x) in got.iter().zip(&ratios) {
        assert!(near(g.cur[0], *x), "{g:?}");
    }
    let (v, lists) = lane2::summary(name, &points, &got);
    println!("lists lane2: {lists:?}");
    assert!(lists.is(&lane2_pins::KERNEL_LISTS), "{lists:?}");
    let flat: Vec<Vec<(f64, f64)>> = got.iter().map(Got::flat).collect();
    println!("pinned lane2: {flat:?}\nverdicts lane2: {v:?}");
    assert_eq!(flat.len(), lane2_pins::KERNELS.len());
    for (row, want) in flat.iter().zip(&lane2_pins::KERNELS) {
        assert_eq!(row.len(), want.len());
        assert!(row.iter().zip(want).all(|(a, b)| near(*a, *b)), "{flat:?}");
    }
    assert_eq!(v, lane2_pins::KERNEL_VERDICTS);
}

/// The kernels' run, pinned: instructions retired, bundles with dual issue,
/// and cycles single and dual ((52,988, 11,210, [112,586, 88,206]) before
/// #770 defers `until a == b` return parts; (54,908, 10,910, [118,586,
/// 95,176]) before #769 branches on `a ^ b`).
const KERNELS_RUN: (u64, u64, [u64; 2]) = (48616, 9794, [102866, 82536]);

/// The kernels' core energy as run, dual over single, by pick and η (low
/// and high end), the second lane priced [I].
const KERNELS_RATIO: [(f64, f64); 6] = [
    (1.0141931763486842, 1.021009298195445),
    (1.0134149942346995, 1.0209003945201147),
    (1.0129523936587357, 1.0208350952616245),
    (1.0137901339931157, 1.0192567599817215),
    (1.0132084541269573, 1.0183137710679744),
    (1.0128061811259188, 1.0176528187381975),
];

/// `x` is `want` within one part in 10^4, at both ends.
fn near(x: (f64, f64), want: (f64, f64)) -> bool {
    let close = |a: f64, b: f64| ((a - b) / b).abs() < 1e-4;
    close(x.0, want.0) && close(x.1, want.1)
}

#[cfg(feature = "opt-in")]
#[test]
#[ignore = "audit: periodic Baseline A energy pins"]
fn crc32_workload_energy_against_baseline_a() {
    let t = Tables::committed().expect("the committed tables");
    let prices = Prices::all(&t).expect("prices at every pick");
    let b = Baseline::of(&t, "crc32").expect("Baseline A's crc32 row");
    let bytes = recant_baseline::suite::checksum::CRC32
        .iter()
        .map(|i| i.len())
        .sum::<usize>();
    let p = &prices[0];
    let top = p.etas().iter().copied().fold(0.0, f64::max);
    let mut base = None;
    let (l, c) = compiled("kernels::crc32_byte");
    for (copies, how) in [
        (1, "one run: each input in a thread of its own"),
        (2, "two runs at once: four threads"),
    ] {
        let (ev, bits, _) = crc32_on_core(timing(), copies, (&l, &c), false);
        let w = Workload {
            name: "crc32",
            how,
            runs: copies as f64,
            units: (bytes as f64, "byte"),
            events: &ev,
            bits,
        };
        let text = markdown(&w, &b, &prices);
        println!("{text}");
        assert!(text.contains("UNCALIBRATED"));
        if copies == 2 {
            restated::check(&w, &b, &prices, &pins::LIFTED_TWO, pins::LIFTED_TWO_WINS);
        }
        if copies == 1 {
            restated::check(&w, &b, &prices, &pins::LIFTED, pins::LIFTED_WINS);
            // the figures of the #36 comment, pinned (stage2-10MHz, top η)
            let row = w.row(&b, p, top, Gating::Clocked, Hold::All);
            assert!(
                near(row.run, (1.9805911746700054e-7, 2.1360311630073614e-7)),
                "{:?}",
                row.run
            );
            assert_eq!(ev.retired, 18_564);
            // with the idle contexts stopped (#363)
            let stopped = w.row(&b, p, top, Gating::Clocked, Hold::Stopped);
            assert!(
                near(stopped.run, (7.916015917719443e-8, 8.70583491185507e-8)),
                "{:?}",
                stopped.run
            );
            assert!(
                near(stopped.m_run, (0.703689, 0.773899)),
                "{:?}",
                stopped.m_run
            );
            base = Some(Ledger::of(&ev, &bits, p, top, Gating::Clocked, Hold::All).core());
        }
    }
    println!("{}", assumptions(&prices));
    // the shape's sensitivity to D: one more EX cycle (P 7, N 6)
    let mut t3 = Timing { ex: 3, ..timing() };
    t3.threads = t3.min_threads();
    let (ev3, bits3, _) = crc32_on_core(t3, 1, (&l, &c), false);
    let core3 = Ledger::of(&ev3, &bits3, p, top, Gating::Clocked, Hold::All).core();
    let base = base.expect("the D = 2 run");
    println!(
        "D sensitivity ({}, η {top}): D = 3, P = {}, N = {}: {} cycles, {} core bits; core energy per run \
         {:.1}–{:.1} nJ, {:.0}–{:.0}% above D = 2",
        p.name,
        t3.depth(),
        t3.threads,
        ev3.cycles,
        bits3.core(),
        core3.0 * 1e9,
        core3.1 * 1e9,
        (core3.0 / base.0 - 1.0) * 100.0,
        (core3.1 / base.1 - 1.0) * 100.0,
    );
}

/// Baseline A's table-driven crc32, `crc32_table` (#341): the `crc32`
/// workload's inputs through `recant_workloads::crc32::checksum_table`,
/// one `lw` from the 1 KiB `TABLE` in data memory per byte, built for
/// PicoRV32 and run through Baseline A's flow (RTL, timed gate-level
/// simulation, power), so the table's reads are priced as every load is.
/// Its row is in its own table ([`Baseline::crc32_table`]). It replaces
/// #336's hand count of a Sarwate loop (10 RV32I per byte, not built).
/// Baseline A's `crc32` runs the bitwise loop (eight steps per byte);
/// this is the best RV32 code for crc32, which a Recant win must also be
/// read against.
///
/// Its 643 instructions are the whole run: the byte loop
/// ([`TABLE_LOOP_PER_BYTE`] × 52 = 520) and 123 of call, setup and emit.
/// Recant's 3,120 are the byte step alone (60 × 52: the start value, the
/// final inversion and the byte loop are the host's, `crc32_on_core`).
/// So the whole-run code ratio, 4.85×, counts overhead on one side only;
/// the loop-only ratio is 6.0×. Both are read ([`idle_stopped_rows`]).
#[cfg(feature = "opt-in")]
fn table_driven() -> Baseline {
    Baseline::crc32_table().expect("Baseline A's crc32_table row")
}

/// The lifted function `name` (its last path segment names the symbol)
/// proved for `l`'s module by the `lift` certificate: from the lifter's
/// start store (the inputs zero-extended, every other variable 0), the
/// forward run ends with the inputs unchanged, every ancilla 0 and the
/// LLVM result in `out`. The verdict.
fn proved(l: &Lifted, name: &str) -> Verdict {
    let ir = ir::ir_default();
    let tail = name.rsplit("::").next().expect("a name");
    let syms: Vec<String> = llvm_ir::defines(ir)
        .into_iter()
        .filter(|s| s.contains(tail))
        .collect();
    assert_eq!(syms.len(), 1, "{name}: {syms:?}");
    let f = llvm_ir::read(ir, &syms[0]).unwrap_or_else(|e| panic!("{name}: {e}"));
    let f = llvm_unroll::by(&f, &l.unrolled).unwrap_or_else(|e| panic!("{name}: {e}"));
    let c = l.checked().expect("checked");
    let lift = cert_lift::lift(&f, &c, &Io::of(l), name).unwrap_or_else(|e| panic!("{e}"));
    let z3 = Z3::from_env().unwrap_or_else(|e| panic!("{e}"));
    let v = cert::prove(&z3, &lift).unwrap_or_else(|e| panic!("{name}: {e}"));
    assert_eq!(v.outcome, Outcome::Proved, "{name}");
    v
}

/// crc32 on the core for the byte step `(l, c)`: its table against
/// Baseline A printed, and its events, and the clocked row (all contexts
/// held) and the full barrel's row (CPI 1) at the top η of the first pick.
#[cfg(feature = "opt-in")]
fn crc32_report(
    what: &str,
    (l, c): (&Lifted, &Compiled),
    (want, wins): restated::Pinned,
) -> (Events, Row, Row) {
    let t = Tables::committed().expect("the committed tables");
    let prices = Prices::all(&t).expect("prices at every pick");
    let b = Baseline::of(&t, "crc32").expect("Baseline A's crc32 row");
    let bytes = recant_baseline::suite::checksum::CRC32
        .iter()
        .map(|i| i.len())
        .sum::<usize>();
    let (ev, bits, _) = crc32_on_core(timing(), 1, (l, c), false);
    let w = Workload {
        name: what,
        how: "one run: each input in a thread of its own",
        runs: 1.0,
        units: (bytes as f64, "byte"),
        events: &ev,
        bits,
    };
    let text = markdown(&w, &b, &prices);
    println!("{text}");
    assert!(text.contains("UNCALIBRATED"));
    restated::check(&w, &b, &prices, want, wins);
    let p = &prices[0];
    let top = p.etas().iter().copied().fold(0.0, f64::max);
    let row = w.row(&b, p, top, Gating::Clocked, Hold::All);
    let barrel = w.full_barrel(&b, p, top);
    let per_byte = ev.retired as f64 / bytes as f64;
    let a_per_byte = b.retired / bytes as f64;
    let tb = table_driven();
    let t_per_byte = tb.retired / bytes as f64;
    let (t_row, t_barrel) = (
        w.row(&tb, p, top, Gating::Clocked, Hold::All),
        w.full_barrel(&tb, p, top),
    );
    let classes: Vec<String> = Class::ALL
        .iter()
        .map(|k| format!("{k:?} {:.1}", ev.passes[k.index()] as f64 / bytes as f64))
        .collect();
    println!(
        "{what}: {per_byte:.1} PISA-T instructions per byte ({}); against Baseline A as built \
         (bitwise, {a_per_byte:.1} RV32 per byte) {:.2}×; core energy per run {:?} J; \
         M as run {:?}, full barrel {:?}; against Baseline A's table-driven crc32 (measured, \
         {t_per_byte:.2} RV32 per byte, {:.3} nJ per run) {:.2}× (its byte loop alone, \
         {TABLE_LOOP_PER_BYTE} per byte: {:.2}×), M as run {:?}, full barrel {:?}",
        classes.join(", "),
        per_byte / a_per_byte,
        row.run,
        row.m_run,
        barrel.m_run,
        tb.energy * 1e9,
        per_byte / t_per_byte,
        per_byte / TABLE_LOOP_PER_BYTE,
        t_row.m_run,
        t_barrel.m_run,
    );
    (ev, row, barrel)
}

/// `ev`'s passes per byte of the workload by class (`Class::ALL` order).
#[cfg(feature = "opt-in")]
fn per_byte(ev: &Events) -> [u64; 6] {
    let bytes: usize = recant_baseline::suite::checksum::CRC32
        .iter()
        .map(|i| i.len())
        .sum();
    assert!(
        ev.passes.iter().all(|p| p % bytes as u64 == 0),
        "{:?}",
        ev.passes
    );
    std::array::from_fn(|k| ev.passes[k] / bytes as u64)
}

#[cfg(feature = "opt-in")]
#[test]
#[ignore = "audit: periodic Baseline A energy pins"]
fn crc32_optimized_on_core_against_baseline_a() {
    let name = "kernels::crc32_byte";
    // as lifted: where each run's instructions come from (#311's run)
    let (l0, c0) = compiled(name);
    let sp = split(&l0, &c0);
    println!("{name} as lifted, PISA-T instructions per byte by statement: {sp:?}");
    assert_eq!(
        (sp.compute, sp.copy, sp.uncompute, sp.mem, sp.mac),
        (146, 1, 146, 0, 0)
    );
    // `--opt` as `recant ... --opt` runs it (every entry): the e-graph's
    // rewrites only; the selects end every linear region
    let (lp, cp, rp) = optimized(name, false);
    assert!(rp.regions.iter().all(|r| !r.accepted));
    let kept = rp.updates.iter().filter(|u| u.accepted).count();
    println!("--opt from every entry: {kept} operands rewritten, no region kept");
    let (evp, rowp, _) = crc32_report(
        "crc32, --opt from every entry",
        (&lp, &cp),
        (&pins::OPT_ALL, pins::OPT_ALL_WINS),
    );
    assert!(
        near(rowp.run, (1.9805911746700054e-7, 2.1360311630073614e-7)),
        "{:?}",
        rowp.run
    );
    assert_eq!(evp.retired, 18_564);
    // under the contract the whole byte update is one linear region (#336),
    // and its rewrite in the step form is kept (#338): rotations and masked
    // steps of `out` through a clean ancilla, the polynomial held in another
    let (l, c, report) = optimized(name, true);
    let kept: Vec<_> = report.regions.iter().filter(|r| r.accepted).collect();
    assert_eq!((report.regions.len(), kept.len()), (1, 1), "{report:?}");
    let (r, (method, best)) = (&kept[0].region, kept[0].best.expect("kept"));
    assert_eq!(method, Method::Serial);
    let figures = (
        r.end - r.start,
        r.slots.len(),
        (kept[0].before.rmir, best.rmir),
        (kept[0].before.pisa, best.pisa),
    );
    println!(
        "{name} under the lifter's contract: (region instructions, slots, R-MIR operations, \
         PISA-T instructions) {figures:?}"
    );
    // #336's by-slots rewrite was (109, 1) R-MIR, (1164, 288) PISA-T
    assert_eq!(figures, (45, 25, (45, 35), (Some(358), Some(59))));
    // the program measured here is proved by the `lift` certificate in
    // `the_optimized_crc32_step_is_proved_by_its_lift_certificate` (opt-in:
    // it needs Z3)
    let (ev, row, barrel) = crc32_report(
        "crc32, --opt under the lifter's contract",
        (&l, &c),
        (&pins::OPT, pins::OPT_WINS),
    );
    // the figures of the #36 comment, pinned (#311's run: 61,308; #336's
    // by slots: 14,924, 142.8–150.8 nJ)
    assert_eq!(ev.retired, STEP_RETIRED);
    assert_eq!(per_byte(&ev), CLASSES);
    assert!(near(row.run, STEP_RUN), "{:?}", row.run);
    assert!(near(row.m_run, M_RUN), "{:?}", row.m_run);
    assert!(near(barrel.m_run, M_BARREL), "{:?}", barrel.m_run);
    idle_stopped_rows((&l, &c));
}

/// The program `tier2_crc32_optimized_on_core_against_baseline_a` measures,
/// crc32's byte step optimized under the lifter's entry contract (#336,
/// #338), proved by the `lift` certificate. Opt-in: Z3 is no Tier 1 or
/// Tier 2 tool (scripts/ship/tiers.md; #393).
#[test]
#[ignore = "needs Z3 (scripts/smt/setup.sh): crc32's byte step optimized under the lifter's contract, proved by the lift certificate"]
fn the_optimized_crc32_step_is_proved_by_its_lift_certificate() {
    let name = "kernels::crc32_byte";
    let (l, _, report) = optimized(name, true);
    let kept = report.regions.iter().filter(|r| r.accepted).count();
    assert_eq!(
        (report.regions.len(), kept),
        (1, 1),
        "the measured program's one region, kept: {report:?}"
    );
    let v = proved(&l, name);
    println!(
        "lift certificate of the optimized {name}: proved, rlimit {}",
        v.rlimit
    );
}

/// The optimized crc32 run's figures (#338), pinned (with
/// `support::kernels::STEP_RETIRED` and `STEP_RUN`): passes per byte by
/// class (`Class::ALL`: Add, Logic, Shift, Mul, Move, Control); M as run and
/// M with a full barrel, at stage2-10MHz, η 0.9844, clocked, all held.
#[cfg(feature = "opt-in")]
const CLASSES: [u64; 6] = [16, 14, 28, 0, 0, 0];
#[cfg(feature = "opt-in")]
const M_RUN: (f64, f64) = (1.74003, 1.87659);
#[cfg(feature = "opt-in")]
const M_BARREL: (f64, f64) = (7.31956, 7.89401);

/// crc32 as run (the optimized byte step `(l, c)`, one run) at every pick
/// and η: core energy per run and M as run, clocked with every context
/// held and with the idle contexts stopped (#363, #301's stop and
/// restart), and M with a full barrel (no context idle, so the row leaves
/// it as it is), printed and checked against [`STOPPED`]; the share of the
/// gap from M as run to the full barrel the row closes. Then the same
/// rows against Baseline A's measured table-driven crc32 (#341,
/// [`table_driven`]), checked against `STEP_AGAINST_TABLE`.
#[cfg(feature = "opt-in")]
fn idle_stopped_rows((l, c): (&Lifted, &Compiled)) {
    let t = Tables::committed().expect("the committed tables");
    let b = Baseline::of(&t, "crc32").expect("Baseline A's crc32 row");
    let tb = table_driven();
    let (ev, bits, _) = crc32_on_core(timing(), 1, (l, c), false);
    let idle = ev.cycles * bits.contexts - ev.live_contexts;
    let released: u64 = ev.released_intervals().sum();
    // the 3 contexts with no thread and the finished chain after its read
    assert_eq!((ev.released_intervals().count(), released), (4, 48_091));
    let w = Workload {
        name: "crc32",
        how: "one run",
        runs: 1.0,
        units: (1.0, "run"),
        events: &ev,
        bits,
    };
    let prices = Prices::all(&t).expect("prices at every pick");
    restated::check(&w, &b, &prices, &pins::STEP, pins::STEP_WINS);
    restated::check(&w, &tb, &prices, &pins::STEP_TABLE, pins::STEP_TABLE_WINS);
    println!(
        "crc32 as run, idle stopped (#363): {released} of {idle} idle context-cycles released, in {} intervals, \
         of {} context-cycles\n\n\
         | pick | η | core nJ, clocked all held | core nJ, idle stopped | M as run, clocked | \
         M as run, idle stopped | M full barrel | gap closed |\n|---|---|---|---|---|---|---|---|",
        ev.released_intervals().count(),
        ev.cycles * bits.contexts,
    );
    let mut got = Vec::new();
    let mut against = Vec::new();
    for p in Prices::all(&t).expect("prices at every pick") {
        for &eta in p.etas() {
            let clocked = w.row(&b, &p, eta, Gating::Clocked, Hold::All);
            let stopped = w.row(&b, &p, eta, Gating::Clocked, Hold::Stopped);
            let barrel = w.full_barrel(&b, &p, eta);
            let closed = |i: usize| {
                let m = |x: (f64, f64)| [x.0, x.1][i];
                (m(stopped.m_run) - m(clocked.m_run)) / (m(barrel.m_run) - m(clocked.m_run))
            };
            println!(
                "| {} | {eta} | {:.2}–{:.2} | {:.2}–{:.2} | {:.3}–{:.3} | {:.3}–{:.3} | {:.3}–{:.3} | {:.0}–{:.0}% |",
                p.name,
                clocked.run.0 * 1e9,
                clocked.run.1 * 1e9,
                stopped.run.0 * 1e9,
                stopped.run.1 * 1e9,
                clocked.m_run.0,
                clocked.m_run.1,
                stopped.m_run.0,
                stopped.m_run.1,
                barrel.m_run.0,
                barrel.m_run.1,
                closed(0) * 100.0,
                closed(1) * 100.0,
            );
            got.push((stopped.run, stopped.m_run, clocked.run));
            let m = |h: Hold| w.row(&tb, &p, eta, Gating::Clocked, h).m_run;
            against.push((
                p.name.clone(),
                eta,
                (
                    m(Hold::All),
                    m(Hold::Stopped),
                    w.full_barrel(&tb, &p, eta).m_run,
                ),
            ));
        }
    }
    // against the table-driven RV32 crc32, as built and run (#341)
    let bytes: f64 = recant_baseline::suite::checksum::CRC32
        .iter()
        .map(|i| i.len() as f64)
        .sum();
    println!(
        "\ncrc32 as run against Baseline A's table-driven crc32 (#341, measured): {} PISA-T against \
         {} RV32 per run ({:.2} against {:.2} per byte, {:.2}×); Baseline A's run {:.3} nJ, {} cycles \
         (bitwise crc32: {} RV32, {:.3} nJ, {} cycles)\n\n\
         | pick | η | M as run, clocked | M as run, idle stopped | M full barrel |\n|---|---|---|---|---|",
        ev.retired,
        tb.retired,
        ev.retired as f64 / bytes,
        tb.retired / bytes,
        ev.retired as f64 / tb.retired,
        tb.energy * 1e9,
        tb.cycles,
        b.retired,
        b.energy * 1e9,
        b.cycles,
    );
    for (name, eta, (all, stopped, barrel)) in &against {
        println!(
            "| {name} | {eta} | {:.3}–{:.3} | {:.3}–{:.3} | {:.3}–{:.3} |",
            all.0, all.1, stopped.0, stopped.1, barrel.0, barrel.1,
        );
    }
    // the loop only (#341 review): the run's overhead off the RV32 side
    let lb = table_loop(&tb, bytes);
    println!(
        "\nagainst the table-driven byte loop alone ({} RV32 per byte, {} per run, at the run's mean energy \
         per instruction): {:.2}× (whole run {:.2}×)\n\n\
         | pick | η | M as run, clocked | M as run, idle stopped | M full barrel |\n|---|---|---|---|---|",
        TABLE_LOOP_PER_BYTE,
        lb.retired,
        ev.retired as f64 / lb.retired,
        ev.retired as f64 / tb.retired,
    );
    let mut looped = Vec::new();
    for p in Prices::all(&t).expect("prices at every pick") {
        for &eta in p.etas() {
            let m = |h: Hold| w.row(&lb, &p, eta, Gating::Clocked, h).m_run;
            let (all, stopped, barrel) = (
                m(Hold::All),
                m(Hold::Stopped),
                w.full_barrel(&lb, &p, eta).m_run,
            );
            println!(
                "| {} | {eta} | {:.3}–{:.3} | {:.3}–{:.3} | {:.3}–{:.3} |",
                p.name, all.0, all.1, stopped.0, stopped.1, barrel.0, barrel.1,
            );
            // as run it loses on this basis too, at every pick and η
            assert!(all.1 < 1.0 && stopped.1 < 1.0, "{all:?} {stopped:?}");
            looped.push(barrel);
        }
    }
    println!("pinned against the loop, full barrel: {looped:?}");
    assert_eq!(looped.len(), LOOP_BARREL.len(), "{looped:?}");
    for (x, want) in looped.iter().zip(LOOP_BARREL) {
        assert!(near(*x, want), "{looped:?}");
    }
    // the full barrel's wins: the whole run's top η of each pick and
    // stage2-1MHz η 0.9787; the loop's, at neither pick's high-cost end,
    // and at each pick's top η only at its low-cost end
    let wins = |m: &[(f64, f64)]| m.iter().map(|x| x.0 > 1.0).collect::<Vec<_>>();
    let whole: Vec<(f64, f64)> = against.iter().map(|(_, _, x)| x.2).collect();
    assert_eq!(wins(&whole), [false, false, true, false, true, true]);
    assert_eq!(wins(&looped), [false; 6]);
    let low_cost: Vec<bool> = looped.iter().map(|x| x.1 > 1.0).collect();
    assert_eq!(low_cost, [false, false, true, false, false, true]);
    let against: Vec<_> = against.into_iter().map(|(_, _, x)| x).collect();
    println!("pinned against the table: {against:?}");
    assert_eq!((tb.retired, tb.cycles), TABLE_RUN, "{tb:?}");
    assert_eq!(against.len(), STEP_AGAINST_TABLE.len(), "{against:?}");
    for (x, want) in against.iter().zip(STEP_AGAINST_TABLE) {
        assert!(
            near(x.0, want.0) && near(x.1, want.1) && near(x.2, want.2),
            "{against:?}"
        );
    }
    // what the row leaves at the top η of the first pick, nJ per run
    let p = &Prices::all(&t).expect("prices at every pick")[0];
    let top = p.etas().iter().copied().fold(0.0, f64::max);
    let l = Ledger::of(&ev, &bits, p, top, Gating::Clocked, Hold::Stopped);
    let h = p.hold_at(top);
    let latches = |i: usize| [h.0, h.1][i] * (ev.cycles * bits.latches) as f64;
    let live = |i: usize| [h.0, h.1][i] * (ev.live_contexts * bits.context) as f64;
    let rest = |i: usize| [l.hold_core.0, l.hold_core.1][i] - latches(i) - live(i);
    println!(
        "\nidle stopped, {} η {top}, nJ per run: datapath (a pass every cycle) {:.2}–{:.2}; stage latches \
         {:.2}–{:.2}; live contexts' bits {:.2}–{:.2}; idle contexts (state needed: clocked; released: stopped \
         energy, stop charge) {:.3}–{:.3}",
        p.name,
        l.datapath.0 * 1e9,
        l.datapath.1 * 1e9,
        latches(0) * 1e9,
        latches(1) * 1e9,
        live(0) * 1e9,
        live(1) * 1e9,
        rest(0) * 1e9,
        rest(1) * 1e9,
    );
    println!("pinned: {got:?}");
    assert_eq!(got.len(), STOPPED.len(), "{got:?}");
    for (x, want) in got.iter().zip(STOPPED) {
        assert!(
            near(x.0, want.0) && near(x.1, want.1) && near(x.2, want.2),
            "{got:?}"
        );
    }
}

/// crc32 as run (#338's step form) with the idle contexts stopped, by
/// pick (stage2-10MHz, then stage2-1MHz) and η in the sets' order: core
/// energy per run (J) and M as run with the row, and the clocked core
/// energy per run with every context held, low and high.
#[cfg(feature = "opt-in")]
#[allow(clippy::type_complexity)]
const STOPPED: [((f64, f64), (f64, f64), (f64, f64)); 6] = [
    (
        (3.7087777055632435e-8, 4.103315522501413e-8),
        (1.4929877964308778, 1.6518110510669253),
        (9.262165801840455e-8, 1.0075487863467878e-7),
    ),
    (
        (1.725938103595244e-8, 1.9019175807106758e-8),
        (3.2210649200218593, 3.5494899772122293),
        (4.303492671931233e-8, 4.6562067844201126e-8),
    ),
    (
        (1.3104859965162313e-8, 1.4406722976688034e-8),
        (4.2523202604179975, 4.67475426390344),
        (3.264532587569293e-8, 3.520738367857714e-8),
    ),
    (
        (2.216072730396735e-8, 2.4089521043097862e-8),
        (2.543097469243907, 2.7644399554085264),
        (5.4979448825755734e-8, 5.8993446505557287e-8),
    ),
    (
        (1.5611220716025502e-8, 1.6817267798944845e-8),
        (3.642803381167762, 3.9242286759236116),
        (3.861272179530455e-8, 4.110538407565922e-8),
    ),
    (
        (1.2973225006993344e-8, 1.3888165797827633e-8),
        (4.411093652812132, 4.72218742579244),
        (3.2020567852483886e-8, 3.390047004139466e-8),
    ),
];

/// Baseline A's table-driven crc32 run (#341): RV32 instructions retired
/// and cycles, as its table states them.
#[cfg(feature = "opt-in")]
const TABLE_RUN: (f64, f64) = (643.0, 3387.0);

/// The lifter's table kernel (#361), `arrays::crc32::update_block` (eight
/// lookups in `crc32::TABLE`), lifted from recant-lift-kernels' arrays
/// fixture and compiled with the data memory (the block's 8 words, then
/// the table's 256).
#[cfg(feature = "opt-in")]
fn table_block() -> (Lifted, Compiled) {
    let src = concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../recant-lift-kernels/src/arrays.rs"
    );
    let name = "arrays::crc32::update_block";
    let l = recant_lift::lift(&ir::compile_crate_default(src, "arrays", 0), name)
        .unwrap_or_else(|e| panic!("{name}: {e}"));
    let w = l.memory.as_ref().expect("a program with the data memory");
    let checked = recant_mir::wf::check(&w.module).expect("checked");
    let c = recant_backend::compile_mem(&checked, w.msize()).expect("compiles");
    (l, c)
}

/// The full 8-byte blocks of Baseline A's crc32 inputs through the lifted
/// table kernel `(l, c)` on the core, one run per block, each input's
/// blocks in a thread of its own (the tail bytes, under 8 per input, are
/// left out); every run's stop and machine equal to the emulator's and
/// its result to `crc32::update_block`'s. The core's events, the bits it
/// held and the bytes the runs fed.
#[cfg(feature = "opt-in")]
fn table_blocks_on_core((l, c): (&Lifted, &Compiled)) -> (Events, Bits, usize) {
    let w = l.memory.as_ref().expect("a program with the data memory");
    let (base, table) = w.memory.tables()[0];
    let chains: Vec<Vec<[u8; 8]>> = recant_baseline::suite::checksum::CRC32
        .iter()
        .map(|i| i.as_chunks::<8>().0.to_vec())
        .collect();
    let load = |crc: u32, block: &[u8; 8]| {
        let mut s = w.store(l, &[crc]);
        let mut mem = vec![0u32; w.msize() as usize];
        for (k, b) in block.iter().enumerate() {
            mem[k] = u32::from(*b);
        }
        mem[base as usize..][..table.len()].copy_from_slice(table);
        s.extend_from_slice(&mem);
        c.load(&s, Dir::Forward)
    };
    let t = timing();
    let first: Vec<_> = chains.iter().map(|ch| load(0xffff_ffff, &ch[0])).collect();
    let (nregs, words) = (first[0].regs.len(), first[0].prog.len());
    let mut core = Core::new(t, UnFetch::Carried, first.clone());
    let mut crc = vec![0xffff_ffffu32; chains.len()];
    let mut start = first;
    let longest = chains.iter().map(Vec::len).max().unwrap_or(0);
    for k in 0..longest {
        if k > 0 {
            for (t, ch) in chains.iter().enumerate() {
                if let Some(b) = ch.get(k) {
                    start[t] = load(crc[t], b);
                    core.load(t, start[t].clone()).expect("a drained thread");
                }
            }
        }
        core.run(LIMIT, |_, _| {}).expect("no invariant fails");
        for (t, ch) in chains.iter().enumerate() {
            let Some(b) = ch.get(k) else { continue };
            let model = core.take(t);
            let emu = run(LIMIT, Res::Run(start[t].clone()));
            assert_eq!(model.trap(), Some(Trap::THalt), "block {k} of chain {t}");
            assert_eq!(model, emu, "block {k} of chain {t}");
            let next = c.store(model.machine())[l.outputs[0]];
            assert_eq!(next, recant_workloads::crc32::update_block(crc[t], b));
            crc[t] = next;
        }
    }
    let touched: Vec<usize> = core.threads.iter().map(|t| t.touched).collect();
    let bytes = 8 * chains.iter().map(Vec::len).sum::<usize>();
    (
        core.events.clone(),
        Bits::of(&t, nregs, &touched, words),
        bytes,
    )
}

/// Recant with a table (#341's optional row): the lifter's table kernel,
/// as lifted, without recant-opt, on the core, per byte, against crc32 on
/// the core in #338's step form and against Baseline A's measured
/// table-driven crc32, per byte (its run's energy over its 52 bytes, so
/// its call and loop overhead is spread over the bytes too), at every
/// pick and η.
#[cfg(feature = "opt-in")]
#[test]
#[ignore = "audit: periodic Baseline A energy pins"]
fn crc32_table_block_on_core_against_baseline_a() {
    let t = Tables::committed().expect("the committed tables");
    let prices = Prices::all(&t).expect("prices at every pick");
    let tb = table_driven();
    let all: usize = recant_baseline::suite::checksum::CRC32
        .iter()
        .map(|i| i.len())
        .sum();
    let (l, c) = table_block();
    let (ev, bits, bytes) = table_blocks_on_core((&l, &c));
    let w = Workload {
        name: "crc32 by table on the core (full blocks)",
        how: "each input's full 8-byte blocks in a thread of its own",
        runs: 1.0,
        units: (bytes as f64, "byte"),
        events: &ev,
        bits,
    };
    // Baseline A's table-driven run scaled to the bytes the blocks feed
    let per_byte = Baseline {
        energy: tb.energy * bytes as f64 / all as f64,
        cycles: tb.cycles * bytes as f64 / all as f64,
        retired: tb.retired * bytes as f64 / all as f64,
        hz: tb.hz,
    };
    let text = markdown(&w, &per_byte, &prices);
    restated::check(&w, &per_byte, &prices, &pins::BLOCKS, pins::BLOCKS_WINS);
    println!("{text}");
    let mut got = Vec::new();
    for p in &prices {
        for &eta in p.etas() {
            let row = w.row(&per_byte, p, eta, Gating::Clocked, Hold::All);
            let stopped = w.row(&per_byte, p, eta, Gating::Clocked, Hold::Stopped);
            let barrel = w.full_barrel(&per_byte, p, eta);
            println!(
                "{} η {eta}: core nJ per byte {:.3}–{:.3}; M as run {:.3}–{:.3}, idle stopped {:.3}–{:.3}, \
                 full barrel {:.3}–{:.3}",
                p.name,
                row.run.0 * 1e9 / bytes as f64,
                row.run.1 * 1e9 / bytes as f64,
                row.m_run.0,
                row.m_run.1,
                stopped.m_run.0,
                stopped.m_run.1,
                barrel.m_run.0,
                barrel.m_run.1,
            );
            got.push((row.m_run, stopped.m_run, barrel.m_run));
        }
    }
    let pisa = ev.retired as f64 / bytes as f64;
    println!(
        "table kernel on the core: {} PISA-T for {bytes} bytes ({pisa:.2} per byte; step form {:.2}); \
         {} EXCH/MXOR; Baseline A's table-driven crc32 {:.2} RV32 per byte ({:.2}×)\npinned: {got:?}",
        ev.retired,
        STEP_RETIRED as f64 / all as f64,
        ev.mem_ticks / 5,
        tb.retired / all as f64,
        pisa / (tb.retired / all as f64),
    );
    assert_eq!((ev.retired, bytes), TABLE_BLOCK_RUN);
    assert_eq!(got.len(), TABLE_BLOCK.len(), "{got:?}");
    for (x, want) in got.iter().zip(TABLE_BLOCK) {
        assert!(
            near(x.0, want.0) && near(x.1, want.1) && near(x.2, want.2),
            "{got:?}"
        );
    }
}

/// The table kernel's run on the core: PISA-T retired and bytes fed (6
/// blocks: 24.88 PISA-T per byte, against the step form's 58; includes the
/// `layout.stops()` stop-before-effect `XORI` checks for memory modules, with
/// #676 intra-block spill caching, #679 inlined load/store moves, #682
/// narrow XOR in place, #689 leaf-main prologue/epilogue omission, and #696
/// in-place constant-offset fresh selection).
#[cfg(feature = "opt-in")]
const TABLE_BLOCK_RUN: (u64, usize) = (1_194, 48);

/// The table kernel on the core against Baseline A's table-driven crc32
/// per byte, by pick and η as [`STOPPED`]: M as run (clocked, all held),
/// with the idle contexts stopped, and with a full barrel, low and high.
#[cfg(feature = "opt-in")]
#[allow(clippy::type_complexity)]
const TABLE_BLOCK: [((f64, f64), (f64, f64), (f64, f64)); 6] = [
    (
        (0.22867900494809149, 0.24875958693447003),
        (0.5620932188099106, 0.6217845396961214),
        (0.958000320561435, 1.0421234956836005),
    ),
    (
        (0.494834668145297, 0.5353913006549726),
        (1.2091205467591795, 1.3318106416502173),
        (2.073000845948723, 2.2429039245194082),
    ),
    (
        (0.6544231062492633, 0.705783286635824),
        (1.5934295124895992, 1.7506748726800598),
        (2.7415614551581364, 2.956723617883075),
    ),
    (
        (0.3905607614851525, 0.41907523414549896),
        (0.9568216131213028, 1.0398945072589874),
        (1.6361682822016188, 1.7556233845860856),
    ),
    (
        (0.5605232965938309, 0.5967081396641113),
        (1.3686830028798584, 1.4740090682974745),
        (2.348188885730605, 2.499777315410289),
    ),
    (
        (0.67965209218958, 0.7195539284621643),
        (1.6557476831877564, 1.7719515354771007),
        (2.8472527346166494, 3.014412688582701),
    ),
];

/// crc32 as run (#338's step form) with a full barrel against the
/// table-driven crc32's byte loop alone ([`table_loop`]), by pick and η
/// as [`STOPPED`], low and high.
#[cfg(feature = "opt-in")]
const LOOP_BARREL: [(f64, f64); 6] = [
    (0.3322715221339133, 0.3614486892440439),
    (0.7189967807783216, 0.7779257323874762),
    (0.9508794289287953, 1.0255059794422043),
    (0.567486371273608, 0.6089180157564492),
    (0.8144426244684231, 0.8670193482820852),
    (0.9875372478754321, 1.0455147778950296),
];
