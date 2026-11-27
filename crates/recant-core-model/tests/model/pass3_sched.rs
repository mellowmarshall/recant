//! Pass 3, slice 1 (issues #879, #36, #27): 8-phase barrel-thread tank-load
//! analyzer (`recant_core_model::tank`) and launch-stagger search
//! (`recant_core_model::sched`) combined with Pass 3 R-MIR DAG scheduling
//! (`recant_opt::sched::schedule`) on `Core::with_dual_issue()`.
//!
//! Verifies 0 hardware invariant violations, instruction-by-instruction forward
//! and backward lockstep parity with `recant-emu`, higher-or-equal (and
//! strictly higher on parallel kernels) Invariant-9 dual-issue pairing, and
//! strictly lower peak and dummy ballast capacitance (`UNCALIBRATED` / `[I]`
//! via `recant_spice::bank_lock_ballast::Ballast::plan`) on real 5-thread
//! barrel workloads.

use crate::support::timing;

use recant_backend::Compiled;
use recant_core_model::lockstep::there_and_back_on;
use recant_core_model::pipeline::{Core, UnFetch};
use recant_core_model::sched::{StaggerConfig, compare_pass3, search_stagger};
use recant_core_model::tank::{self, CALIBRATION};
use recant_emu::machine::{Dir, Machine};
use recant_mir::wf;
use recant_opt::sched::schedule;
use recant_spice::bank_trace::Stage;

const LIMIT: u64 = 100_000;

const CHACHA_QR: &str = include_str!("../../../../spec/lang/examples/chacha_quarter_round.rc");
const LINEAR_LAYER: &str = include_str!("../../../../spec/lang/examples/linear_layer.rc");
const DOT_PRODUCT: &str = include_str!("../../../../spec/lang/examples/dot_product.rc");
const EXPRESSIONS: &str = include_str!("../../../../spec/lang/examples/expressions.rc");
const ARX_HASH: &str = include_str!("../../../../spec/lang/examples/scoped/arx_hash.rc");

/// Two independent RFC 8439 ChaCha20 quarter rounds in one straight-line block.
const DUAL_CHACHA_QR: &str = "\
a0 b0 c0 d0 a1 b1 c1 d1

procedure main
  a0 += b0; d0 ^= a0; d0 rotl= 16;
  c0 += d0; b0 ^= c0; b0 rotl= 12;
  a0 += b0; d0 ^= a0; d0 rotl= 8;
  c0 += d0; b0 ^= c0; b0 rotl= 7;
  a1 += b1; d1 ^= a1; d1 rotl= 16;
  c1 += d1; b1 ^= c1; b1 rotl= 12;
  a1 += b1; d1 ^= a1; d1 rotl= 8;
  c1 += d1; b1 ^= c1; b1 rotl= 7
";

/// Compile `src` both unscheduled (naive) and Pass 3 DAG-scheduled.
fn compile_pair(src: &str) -> (Compiled, Compiled) {
    let parsed = recant_syntax::parse(src).expect("parses");
    let orig = recant_mir::lower::lower(&parsed).expect("lowers");
    let (sched_mod, _) = schedule(&orig);
    let ca = wf::check(&orig).expect("orig wf");
    let cb = wf::check(&sched_mod).expect("sched wf");
    let comp_a = recant_backend::compile(&ca).expect("orig compiles");
    let comp_b = recant_backend::compile(&cb).expect("sched compiles");
    (comp_a, comp_b)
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
    assert_eq!(lines[0], tank::header(), "{name}: TSV header");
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
