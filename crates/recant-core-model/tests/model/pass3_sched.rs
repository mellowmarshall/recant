//! Pass 3, slices 1 to 3 (issues #879, #909, #920, #36, #27): 8-phase barrel-thread tank-load
//! analyzer (`recant_core_model::tank`) and launch-stagger search
//! (`recant_core_model::sched`) combined with Pass 3 R-MIR DAG scheduling
//! (`recant_opt::sched::schedule`) on `Core::with_dual_issue()`.
//!
//! Verifies 0 hardware invariant violations, instruction-by-instruction forward
//! and backward lockstep parity with `recant-emu`, higher-or-equal (and
//! strictly higher on parallel kernels) Invariant-9 dual-issue pairing, and
//! strictly lower peak and dummy ballast capacitance (`UNCALIBRATED` / `[I]`
//! via `recant_spice::bank_lock_ballast::Ballast::plan`) on real 5-thread
//! barrel workloads, including the #44 stdlib kernels whose procedures Pass 3
//! slice 2 schedules across `call` sites by exact callee footprints and slice
//! 3 across assertion-only bounds-check and zero-check diamonds.

use crate::support::timing;

use recant_backend::Compiled;
use recant_core_model::lockstep::there_and_back_on;
use recant_core_model::pipeline::{Core, UnFetch};
use recant_core_model::sched::{
    Pass3Comparison, StaggerConfig, StaggerRun, compare_pass3, run_staggered, search_stagger,
};
use recant_core_model::tank::{self, CALIBRATION};
use recant_emu::machine::{Dir, Machine};
use recant_mir::wf;
use recant_opt::sched::schedule;
use recant_spice::bank_trace::Stage;
use recant_spice::tank_schema::tank_trace_header;

const LIMIT: u64 = 100_000;

const CHACHA_QR: &str = include_str!("../../../../spec/lang/examples/chacha_quarter_round.rc");
const LINEAR_LAYER: &str = include_str!("../../../../spec/lang/examples/linear_layer.rc");
const DOT_PRODUCT: &str = include_str!("../../../../spec/lang/examples/dot_product.rc");
const EXPRESSIONS: &str = include_str!("../../../../spec/lang/examples/expressions.rc");
const ARX_HASH: &str = include_str!("../../../../spec/lang/examples/scoped/arx_hash.rc");

// #44 Stdlib v0 kernels (Pass 3 slice 2, #909).
const CRC32_BYTE: &str = include_str!("../../../../spec/lang/examples/scoped/crc32_byte.rc");
const SIPHASH_ROUND: &str = include_str!("../../../../spec/lang/examples/scoped/siphash_round.rc");
const PID_STRUCT: &str = include_str!("../../../../spec/lang/examples/scoped/pid_struct.rc");
const FIR_ARRAY: &str = include_str!("../../../../spec/lang/examples/scoped/fir_array.rc");
const POPCOUNT: &str = include_str!("../../../../spec/lang/examples/scoped/popcount.rc");

/// Two-lane ARX kernel with four pure `mix` calls and independent whitening
/// chains after them (Pass 3 slice 2, #909): the end-to-end multi-call case.
const MULTI_CALL_ARX: &str = include_str!("../../../recant-opt/tests/fixtures/multi_call_arx.rc");

/// #938's 32-sample signed closed-loop `pid_struct.rc` in core operators
/// (the same R-MIR): the Pass 3 unstaggered peak regression #941.
const SIGNED_PID_LOOP: &str = include_str!("../../../recant-opt/tests/fixtures/signed_pid_loop.rc");

/// Two independent RFC 8439 ChaCha20 quarter rounds in one straight-line block.
const DUAL_CHACHA_QR: &str = include_str!("../../../recant-opt/tests/fixtures/dual_chacha_qr.rc");

/// Compile `src` both unscheduled (naive) and Pass 3 DAG-scheduled.
fn compile_pair(src: &str) -> (Compiled, Compiled) {
    let (a, b, _) = compile_pair_mem(src, 0);
    (a, b)
}

/// [`compile_pair`] with `msize` data-memory words, plus the count of blocks
/// Pass 3 changed.
fn compile_pair_mem(src: &str, msize: u32) -> (Compiled, Compiled, usize) {
    let parsed = recant_syntax::parse(src).expect("parses");
    let orig = recant_mir::lower::lower(&parsed).expect("lowers");
    let (sched_mod, rep) = schedule(&orig);
    let ca = wf::check(&orig).expect("orig wf");
    let cb = wf::check(&sched_mod).expect("sched wf");
    let comp_a = recant_backend::compile_mem(&ca, msize).expect("orig compiles");
    let comp_b = recant_backend::compile_mem(&cb, msize).expect("sched compiles");
    (comp_a, comp_b, rep.blocks_changed)
}

/// Build 5 distinct start stores from `base` by perturbing `perturb_indices`
/// per barrel context.
fn five_stores(base: &[u32], perturb_indices: &[usize]) -> Vec<Vec<u32>> {
    (0..5u32)
        .map(|k| {
            let mut st = base.to_vec();
            for &idx in perturb_indices {
                st[idx] = st[idx].wrapping_add(k.wrapping_mul(0x0101_0101));
            }
            st
        })
        .collect()
}

/// Load `stores` into 5 machines for `compiled`.
fn load_all(compiled: &Compiled, stores: &[Vec<u32>]) -> Vec<Machine> {
    stores
        .iter()
        .map(|st| compiled.load(st, Dir::Forward))
        .collect()
}

/// Assert tank trace structural invariants and exact `Ballast::plan` flatness
/// (`data_f + ballast_f == peak_f` every cycle).
fn assert_tank_valid(name: &str, trace: &tank::TankTrace, expected_cycles: u64) {
    assert_eq!(trace.label, CALIBRATION, "{name}: must be UNCALIBRATED");
    assert_eq!(
        trace.stage,
        Stage::of_data().expect("stage"),
        "{name}: stage mismatch"
    );
    assert_eq!(
        trace.rows.len(),
        expected_cycles as usize,
        "{name}: row count must equal cycles"
    );
    let peak = trace.peak_f();
    assert!(peak > 0.0, "{name}: positive peak capacitance");
    assert!(
        trace.peak_to_mean() >= 1.0 - 1e-12,
        "{name}: peak/mean >= 1"
    );
    for r in &trace.rows {
        assert!(
            ((r.data_f + r.ballast_f) - peak).abs() <= trace.stage.c * 1e-6,
            "{name} cycle {}: data ({:e}) + ballast ({:e}) != peak ({:e})",
            r.cycle,
            r.data_f,
            r.ballast_f,
            peak
        );
        assert!(r.ballast_f >= 0.0 && r.enable_j >= 0.0);
    }
    let tsv = trace.tsv();
    let lines: Vec<&str> = tsv.lines().collect();
    assert_eq!(lines[0], tank_trace_header(), "{name}: TSV header");
    assert_eq!(lines.len(), trace.rows.len() + 1, "{name}: TSV lines");
}

/// Verify forward & backward lockstep parity with `recant-emu` on a dual-issue
/// staggered 5-thread core AND verify end-store equality with naive execution.
fn assert_staggered_lockstep_and_end_parity(
    name: &str,
    naive_comp: &Compiled,
    sched_comp: &Compiled,
    stores: &[Vec<u32>],
    offsets: &[u64],
) {
    let t = timing();
    let naive_ms = load_all(naive_comp, stores);
    let sched_ms = load_all(sched_comp, stores);

    // 1. Forward + backward lockstep against recant-emu on staggered dual-issue core.
    let core_sched = Core::new(t, UnFetch::Carried, sched_ms.clone())
        .with_dual_issue()
        .with_launch_offsets(offsets);
    let lock = there_and_back_on(core_sched, LIMIT)
        .unwrap_or_else(|e| panic!("{name}: staggered lockstep failed: {e}"));
    assert_eq!(lock.events.passes, lock.emu_classes, "{name}: passes");
    assert_eq!(lock.events.mem_ticks, 5 * lock.emu_mem, "{name}: mem_ticks");

    // 2. Compare forward end stores between naive and Pass 3 scheduled runs.
    let mut c_naive = Core::new(t, UnFetch::Carried, naive_ms).with_dual_issue();
    let mut c_sched = Core::new(t, UnFetch::Carried, sched_ms)
        .with_dual_issue()
        .with_launch_offsets(offsets);
    c_naive.run(LIMIT, |_, _| {}).expect("naive ok");
    c_sched.run(LIMIT, |_, _| {}).expect("sched ok");
    for idx in 0..stores.len() {
        let end_naive = naive_comp.store(c_naive.outcome(idx).machine());
        let end_sched = sched_comp.store(c_sched.outcome(idx).machine());
        assert_eq!(
            end_naive, end_sched,
            "{name} thread {idx}: forward end store mismatch"
        );
    }
}

struct Workload {
    name: &'static str,
    src: &'static str,
    base: &'static [u32],
    perturb: &'static [usize],
    expect_strict_both: bool,
}

#[test]
fn pass3_barrel_stagger_cuts_peak_and_ballast_capacitance_on_real_5_thread_workloads() {
    let t = timing();
    let cfg = StaggerConfig::default();

    let workloads = [
        Workload {
            name: "chacha_quarter_round.rc",
            src: CHACHA_QR,
            base: &[0x1111_1111, 0x0102_0304, 0x9b8d_6f43, 0x0123_4567],
            perturb: &[0, 1, 2, 3],
            expect_strict_both: false,
        },
        Workload {
            name: "linear_layer.rc",
            src: LINEAR_LAYER,
            base: &[1, 2, 3, 4],
            perturb: &[0, 1, 2, 3],
            expect_strict_both: false,
        },
        Workload {
            name: "dot_product.rc",
            src: DOT_PRODUCT,
            base: &[1, 2, 3, 4, 5, 6, 0, 0],
            perturb: &[0, 1, 2, 3, 4, 5],
            expect_strict_both: true,
        },
        Workload {
            name: "expressions.rc",
            src: EXPRESSIONS,
            base: &[0x1234_5678, 0x9abc_def0, 0, 0, 0, 0, 0, 0],
            perturb: &[0, 1],
            expect_strict_both: true,
        },
        Workload {
            name: "scoped/arx_hash.rc",
            src: ARX_HASH,
            base: &[1, 2, 0, 0],
            perturb: &[0, 1],
            expect_strict_both: true,
        },
    ];

    let mut strict_peak_drops = 0usize;
    let mut strict_ballast_drops = 0usize;

    for Workload {
        name,
        src,
        base,
        perturb,
        expect_strict_both,
    } in workloads
    {
        let (naive_comp, sched_comp) = compile_pair(src);
        let stores = five_stores(base, perturb);
        let naive_ms = load_all(&naive_comp, &stores);
        let sched_ms = load_all(&sched_comp, &stores);

        let cmp = compare_pass3(t, UnFetch::Carried, &naive_ms, &sched_ms, LIMIT, &cfg)
            .unwrap_or_else(|e| panic!("{name}: compare_pass3 failed: {e}"));

        assert_tank_valid(name, &cmp.naive.tank, cmp.naive.events.cycles);
        assert_tank_valid(name, &cmp.scheduled.tank, cmp.scheduled.events.cycles);

        println!(
            "pass3 {name}: pairing {:.3} -> {:.3}, offsets={:?}, active_peak {:.1} -> {:.1} fF, \
             mean_ballast {:.1} -> {:.1} fF, enable {:.3} -> {:.3} pJ ({} cands)",
            cmp.pairing_rate_before(),
            cmp.pairing_rate_after(),
            cmp.scheduled.offsets,
            cmp.naive.tank.active_peak_f() * 1e15,
            cmp.scheduled.tank.active_peak_f() * 1e15,
            cmp.naive.tank.mean_ballast_f() * 1e15,
            cmp.scheduled.tank.mean_ballast_f() * 1e15,
            cmp.naive.tank.enable_j() * 1e12,
            cmp.scheduled.tank.enable_j() * 1e12,
            cmp.candidates_evaluated,
        );

        assert!(
            cmp.pairing_rate_after() + 1e-12 >= cmp.pairing_rate_before(),
            "{name}: pairing regressed: {:.4} -> {:.4}",
            cmp.pairing_rate_before(),
            cmp.pairing_rate_after()
        );
        assert!(
            cmp.peak_reduction_f() >= -1e-24,
            "{name}: peak capacitance regressed: {:e}",
            cmp.peak_reduction_f()
        );
        assert!(
            cmp.ballast_reduction_f() >= -1e-24,
            "{name}: ballast capacitance regressed: {:e}",
            cmp.ballast_reduction_f()
        );
        // Enable-gate switching energy is measured explicitly and must be
        // finite/non-negative (it can trade off modestly upward when staggering
        // cuts peak and mean dummy ballast capacitance across more cycles).
        assert!(
            cmp.naive.tank.enable_j().is_finite()
                && cmp.scheduled.tank.enable_j().is_finite()
                && cmp.scheduled.tank.enable_j() >= 0.0
                && cmp.enable_reduction_j().is_finite(),
            "{name}: invalid enable energy: {:e} -> {:e}",
            cmp.naive.tank.enable_j(),
            cmp.scheduled.tank.enable_j()
        );

        if cmp.peak_reduction_f() > 0.0 {
            strict_peak_drops += 1;
        }
        if cmp.ballast_reduction_f() > 0.0 {
            strict_ballast_drops += 1;
        }
        if expect_strict_both {
            assert!(
                cmp.peak_reduction_f() > 0.0 && cmp.ballast_reduction_f() > 0.0,
                "{name}: expected strictly lower peak & ballast: peak {:e} -> {:e}, ballast {:e} -> {:e}",
                cmp.naive.tank.peak_f(),
                cmp.scheduled.tank.peak_f(),
                cmp.naive.tank.mean_ballast_f(),
                cmp.scheduled.tank.mean_ballast_f(),
            );
        }

        assert_staggered_lockstep_and_end_parity(
            name,
            &naive_comp,
            &sched_comp,
            &stores,
            &cmp.scheduled.offsets,
        );
    }

    assert!(
        strict_peak_drops >= 3 && strict_ballast_drops >= 4,
        "expected >=3 strict peak drops and >=4 strict ballast drops, got {strict_peak_drops}/{strict_ballast_drops}"
    );
}

#[test]
fn pass3_dual_lane_chacha_improves_both_dual_issue_pairing_and_tank_ballast() {
    let t = timing();
    let cfg = StaggerConfig::default();
    let (naive_comp, sched_comp) = compile_pair(DUAL_CHACHA_QR);
    let rfc = vec![
        0x1111_1111,
        0x0102_0304,
        0x9b8d_6f43,
        0x0123_4567,
        0x1111_1111,
        0x0102_0304,
        0x9b8d_6f43,
        0x0123_4567,
    ];
    let stores = five_stores(&rfc, &[0, 4]);
    let naive_ms = load_all(&naive_comp, &stores);
    let sched_ms = load_all(&sched_comp, &stores);

    let cmp = compare_pass3(t, UnFetch::Carried, &naive_ms, &sched_ms, LIMIT, &cfg)
        .expect("compare_pass3 dual chacha");
    assert_tank_valid(
        "dual_chacha_naive",
        &cmp.naive.tank,
        cmp.naive.events.cycles,
    );
    assert_tank_valid(
        "dual_chacha_sched",
        &cmp.scheduled.tank,
        cmp.scheduled.events.cycles,
    );

    // Pass 3 DAG scheduling dramatically raises real dual-issue bundle pairing.
    assert!(
        cmp.scheduled.events.bundles > cmp.naive.events.bundles * 5,
        "expected >5x bundles on dual ChaCha: {} -> {}",
        cmp.naive.events.bundles,
        cmp.scheduled.events.bundles
    );
    assert!(
        cmp.pairing_rate_after() > 0.90 && cmp.pairing_rate_before() < 0.15,
        "expected pairing rate jump <0.15 -> >0.90: {:.3} -> {:.3}",
        cmp.pairing_rate_before(),
        cmp.pairing_rate_after()
    );
    // And barrel stagger lowers dummy ballast capacitance without regressing peak.
    let stagger_only = search_stagger(t, UnFetch::Carried, &sched_ms, LIMIT, &cfg)
        .expect("search_stagger dual chacha");
    assert!(
        stagger_only.peak_reduction_f() >= 0.0 && stagger_only.ballast_reduction_f() > 0.0,
        "expected stagger to cut ballast on dual ChaCha: peak {:e} -> {:e}, ballast {:e} -> {:e}",
        stagger_only.baseline.tank.peak_f(),
        stagger_only.best.tank.peak_f(),
        stagger_only.baseline.tank.mean_ballast_f(),
        stagger_only.best.tank.mean_ballast_f(),
    );
    assert_eq!(stagger_only.pairing_rate_delta().abs(), 0.0);
    println!(
        "pass3 dual_chacha_qr: pairing {:.3} -> {:.3}, bundles {} -> {}, offsets={:?}, \
         stagger mean_ballast {:.1} -> {:.1} fF",
        cmp.pairing_rate_before(),
        cmp.pairing_rate_after(),
        cmp.naive.events.bundles,
        cmp.scheduled.events.bundles,
        cmp.scheduled.offsets,
        stagger_only.baseline.tank.mean_ballast_f() * 1e15,
        stagger_only.best.tank.mean_ballast_f() * 1e15,
    );

    assert_staggered_lockstep_and_end_parity(
        "dual_chacha_qr",
        &naive_comp,
        &sched_comp,
        &stores,
        &cmp.scheduled.offsets,
    );
}

#[test]
fn heterogeneous_5_thread_barrel_mix_staggers_cleanly_in_lockstep() {
    let t = timing();
    let cfg = StaggerConfig::default();

    let (c_chacha_n, c_chacha_s) = compile_pair(CHACHA_QR);
    let (c_lin_n, c_lin_s) = compile_pair(LINEAR_LAYER);
    let (c_dot_n, c_dot_s) = compile_pair(DOT_PRODUCT);
    let (c_expr_n, c_expr_s) = compile_pair(EXPRESSIONS);
    let (c_arx_n, c_arx_s) = compile_pair(ARX_HASH);

    let s_chacha = [0x1111_1111, 0x0102_0304, 0x9b8d_6f43, 0x0123_4567];
    let s_lin = [1, 2, 3, 4];
    let s_dot = [1, 2, 3, 4, 5, 6, 0, 0];
    let s_expr = [0x1234_5678, 0x9abc_def0, 0, 0, 0, 0, 0, 0];
    let s_arx = [1, 2, 0, 0];

    let naive_ms = vec![
        c_chacha_n.load(&s_chacha, Dir::Forward),
        c_lin_n.load(&s_lin, Dir::Forward),
        c_dot_n.load(&s_dot, Dir::Forward),
        c_expr_n.load(&s_expr, Dir::Forward),
        c_arx_n.load(&s_arx, Dir::Forward),
    ];
    let sched_ms = vec![
        c_chacha_s.load(&s_chacha, Dir::Forward),
        c_lin_s.load(&s_lin, Dir::Forward),
        c_dot_s.load(&s_dot, Dir::Forward),
        c_expr_s.load(&s_expr, Dir::Forward),
        c_arx_s.load(&s_arx, Dir::Forward),
    ];

    let cmp = compare_pass3(t, UnFetch::Carried, &naive_ms, &sched_ms, LIMIT, &cfg)
        .expect("heterogeneous compare_pass3");
    assert_tank_valid("hetero_naive", &cmp.naive.tank, cmp.naive.events.cycles);
    assert_tank_valid(
        "hetero_sched",
        &cmp.scheduled.tank,
        cmp.scheduled.events.cycles,
    );
    assert!(
        cmp.peak_reduction_f() > 0.0 && cmp.ballast_reduction_f() > 0.0,
        "heterogeneous mix expected strict peak & ballast drops: peak {:e}, ballast {:e}",
        cmp.peak_reduction_f(),
        cmp.ballast_reduction_f()
    );
    println!(
        "pass3 heterogeneous_5_thread: pairing {:.3} -> {:.3}, offsets={:?}, \
         active_peak {:.1} -> {:.1} fF, mean_ballast {:.1} -> {:.1} fF",
        cmp.pairing_rate_before(),
        cmp.pairing_rate_after(),
        cmp.scheduled.offsets,
        cmp.naive.tank.active_peak_f() * 1e15,
        cmp.scheduled.tank.active_peak_f() * 1e15,
        cmp.naive.tank.mean_ballast_f() * 1e15,
        cmp.scheduled.tank.mean_ballast_f() * 1e15,
    );
    assert!(
        cmp.pairing_rate_after() + 1e-12 >= cmp.pairing_rate_before(),
        "heterogeneous pairing regressed: {:.3} -> {:.3}",
        cmp.pairing_rate_before(),
        cmp.pairing_rate_after()
    );

    // Full forward + backward lockstep parity with recant-emu across all 5 heterogeneous threads.
    let core_sched = Core::new(t, UnFetch::Carried, sched_ms)
        .with_dual_issue()
        .with_launch_offsets(&cmp.scheduled.offsets);
    let lock = there_and_back_on(core_sched, LIMIT).expect("heterogeneous lockstep");
    assert_eq!(lock.events.passes, lock.emu_classes);
    assert_eq!(lock.events.mem_ticks, 5 * lock.emu_mem);
}

/// 5 barrel-thread start stores from the returning run vectors of `src`
/// (variables then data memory), cycled.
fn stdlib_stores(name: &str, src: &str) -> Vec<Vec<u32>> {
    let starts: Vec<Vec<u32>> = recant_syntax::runs::runs(src)
        .unwrap_or_else(|e| panic!("{name}: {e}"))
        .into_iter()
        .filter(|r| matches!(r.want, recant_syntax::runs::Outcome::Ok(_)))
        .map(|r| r.start)
        .collect();
    assert!(!starts.is_empty(), "{name}: run vectors");
    (0..5).map(|k| starts[k % starts.len()].clone()).collect()
}

/// `(name, source, data-memory words, procedure-heavy, blocks Pass 3 changes)`
/// of every #44 stdlib kernel plus the multi-call fixture. Slice 3 (#920)
/// changes the assertion-diamond chains of `crc32_byte`, `pid_struct`, and
/// `fir_array`.
const SLICE2_KERNELS: [(&str, &str, u32, bool, usize); 6] = [
    ("crc32_byte", CRC32_BYTE, 4, true, 4),
    ("siphash_round", SIPHASH_ROUND, 0, true, 1),
    ("pid_struct", PID_STRUCT, 161, true, 19),
    ("fir_array", FIR_ARRAY, 8, false, 9),
    ("popcount", POPCOUNT, 0, false, 0),
    ("multi_call_arx", MULTI_CALL_ARX, 0, true, 1),
];

/// One kernel measured four ways on the 5-thread dual-issue core.
struct Slice2Run {
    naive_comp: Compiled,
    sched_comp: Compiled,
    stores: Vec<Vec<u32>>,
    /// Naive and Pass 3 programs, both unstaggered (Pass 3 alone).
    naive_flat: StaggerRun,
    sched_flat: StaggerRun,
    /// Naive programs at their own best launch stagger.
    naive_best: StaggerRun,
    /// Pass 3 programs at their best stagger vs naive unstaggered.
    combined: Pass3Comparison,
}

fn measure_slice2(name: &str, src: &str, msize: u32, changed: usize) -> Slice2Run {
    let t = timing();
    let cfg = StaggerConfig::default();
    let (naive_comp, sched_comp, blocks_changed) = compile_pair_mem(src, msize);
    assert_eq!(blocks_changed, changed, "{name}: blocks Pass 3 changes");
    let stores = stdlib_stores(name, src);
    let naive_ms = load_all(&naive_comp, &stores);
    let sched_ms = load_all(&sched_comp, &stores);
    let zeros = vec![0u64; stores.len()];
    let flat = |ms: &[Machine]| {
        run_staggered(t, UnFetch::Carried, ms, &zeros, LIMIT, &cfg)
            .unwrap_or_else(|e| panic!("{name}: {e}"))
    };
    let (naive_flat, sched_flat) = (flat(&naive_ms), flat(&sched_ms));
    let naive_best = search_stagger(t, UnFetch::Carried, &naive_ms, LIMIT, &cfg)
        .unwrap_or_else(|e| panic!("{name}: {e}"))
        .best;
    let combined = compare_pass3(t, UnFetch::Carried, &naive_ms, &sched_ms, LIMIT, &cfg)
        .unwrap_or_else(|e| panic!("{name}: compare_pass3 failed: {e}"));
    for (what, r) in [
        ("naive", &naive_flat),
        ("sched", &sched_flat),
        ("naive+stagger", &naive_best),
        ("sched+stagger", &combined.scheduled),
    ] {
        assert_tank_valid(&format!("{name} {what}"), &r.tank, r.events.cycles);
    }
    Slice2Run {
        naive_comp,
        sched_comp,
        stores,
        naive_flat,
        sched_flat,
        naive_best,
        combined,
    }
}

/// Issue groups: single issues plus dual-issue bundles.
fn issues(r: &StaggerRun) -> u64 {
    r.events.retired - r.events.bundles
}

fn row(r: &StaggerRun) -> String {
    format!(
        "bundles {}, issues {}, cycles {}, peak {:.1} fF, ballast {:.1} fF, enable {:.3} pJ",
        r.events.bundles,
        issues(r),
        r.events.cycles,
        r.tank.peak_f() * 1e15,
        r.tank.mean_ballast_f() * 1e15,
        r.tank.enable_j() * 1e12,
    )
}

/// The same program and offsets give the same run.
fn same_run(a: &StaggerRun, b: &StaggerRun) -> bool {
    a.events.bundles == b.events.bundles
        && a.events.cycles == b.events.cycles
        && a.tank.peak_stages() == b.tank.peak_stages()
        && (a.tank.mean_ballast_f() - b.tank.mean_ballast_f()).abs() <= 1e-24
}

/// (a) Pass 3 alone, both unstaggered, and (b) both at their own best
/// launch stagger, on every #44 stdlib kernel and the multi-call fixture
/// (`UNCALIBRATED` / `[I]`). Only blocks Pass 3 changes can move a number in
/// either comparison; kernels with 0 changed blocks must measure identically.
#[test]
fn pass3_slice2_alone_unstaggered_and_both_best_staggered_on_stdlib_and_multi_call_kernels() {
    for (name, src, msize, _, changed) in SLICE2_KERNELS {
        let m = measure_slice2(name, src, msize, changed);
        println!(
            "pass3-s2 (a) Pass 3 alone, unstaggered (UNCALIBRATED [I]) {name} [{changed} changed blocks]:\n  \
             naive: {}\n  pass3: {}",
            row(&m.naive_flat),
            row(&m.sched_flat)
        );
        println!(
            "pass3-s2 (b) both at best stagger (UNCALIBRATED [I]) {name}:\n  \
             naive+stagger {:?}: {}\n  pass3+stagger {:?}: {}",
            m.naive_best.offsets,
            row(&m.naive_best),
            m.combined.scheduled.offsets,
            row(&m.combined.scheduled)
        );
        let (n, p) = (&m.naive_flat, &m.sched_flat);
        // (a) Pass 3 alone never loses dual issue or cycles, never raises
        // peak tank load, and raises mean ballast only to gain bundles
        // (pairs rank first in the schedule score).
        assert!(
            p.events.bundles >= n.events.bundles && p.events.cycles <= n.events.cycles,
            "{name}: bundles or cycles regressed"
        );
        assert!(
            p.tank.peak_f() <= n.tank.peak_f() + 1e-24,
            "{name}: Pass 3 alone raised peak"
        );
        assert!(
            p.events.bundles > n.events.bundles
                || p.tank.mean_ballast_f() <= n.tank.mean_ballast_f() + 1e-24,
            "{name}: Pass 3 alone raised ballast without gaining bundles"
        );
        if changed == 0 {
            assert!(
                same_run(n, p),
                "{name}: unchanged program measured differently"
            );
            assert!(
                same_run(&m.naive_best, &m.combined.scheduled),
                "{name}: unchanged program staggered differently"
            );
        }
        match name {
            // `sip_round`: equal pairs, lower slot-load variance.
            "siphash_round" => {
                assert_eq!(p.events.bundles, n.events.bundles);
                assert!(
                    p.tank.mean_ballast_f() < n.tank.mean_ballast_f(),
                    "{name}: expected strictly lower unstaggered ballast"
                );
            }
            // Updates interleaved with the guards' entry tests and clear ops.
            "pid_struct" | "fir_array" => {
                assert!(p.events.bundles > n.events.bundles, "{name}: more bundles");
                assert!(issues(p) < issues(n), "{name}: fewer issue groups");
                assert!(p.events.cycles < n.events.cycles, "{name}: fewer cycles");
            }
            // Updates interleaved with the calls' link fix-ups.
            "multi_call_arx" => {
                assert!(p.events.bundles > n.events.bundles, "{name}: more bundles");
                assert!(issues(p) < issues(n), "{name}: fewer issue groups");
                assert!(p.events.cycles < n.events.cycles, "{name}: fewer cycles");
                assert!(
                    p.tank.mean_ballast_f() < n.tank.mean_ballast_f(),
                    "{name}: expected strictly lower unstaggered ballast"
                );
            }
            _ => {}
        }
        assert_staggered_lockstep_and_end_parity(
            name,
            &m.naive_comp,
            &m.sched_comp,
            &m.stores,
            &vec![0; m.stores.len()],
        );
        assert_staggered_lockstep_and_end_parity(
            name,
            &m.naive_comp,
            &m.sched_comp,
            &m.stores,
            &m.combined.scheduled.offsets,
        );
    }
}

/// (c) Pass 3 plus the launch-stagger search (`compare_pass3`) against naive
/// unstaggered execution (`UNCALIBRATED` / `[I]`). On a kernel where Pass 3
/// changes no block (`popcount`), the whole tank-load drop comes from the
/// launch-stagger search, not from scheduling: (a) and (b) above isolate the
/// schedule's share.
#[test]
fn pass3_plus_launch_stagger_search_cuts_tank_load_vs_naive_unstaggered() {
    for (name, src, msize, heavy, changed) in SLICE2_KERNELS {
        let m = measure_slice2(name, src, msize, changed);
        let cmp = &m.combined;
        let source = if changed == 0 {
            "launch-stagger search only (0 changed blocks)"
        } else {
            "Pass 3 schedule + launch-stagger search"
        };
        println!(
            "pass3-s2 (c) {source} vs naive unstaggered (UNCALIBRATED [I]) {name}:\n  \
             naive: {}\n  pass3+stagger {:?}: {}",
            row(&cmp.naive),
            cmp.scheduled.offsets,
            row(&cmp.scheduled)
        );
        assert!(
            cmp.scheduled.events.bundles >= cmp.naive.events.bundles,
            "{name}: dual-issue bundles regressed"
        );
        assert!(
            cmp.peak_reduction_f() >= -1e-24 && cmp.ballast_reduction_f() >= -1e-24,
            "{name}: peak {:e} or ballast {:e} regressed",
            cmp.peak_reduction_f(),
            cmp.ballast_reduction_f()
        );
        if heavy {
            assert!(
                cmp.peak_reduction_f() > 0.0 || cmp.ballast_reduction_f() > 0.0,
                "{name}: expected strictly lower peak tank load or dummy ballast"
            );
        }
    }
}

/// The four #44 stdlib kernels Pass 3 slice 2 left unchanged (#915), which
/// slice 3 (#920) schedules across their assertion-only diamonds.
const SLICE3_KERNELS: [&str; 4] = ["crc32_byte", "pid_struct", "fir_array", "popcount"];

/// Pass 3 slice 3 (#920), `UNCALIBRATED` / `[I]`: (a) Pass 3 alone, both
/// unstaggered, and (b) both at their own best launch stagger, summed over
/// the four kernels slice 2 left unchanged. At least three change blocks;
/// `popcount` cannot (its loop body's two updates conflict and its guards
/// sit alone). Totals gain bundles and lose cycles in (a) and (b).
#[test]
fn pass3_slice3_schedules_across_assertion_guards_alone_and_best_staggered() {
    let (mut flat, mut best) = ([0u64; 4], [0u64; 4]);
    let mut changed_kernels = 0usize;
    for (name, src, msize, _, changed) in SLICE2_KERNELS {
        if !SLICE3_KERNELS.contains(&name) {
            continue;
        }
        let m = measure_slice2(name, src, msize, changed);
        changed_kernels += usize::from(changed > 0);
        for (acc, (n, p)) in [
            (&mut flat, (&m.naive_flat, &m.sched_flat)),
            (&mut best, (&m.naive_best, &m.combined.scheduled)),
        ] {
            acc[0] += n.events.bundles;
            acc[1] += p.events.bundles;
            acc[2] += n.events.cycles;
            acc[3] += p.events.cycles;
        }
        println!(
            "pass3-s3 {name} [{changed} changed blocks] (UNCALIBRATED [I]):\n  \
             (a) unstaggered naive: {}\n  (a) unstaggered pass3: {}\n  \
             (b) best-stagger naive {:?}: {}\n  (b) best-stagger pass3 {:?}: {}",
            row(&m.naive_flat),
            row(&m.sched_flat),
            m.naive_best.offsets,
            row(&m.naive_best),
            m.combined.scheduled.offsets,
            row(&m.combined.scheduled)
        );
    }
    println!(
        "pass3-s3 totals (UNCALIBRATED [I]): (a) unstaggered bundles {} -> {}, cycles {} -> {}; \
         (b) best-stagger bundles {} -> {}, cycles {} -> {}",
        flat[0], flat[1], flat[2], flat[3], best[0], best[1], best[2], best[3]
    );
    assert!(
        changed_kernels >= 3,
        "{changed_kernels} of 4 kernels changed"
    );
    for (what, t) in [("(a) unstaggered", flat), ("(b) best-stagger", best)] {
        assert!(t[1] > t[0], "{what}: bundles {} -> {}", t[0], t[1]);
        assert!(t[3] < t[2], "{what}: cycles {} -> {}", t[2], t[3]);
    }
}

/// #941: on `signed_pid_loop.rc` (161 data words, 3 run lines), Pass 3 once
/// raised the unstaggered peak from 9313.2 fF to 9348.4 fF: one issue group
/// `SUB r17, r11 | SWAP r13, r5` (4 operand reads, `+34` stages on the ID
/// read phase) reached ID while two `MAC | ROTL` bundles were in EX. Pass 3
/// alone now keeps the unstaggered peak and the active peak, gains bundles
/// and cycles, and at its best stagger cuts the peak below naive.
#[test]
fn pass3_keeps_unstaggered_peak_and_staggered_cuts_it_on_signed_closed_loop_pid() {
    let name = "signed_pid_loop";
    let m = measure_slice2(name, SIGNED_PID_LOOP, 161, 19);
    let (n, p, best) = (&m.naive_flat, &m.sched_flat, &m.combined.scheduled);
    println!(
        "pass3 #941 {name} (UNCALIBRATED [I]):\n  naive: {}\n  pass3: {}\n  \
         pass3+stagger {:?}: {}",
        row(n),
        row(p),
        best.offsets,
        row(best)
    );
    assert!(
        p.tank.peak_f() <= n.tank.peak_f() + 1e-24,
        "{name}: Pass 3 alone raised peak {:e} -> {:e}",
        n.tank.peak_f(),
        p.tank.peak_f()
    );
    assert!(
        p.tank.active_peak_f() <= n.tank.active_peak_f() + 1e-24,
        "{name}: Pass 3 alone raised the active peak"
    );
    assert!(p.events.bundles > n.events.bundles && p.events.cycles < n.events.cycles);
    assert!(
        best.tank.peak_f() < n.tank.peak_f(),
        "{name}: staggered peak {:e} not below naive {:e}",
        best.tank.peak_f(),
        n.tank.peak_f()
    );
    for offsets in [vec![0; m.stores.len()], best.offsets.clone()] {
        assert_staggered_lockstep_and_end_parity(
            name,
            &m.naive_comp,
            &m.sched_comp,
            &m.stores,
            &offsets,
        );
    }
}
