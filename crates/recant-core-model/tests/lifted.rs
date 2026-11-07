//! The lifted kernels (`crates/recant-lift-kernels`, lifted from rustc's
//! LLVM IR and compiled by the backend) on the core model: equal to the
//! emulator forward and backward, and Baseline A's crc32 workload run
//! through the lifted byte step, with its energy against Baseline A's
//! measured run.

mod support;

#[path = "../../recant-lift/tests/support/ir.rs"]
mod ir;

use recant_backend::Compiled;
use recant_core_model::energy::{Baseline, Prices, Tables};
use recant_core_model::events::{core_bits, mem_bits};
use recant_core_model::lockstep::there_and_back;
use recant_core_model::pipeline::{Core, UnFetch};
use recant_core_model::report::{Workload, markdown};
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
/// through the lifted byte step, one run per byte, each input's bytes in
/// a thread of its own, `copies` runs of the workload at once; every
/// run's stop and machine equal to the emulator's. The core's events, the
/// program's register count and data words.
fn crc32_on_core(copies: usize) -> (recant_core_model::events::Events, usize, Vec<usize>) {
    let (l, c) = compiled("kernels::crc32_byte");
    let inputs = recant_baseline::suite::checksum::CRC32;
    let chains: Vec<&[u8]> = (0..copies).flat_map(|_| inputs.iter().copied()).collect();
    assert!(chains.len() <= timing().threads);
    let load = |crc: u32, b: u8| c.load(&l.store(&[crc, u32::from(b)]), Dir::Forward);
    let first: Vec<_> = chains.iter().map(|ch| load(0xffff_ffff, ch[0])).collect();
    let nregs = first[0].regs.len();
    let mut core = Core::new(timing(), UnFetch::Carried, first.clone());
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
    let touched = core.threads.iter().map(|t| t.touched).collect();
    (core.events.clone(), nregs, touched)
}

#[test]
#[ignore = "tier2"]
fn tier2_crc32_workload_energy_against_baseline_a() {
    let _budget = recant_meter::budget!();
    let t = Tables::committed().expect("the committed tables");
    let prices = Prices::all(&t).expect("prices at every pick");
    let b = Baseline::of(&t, "crc32").expect("Baseline A's crc32 row");
    for (copies, how) in [
        (1, "one run: each input a thread, 3 of 5 slots idle"),
        (2, "two runs at once: 4 of 5 threads busy"),
    ] {
        let (ev, nregs, touched) = crc32_on_core(copies);
        let w = Workload {
            name: "crc32",
            how,
            runs: copies as f64,
            events: &ev,
            core_bits: core_bits(&timing(), nregs),
            mem_bits: mem_bits(&touched),
        };
        let text = markdown(&w, &b, &prices);
        println!("{text}");
        assert!(text.contains("UNCALIBRATED"));
        assert_eq!(ev.retired % (copies as u64), 0);
    }
}
