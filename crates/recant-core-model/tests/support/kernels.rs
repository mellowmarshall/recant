//! The lifted kernels' runs (`crates/recant-lift-kernels`, lifted from
//! rustc's LLVM IR and compiled by the backend), shared by `lifted.rs` and
//! `dual.rs` (#404): the fixture's kernels and their inputs, crc32's byte
//! step as lifted and optimized, and Baseline A's crc32 workload through
//! the step on the core, with single or dual issue.

use recant_backend::Compiled;
use recant_core_model::events::{Bits, Events};
use recant_core_model::timing::Timing;
use recant_emu::machine::{Dir, Machine, Res, Trap};
use recant_emu::step::run;
use recant_lift::Lifted;
use recant_opt::pipeline::{Report, optimize, optimize_under};

use super::{bits, core, ir};

/// The step limit of each leg.
pub const LIMIT: u64 = 2_000_000;

/// crc32 through the byte step optimized under the lifter's contract
/// (#338), pinned: PISA-T instructions retired per run, and core energy per
/// run (J) at stage2-10MHz, η 0.9844, clocked, all held (`lifted.rs` and
/// `dual.rs`).
pub const STEP_RETIRED: u64 = 3_016;
pub const STEP_RUN: (f64, f64) = (32.4778e-9, 34.8633e-9);

/// The kernels of the lifter's fixture that lift (recant-lift's
/// `tests/kernels.rs`).
pub const KERNELS: [&str; 21] = [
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
pub fn compiled(name: &str) -> (Lifted, Compiled) {
    let g = recant_lift::gate(ir::ir_default()).expect("default IR passes the gate");
    compiled_gated(&g, name)
}

/// `name` lifted from `gated` and compiled.
pub fn compiled_gated(gated: &recant_lift::Gated<'_>, name: &str) -> (Lifted, Compiled) {
    let l = recant_lift::lift_gated(gated, name).unwrap_or_else(|e| panic!("{name}: {e}"));
    let c = recant_backend::compile(&l.checked().expect("checked"))
        .unwrap_or_else(|e| panic!("{name}: {e}"));
    (l, c)
}

/// `name` lifted, optimized (under the lifter's entry contract,
/// `Lifted::contract`, when `under`; else as `recant ... --opt` does, from every
/// entry) and compiled, with what the passes did.
pub fn optimized(name: &str, under: bool) -> (Lifted, Compiled, Report) {
    let mut l = recant_lift::lift(ir::ir_default(), name).unwrap_or_else(|e| panic!("{name}: {e}"));
    let (m, report) = match under {
        true => optimize_under(&l.module, &l.contract()),
        false => optimize(&l.module),
    };
    l.module = m;
    let c = recant_backend::compile(&l.checked().expect("checked"))
        .unwrap_or_else(|e| panic!("{name}: {e}"));
    (l, c, report)
}

/// `n` deterministic words (splitmix64 from `seed`) after edge words; a
/// loop kernel's words are cut to 6 bits, so its trip counts stay small.
pub fn words(n: usize, seed: u64, small: bool) -> Vec<u32> {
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

/// Every kernel of [`KERNELS`] on four sets of its inputs ([`words`]):
/// names and start machines.
pub fn kernel_runs() -> Vec<(String, Machine)> {
    let gated = recant_lift::gate(ir::ir_default()).expect("default IR passes the gate");
    let mut named = Vec::new();
    for (k, name) in KERNELS.iter().enumerate() {
        let (l, c) = compiled_gated(&gated, name);
        let small = name.contains("loop") || name.contains("rounds");
        let n = l.inputs.len();
        let w = words(4 * n, k as u64, small);
        for (j, args) in w.chunks(n).enumerate() {
            named.push((format!("{name}#{j}"), c.load(&l.store(args), Dir::Forward)));
        }
    }
    named
}

/// Baseline A's crc32 workload (its inputs, `recant_baseline::suite`)
/// through the lifted byte step on a core of shape `t`, one run per byte,
/// each input's bytes in a thread of its own, `copies` runs of the
/// workload at once; every run's stop and machine equal to the
/// emulator's; `(l, c)` is the byte step; with dual issue if `dual`
/// (#404). The core's events, the bits it held and every run's start.
pub fn crc32_on_core(
    t: Timing,
    copies: usize,
    (l, c): (&Lifted, &Compiled),
    dual: bool,
) -> (Events, Bits, Vec<Machine>) {
    let inputs = recant_baseline::suite::checksum::CRC32;
    let chains: Vec<&[u8]> = (0..copies).flat_map(|_| inputs.iter().copied()).collect();
    assert!(chains.len() <= t.threads);
    let load = |crc: u32, b: u8| c.load(&l.store(&[crc, u32::from(b)]), Dir::Forward);
    let first: Vec<_> = chains.iter().map(|ch| load(0xffff_ffff, ch[0])).collect();
    let (nregs, words) = (first[0].regs.len(), first[0].prog.len());
    let mut core = core(t, first.clone(), dual);
    let mut crc = vec![0xffff_ffffu32; chains.len()];
    let mut starts = first.clone();
    let mut start = first;
    let longest = chains.iter().map(|ch| ch.len()).max().unwrap_or(0);
    for k in 0..longest {
        if k > 0 {
            for (t, ch) in chains.iter().enumerate() {
                if let Some(&b) = ch.get(k) {
                    start[t] = load(crc[t], b);
                    starts.push(start[t].clone());
                    core.load(t, start[t].clone()).expect("a drained thread");
                }
            }
        }
        core.run(LIMIT, |_, _| {}).expect("no invariant fails");
        for (t, ch) in chains.iter().enumerate() {
            if k >= ch.len() {
                continue;
            }
            let model = core.take(t);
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
    let bits = bits(&t, Bits::of(&t, nregs, &touched, words), nregs, dual);
    (core.events.clone(), bits, starts)
}
