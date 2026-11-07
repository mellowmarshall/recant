//! The lifted kernels (`crates/recant-lift-kernels`, lifted from rustc's
//! LLVM IR and compiled by the backend) on the core model: equal to the
//! emulator forward and backward, and Baseline A's crc32 workload run
//! through the lifted byte step, with its energy against Baseline A's
//! measured run.

mod support;

#[path = "../../recant-lift/tests/support/ir.rs"]
mod ir;

use recant_backend::Compiled;
use recant_core_model::energy::{Baseline, Gating, Hold, Ledger, Prices, Tables};
use recant_core_model::events::{Bits, Events};
use recant_core_model::lockstep::there_and_back;
use recant_core_model::pipeline::{Core, UnFetch};
use recant_core_model::report::{Workload, assumptions, markdown};
use recant_core_model::timing::Timing;
use recant_emu::machine::{Dir, Res, Trap};
use recant_emu::step::run;
use recant_lift::Lifted;
use support::{groups, timing};

/// The step limit of each leg.
const LIMIT: u64 = 2_000_000;

/// The kernels of the lifter's fixture that lift (recant-lift's
/// `tests/kernels.rs`).
const KERNELS: [&str; 21] = [
    "kernels::qr",
    "kernels::qr_a",
    "kernels::qr_b",
    "kernels::qr_c",
    "kernels::qr_d",
    "kernels::crc32_step",
    "kernels::crc32_byte",
    "kernels::qr_rounds_a",
    "kernels::ops_signed",
    "kernels::ops_unsigned",
    "kernels::ops_narrow",
    "kernels::ops_compare",
    "kernels::ops_loop",
    "kernels::ops_shift8",
    "kernels::ops_funnel",
    "kernels::ops_sext",
    "kernels::ops_minmax",
    "kernels::ops_branches",
    "kernels::ops_loops",
    "kernels::ops_join_loop",
    "kernels::ops_inplace",
];

/// `name` lifted and compiled.
fn compiled(name: &str) -> (Lifted, Compiled) {
    let l = recant_lift::lift(ir::ir(), name).unwrap_or_else(|e| panic!("{name}: {e}"));
    let c = recant_backend::compile(&l.checked().expect("checked"))
        .unwrap_or_else(|e| panic!("{name}: {e}"));
    (l, c)
}

/// `n` deterministic words (splitmix64 from `seed`) after edge words; a
/// loop kernel's words are cut to 6 bits, so its trip counts stay small.
fn words(n: usize, seed: u64, small: bool) -> Vec<u32> {
    let mut out = vec![0, 1, 2, 0x7fff_ffff, 0x8000_0000, 0xffff_ffff, 0xdead_beef];
    let mut s = seed;
    while out.len() < n {
        s = s.wrapping_add(0x9e37_79b9_7f4a_7c15);
        let mut z = s;
        z = (z ^ (z >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
        out.push((z ^ (z >> 31)) as u32);
    }
    out.truncate(n);
    if small {
        out.iter_mut().for_each(|w| *w &= 0x3f);
    }
    out
}

#[test]
#[ignore = "tier2"]
fn tier2_lifted_kernels_run_equal_there_and_back() {
    let _budget = recant_meter::budget!();
    let mut named = Vec::new();
    for (k, name) in KERNELS.iter().enumerate() {
        let (l, c) = compiled(name);
        let small = name.contains("loop") || name.contains("rounds");
        let n = l.inputs.len();
        let w = words(4 * n, k as u64, small);
        for (j, args) in w.chunks(n).enumerate() {
            named.push((format!("{name}#{j}"), c.load(&l.store(args), Dir::Forward)));
        }
    }
    let mut retired = 0;
    for (names, ms) in groups(&named, timing().threads) {
        let r = there_and_back(timing(), UnFetch::Carried, ms, LIMIT)
            .unwrap_or_else(|e| panic!("{names:?}: {e}"));
        assert_eq!(r.events.passes, r.emu_classes, "{names:?}");
        assert_eq!(r.events.mem_ticks, 5 * r.emu_mem, "{names:?}");
        retired += r.events.retired;
    }
    println!(
        "lifted kernels: {} runs there and back, {retired} instructions compared",
        named.len()
    );
}

/// Baseline A's crc32 workload (its inputs, `recant_baseline::suite`)
/// through the lifted byte step on a core of shape `t`, one run per byte,
/// each input's bytes in a thread of its own, `copies` runs of the
/// workload at once; every run's stop and machine equal to the
/// emulator's. The core's events and the bits it held.
fn crc32_on_core(t: Timing, copies: usize) -> (Events, Bits) {
    let (l, c) = compiled("kernels::crc32_byte");
    let inputs = recant_baseline::suite::checksum::CRC32;
    let chains: Vec<&[u8]> = (0..copies).flat_map(|_| inputs.iter().copied()).collect();
    assert!(chains.len() <= t.threads);
    let load = |crc: u32, b: u8| c.load(&l.store(&[crc, u32::from(b)]), Dir::Forward);
    let first: Vec<_> = chains.iter().map(|ch| load(0xffff_ffff, ch[0])).collect();
    let (nregs, words) = (first[0].regs.len(), first[0].prog.len());
    let mut core = Core::new(t, UnFetch::Carried, first.clone());
    let mut crc = vec![0xffff_ffffu32; chains.len()];
    let mut start = first;
    let longest = chains.iter().map(|ch| ch.len()).max().unwrap_or(0);
    for k in 0..longest {
        if k > 0 {
            for (t, ch) in chains.iter().enumerate() {
                if let Some(&b) = ch.get(k) {
                    start[t] = load(crc[t], b);
                    core.load(t, start[t].clone()).expect("a drained thread");
                }
            }
        }
        core.run(LIMIT, |_, _| {}).expect("no invariant fails");
        for (t, ch) in chains.iter().enumerate() {
            if k >= ch.len() {
                continue;
            }
            let model = core.outcome(t);
            let emu = run(LIMIT, Res::Run(start[t].clone()));
            assert_eq!(model.trap(), Some(Trap::THalt), "byte {k} of chain {t}");
            assert_eq!(model, emu, "byte {k} of chain {t}");
            crc[t] = c.store(model.machine())[l.out()];
        }
    }
    for (t, ch) in chains.iter().enumerate() {
        assert_eq!(!crc[t], recant_workloads::crc32::checksum(ch), "chain {t}");
    }
    let touched: Vec<usize> = core.threads.iter().map(|t| t.touched).collect();
    (core.events.clone(), Bits::of(&t, nregs, &touched, words))
}

/// `x` is `want` within one part in 10^4, at both ends.
fn near(x: (f64, f64), want: (f64, f64)) -> bool {
    let close = |a: f64, b: f64| ((a - b) / b).abs() < 1e-4;
    close(x.0, want.0) && close(x.1, want.1)
}

#[test]
#[ignore = "tier2"]
fn tier2_crc32_workload_energy_against_baseline_a() {
    let _budget = recant_meter::budget!();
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
    for (copies, how) in [
        (1, "one run: each input in a thread of its own"),
        (2, "two runs at once: four threads"),
    ] {
        let (ev, bits) = crc32_on_core(timing(), copies);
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
        if copies == 1 {
            // the figures of the #36 comment, pinned (stage2-10MHz, top η)
            let row = w.row(&b, p, top, Gating::Clocked, Hold::All);
            assert!(near(row.run, (585.163e-9, 617.945e-9)), "{:?}", row.run);
            assert_eq!(ev.retired, 61_308);
            base = Some(Ledger::of(&ev, &bits, p, top, Gating::Clocked, Hold::All).core());
        }
    }
    println!("{}", assumptions(&prices));
    // the shape's sensitivity to D: one more EX cycle (P 7, N 6)
    let mut t3 = Timing { ex: 3, ..timing() };
    t3.threads = t3.min_threads();
    let (ev3, bits3) = crc32_on_core(t3, 1);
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
