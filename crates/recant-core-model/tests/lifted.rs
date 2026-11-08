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

mod support;

#[path = "../../recant-lift/tests/support/ir.rs"]
mod ir;

use recant_backend::{At, Compiled, Target};
use recant_core_model::energy::{Baseline, Gating, Hold, Ledger, Prices, Tables};
use recant_core_model::events::{Bits, Events};
use recant_core_model::lockstep::there_and_back;
use recant_core_model::pipeline::{Core, UnFetch};
use recant_core_model::report::{Row, Workload, assumptions, markdown};
use recant_core_model::timing::Timing;
use recant_core_model::uop::Class;
use recant_emu::machine::{Dir, Res, Trap};
use recant_emu::step::run;
use recant_lift::Lifted;
use recant_mir::ir::Instr;
use recant_opt::pass::Method;
use recant_opt::pipeline::{Report, optimize, optimize_under};
use recant_smt::cert::{self, Outcome, Verdict};
use recant_smt::cert_lift::{self, Io};
use recant_smt::solver::Z3;
use recant_smt::{llvm_ir, llvm_unroll};
use std::cmp::Ordering;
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

/// `name` lifted, optimized (under the lifter's entry contract,
/// `Lifted::contract`, when `under`; else as `recant ... --opt` does, from every
/// entry) and compiled, with what the passes did.
fn optimized(name: &str, under: bool) -> (Lifted, Compiled, Report) {
    let mut l = recant_lift::lift(ir::ir(), name).unwrap_or_else(|e| panic!("{name}: {e}"));
    let (m, report) = match under {
        true => optimize_under(&l.module, &l.contract()),
        false => optimize(&l.module),
    };
    l.module = m;
    let c = recant_backend::compile(&l.checked().expect("checked"))
        .unwrap_or_else(|e| panic!("{name}: {e}"));
    (l, c, report)
}

/// Where the PISA-T instructions of a straight-line lifted `main` come
/// from (its one block runs once per run, so these are per run too).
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
fn split(l: &Lifted, c: &Compiled) -> Split {
    let b = &l.module.main.blocks[0];
    let out = b.head.values()[l.out()];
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
/// emulator's; `(l, c)` is the byte step. The core's events and the bits
/// it held.
fn crc32_on_core(t: Timing, copies: usize, (l, c): (&Lifted, &Compiled)) -> (Events, Bits) {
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
    let (l, c) = compiled("kernels::crc32_byte");
    for (copies, how) in [
        (1, "one run: each input in a thread of its own"),
        (2, "two runs at once: four threads"),
    ] {
        let (ev, bits) = crc32_on_core(timing(), copies, (&l, &c));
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
            assert!(near(row.run, (579.212e-9, 611.661e-9)), "{:?}", row.run);
            assert_eq!(ev.retired, 60_684);
            // with the idle contexts stopped (#363)
            let stopped = w.row(&b, p, top, Gating::Clocked, Hold::Stopped);
            assert!(
                near(stopped.run, (231.333e-9, 249.257e-9)),
                "{:?}",
                stopped.run
            );
            assert!(
                near(stopped.m_run, (0.245634, 0.264667)),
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
    let (ev3, bits3) = crc32_on_core(t3, 1, (&l, &c));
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
fn table_driven() -> Baseline {
    Baseline::crc32_table().expect("Baseline A's crc32_table row")
}

/// The table-driven crc32's byte loop in RV32 instructions per byte: `lbu
/// xor zext.b slli add lw srli addi xor bne`, read from the firmware's
/// disassembly (the #341 review). Baseline A's report gives class shares,
/// not this count; it agrees with them: its 50 taken branches are the
/// loop's back edges (8 + 42 for the inputs' 9 and 43 bytes).
const TABLE_LOOP_PER_BYTE: f64 = 10.0;

/// [`table_driven`]'s row cut to its byte loop: [`TABLE_LOOP_PER_BYTE`]
/// instructions per byte at the run's mean energy and cycles per
/// instruction (the loop's own share of the run's energy is not measured
/// apart).
fn table_loop(tb: &Baseline, bytes: f64) -> Baseline {
    let k = TABLE_LOOP_PER_BYTE * bytes / tb.retired;
    Baseline {
        energy: tb.energy * k,
        cycles: tb.cycles * k,
        retired: tb.retired * k,
        hz: tb.hz,
    }
}

/// The lifted function `name` (its last path segment names the symbol)
/// proved for `l`'s module by the `lift` certificate: from the lifter's
/// start store (the inputs zero-extended, every other variable 0), the
/// forward run ends with the inputs unchanged, every ancilla 0 and the
/// LLVM result in `out`. The verdict.
fn proved(l: &Lifted, name: &str) -> Verdict {
    let ir = ir::ir();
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
fn crc32_report(what: &str, (l, c): (&Lifted, &Compiled)) -> (Events, Row, Row) {
    let t = Tables::committed().expect("the committed tables");
    let prices = Prices::all(&t).expect("prices at every pick");
    let b = Baseline::of(&t, "crc32").expect("Baseline A's crc32 row");
    let bytes = recant_baseline::suite::checksum::CRC32
        .iter()
        .map(|i| i.len())
        .sum::<usize>();
    let (ev, bits) = crc32_on_core(timing(), 1, (l, c));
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

#[test]
#[ignore = "tier2"]
fn tier2_crc32_optimized_on_core_against_baseline_a() {
    let _budget = recant_meter::budget!();
    let name = "kernels::crc32_byte";
    // as lifted: where each run's instructions come from (#311's run)
    let (l0, c0) = compiled(name);
    let sp = split(&l0, &c0);
    println!("{name} as lifted, PISA-T instructions per byte by statement: {sp:?}");
    assert_eq!(
        (sp.compute, sp.copy, sp.uncompute, sp.mem, sp.mac),
        (564, 5, 564, 326, 32)
    );
    // `--opt` as `recant ... --opt` runs it (every entry): the e-graph's
    // rewrites only; the selects end every linear region
    let (lp, cp, rp) = optimized(name, false);
    assert!(rp.regions.iter().all(|r| !r.accepted));
    let kept = rp.updates.iter().filter(|u| u.accepted).count();
    println!("--opt from every entry: {kept} operands rewritten, no region kept");
    let (evp, rowp, _) = crc32_report("crc32, --opt from every entry", (&lp, &cp));
    assert!(near(rowp.run, (571.278e-9, 603.282e-9)), "{:?}", rowp.run);
    assert_eq!(evp.retired, 59_852);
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
    assert_eq!(figures, (109, 57, (109, 35), (Some(1152), Some(61))));
    // the program measured here is proved by the `lift` certificate in
    // `the_optimized_crc32_step_is_proved_by_its_lift_certificate` (opt-in:
    // it needs Z3)
    let (ev, row, barrel) = crc32_report("crc32, --opt under the lifter's contract", (&l, &c));
    // the figures of the #36 comment, pinned (#311's run: 61,308; #336's
    // by slots: 14,924, 142.8–150.8 nJ)
    assert_eq!(ev.retired, RETIRED);
    assert_eq!(per_byte(&ev), CLASSES);
    assert!(near(row.run, RUN), "{:?}", row.run);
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

/// The optimized crc32 run's figures (#338), pinned: PISA-T instructions
/// retired per run; passes per byte by class (`Class::ALL`: Add, Logic,
/// Shift, Mul, Move, Control); core energy per run (J), M as run and M
/// with a full barrel, at stage2-10MHz, η 0.9858, clocked, all held.
const RETIRED: u64 = 3_120;
const CLASSES: [u64; 6] = [18, 14, 28, 0, 0, 0];
const RUN: (f64, f64) = (30.2543e-9, 31.9492e-9);
const M_RUN: (f64, f64) = (1.91635, 2.02371);
const M_BARREL: (f64, f64) = (8.05667, 8.50802);

/// crc32 as run (the optimized byte step `(l, c)`, one run) at every pick
/// and η: core energy per run and M as run, clocked with every context
/// held and with the idle contexts stopped (#363, #301's stop and
/// restart), and M with a full barrel (no context idle, so the row leaves
/// it as it is), printed and checked against [`STOPPED`]; the share of the
/// gap from M as run to the full barrel the row closes. Then the same
/// rows against Baseline A's measured table-driven crc32 (#341,
/// [`table_driven`]), checked against [`AGAINST_TABLE`].
fn idle_stopped_rows((l, c): (&Lifted, &Compiled)) {
    let t = Tables::committed().expect("the committed tables");
    let b = Baseline::of(&t, "crc32").expect("Baseline A's crc32 row");
    let tb = table_driven();
    let (ev, bits) = crc32_on_core(timing(), 1, (l, c));
    let idle = ev.cycles * bits.contexts - ev.live_contexts;
    let released: u64 = ev.released_intervals().sum();
    // the 3 contexts with no thread and the finished chain after its read
    assert_eq!((ev.released_intervals().count(), released), (4, 49_721));
    let w = Workload {
        name: "crc32",
        how: "one run",
        runs: 1.0,
        units: (1.0, "run"),
        events: &ev,
        bits,
    };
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
    // stage2-1MHz η 0.9777; the loop's, the top η of each pick only
    let wins = |m: &[(f64, f64)]| m.iter().map(|x| x.0 > 1.0).collect::<Vec<_>>();
    let whole: Vec<(f64, f64)> = against.iter().map(|(_, _, x)| x.2).collect();
    assert_eq!(wins(&whole), [false, false, true, false, true, true]);
    assert_eq!(wins(&looped), [false, false, true, false, false, true]);
    let against: Vec<_> = against.into_iter().map(|(_, _, x)| x).collect();
    println!("pinned against the table: {against:?}");
    assert_eq!((tb.retired, tb.cycles), TABLE_RUN, "{tb:?}");
    assert_eq!(against.len(), AGAINST_TABLE.len(), "{against:?}");
    for (x, want) in against.iter().zip(AGAINST_TABLE) {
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
#[allow(clippy::type_complexity)]
const STOPPED: [((f64, f64), (f64, f64), (f64, f64)); 6] = [
    // stage2-10MHz, η 0.9457
    (
        (38.3394e-9, 41.4409e-9),
        (1.47743, 1.59695),
        (95.7533e-9, 101.7558e-9),
    ),
    // stage2-10MHz, η 0.9779
    (
        (17.3080e-9, 18.6709e-9),
        (3.27922, 3.53743),
        (43.1581e-9, 45.7016e-9),
    ),
    // stage2-10MHz, η 0.9858
    (
        (12.1482e-9, 13.0844e-9),
        (4.67930, 5.03994),
        (30.2543e-9, 31.9492e-9),
    ),
    // stage2-1MHz, η 0.9631
    (
        (22.6436e-9, 24.1283e-9),
        (2.53752, 2.70390),
        (56.1768e-9, 59.0842e-9),
    ),
    // stage2-1MHz, η 0.9777
    (
        (15.7532e-9, 16.6675e-9),
        (3.67337, 3.88656),
        (38.9584e-9, 40.7325e-9),
    ),
    // stage2-1MHz, η 0.9847
    (
        (12.4497e-9, 13.0905e-9),
        (4.67714, 4.91788),
        (30.7030e-9, 31.9337e-9),
    ),
];

/// Baseline A's table-driven crc32 run (#341): RV32 instructions retired
/// and cycles, as its table states them.
const TABLE_RUN: (f64, f64) = (643.0, 3387.0);

/// crc32 as run (#338's step form) against Baseline A's table-driven
/// crc32 (#341), the whole run, by pick and η as [`STOPPED`]: M as run
/// (clocked, every context held), M as run with the idle contexts
/// stopped, and M with a full barrel, low and high.
#[allow(clippy::type_complexity)]
const AGAINST_TABLE: [((f64, f64), (f64, f64), (f64, f64)); 6] = [
    // stage2-10MHz, η 0.9457
    (
        (0.096712, 0.102775),
        (0.237471, 0.256681),
        (0.406593, 0.432081),
    ),
    // stage2-10MHz, η 0.9779
    (
        (0.215331, 0.228022),
        (0.527077, 0.56858),
        (0.905289, 0.958643),
    ),
    // stage2-10MHz, η 0.9858
    (
        (0.30802, 0.325276),
        (0.752114, 0.810081),
        (1.29497, 1.36751),
    ),
    // stage2-1MHz, η 0.9631
    (
        (0.166559, 0.175179),
        (0.407862, 0.434605),
        (0.700242, 0.736482),
    ),
    // stage2-1MHz, η 0.9777
    (
        (0.241601, 0.252603),
        (0.590429, 0.624697),
        (1.01573, 1.06198),
    ),
    // stage2-1MHz, η 0.9847
    ((0.30817, 0.320522), (0.751768, 0.790462), (1.2956, 1.34753)),
];

/// The lifter's table kernel (#361), `arrays::crc32::update_block` (eight
/// lookups in `crc32::TABLE`), lifted from recant-lift-kernels' arrays
/// fixture and compiled with the data memory (the block's 8 words, then
/// the table's 256).
fn table_block() -> (Lifted, Compiled) {
    let src = concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../recant-lift-kernels/src/arrays.rs"
    );
    let name = "arrays::crc32::update_block";
    let l = recant_lift::lift(&ir::compile_crate(src, "arrays", 0), name)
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
#[test]
#[ignore = "tier2"]
fn tier2_crc32_table_block_on_core_against_baseline_a() {
    let _budget = recant_meter::budget!();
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
        RETIRED as f64 / all as f64,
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
/// blocks: 100.1 PISA-T per byte, against the step form's 60).
const TABLE_BLOCK_RUN: (u64, usize) = (4_806, 48);

/// The table kernel on the core against Baseline A's table-driven crc32
/// per byte, by pick and η as [`STOPPED`]: M as run (clocked, all held),
/// with the idle contexts stopped, and with a full barrel, low and high.
#[allow(clippy::type_complexity)]
const TABLE_BLOCK: [((f64, f64), (f64, f64), (f64, f64)); 6] = [
    // stage2-10MHz, η 0.9457
    (
        (0.0583976, 0.0620584),
        (0.143993, 0.155665),
        (0.243651, 0.258925),
    ),
    // stage2-10MHz, η 0.9779
    (
        (0.130024, 0.137687),
        (0.319817, 0.345074),
        (0.542495, 0.574467),
    ),
    // stage2-10MHz, η 0.9858
    (
        (0.185992, 0.196411),
        (0.456605, 0.491925),
        (0.77601, 0.819484),
    ),
    // stage2-1MHz, η 0.9631
    (
        (0.100573, 0.105778),
        (0.247345, 0.263597),
        (0.419621, 0.441338),
    ),
    // stage2-1MHz, η 0.9777
    (
        (0.145886, 0.152529),
        (0.358173, 0.379012),
        (0.608677, 0.636395),
    ),
    // stage2-1MHz, η 0.9847
    (
        (0.186082, 0.193541),
        (0.456172, 0.479717),
        (0.776388, 0.807508),
    ),
];

/// crc32 as run (#338's step form) with a full barrel against the
/// table-driven crc32's byte loop alone ([`table_loop`]), by pick and η
/// as [`STOPPED`], low and high.
const LOOP_BARREL: [(f64, f64); 6] = [
    // stage2-10MHz, η 0.9457
    (0.328816, 0.349428),
    // stage2-10MHz, η 0.9779
    (0.732116, 0.775263),
    // stage2-10MHz, η 0.9858
    (1.04725, 1.10592),
    // stage2-1MHz, η 0.9631
    (0.566292, 0.5956),
    // stage2-1MHz, η 0.9777
    (0.821431, 0.858836),
    // stage2-1MHz, η 0.9847
    (1.04776, 1.08976),
];
