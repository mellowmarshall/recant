//! Pass 3 slices 2 and 3 (issues #909, #920, #941): stdlib and multi-call
//! kernels scheduled across `call` sites and assertion-only diamonds on the
//! 5-thread dual-issue core, with shared `recant_meter::Once` measurement over
//! `SLICE2_KERNELS`.

use crate::support::timing;

use recant_backend::Compiled;
use recant_core_model::pipeline::UnFetch;
use recant_core_model::sched::{Pass3Comparison, StaggerConfig, StaggerRun, search_stagger};
use recant_core_model::tank::{self, CALIBRATION};
use recant_spice::bank_trace::Stage;
use recant_spice::tank_schema::tank_trace_header;

use super::pass3_stagger::{
    LIMIT, assert_staggered_lockstep_and_end_parity, compile_pair_mem, load_all,
};

const CRC32_BYTE: &str = include_str!("../../../../spec/lang/examples/scoped/crc32_byte.rc");
const SIPHASH_ROUND: &str = include_str!("../../../../spec/lang/examples/scoped/siphash_round.rc");
const PID_STRUCT: &str = include_str!("../../../../spec/lang/examples/scoped/pid_struct.rc");
const FIR_ARRAY: &str = include_str!("../../../../spec/lang/examples/scoped/fir_array.rc");
const POPCOUNT: &str = include_str!("../../../../spec/lang/examples/scoped/popcount.rc");
const MULTI_CALL_ARX: &str = include_str!("../../../recant-opt/tests/fixtures/multi_call_arx.rc");
const SIGNED_PID_LOOP: &str = include_str!("../../../recant-opt/tests/fixtures/signed_pid_loop.rc");

const SLICE2_KERNELS: [(&str, &str, u32, bool, usize); 6] = [
    ("crc32_byte", CRC32_BYTE, 4, true, 8),
    ("siphash_round", SIPHASH_ROUND, 0, true, 7),
    ("pid_struct", PID_STRUCT, 161, true, 6),
    ("fir_array", FIR_ARRAY, 8, false, 2),
    ("popcount", POPCOUNT, 0, false, 0),
    ("multi_call_arx", MULTI_CALL_ARX, 0, true, 1),
];

const SLICE3_KERNELS: [&str; 4] = ["crc32_byte", "pid_struct", "fir_array", "popcount"];

pub(super) fn assert_tank_valid(name: &str, trace: &tank::TankTrace, expected_cycles: u64) {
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

fn stdlib_stores(name: &str, src: &str) -> Vec<Vec<u32>> {
    let starts: Vec<Vec<u32>> = recant_ast::runs::runs(src)
        .unwrap_or_else(|e| panic!("{name}: {e}"))
        .into_iter()
        .filter(|r| matches!(r.want, recant_ast::runs::Outcome::Ok(_)))
        .map(|r| r.start)
        .collect();
    assert!(!starts.is_empty(), "{name}: run vectors");
    (0..5).map(|k| starts[k % starts.len()].clone()).collect()
}

struct Slice2Run {
    naive_comp: Compiled,
    sched_comp: Compiled,
    stores: Vec<Vec<u32>>,
    naive_flat: StaggerRun,
    sched_flat: StaggerRun,
    naive_best: StaggerRun,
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
    let naive_stagger = search_stagger(t, UnFetch::Carried, &naive_ms, LIMIT, &cfg)
        .unwrap_or_else(|e| panic!("{name}: {e}"));
    let sched_stagger = search_stagger(t, UnFetch::Carried, &sched_ms, LIMIT, &cfg)
        .unwrap_or_else(|e| panic!("{name}: {e}"));
    let naive_flat = naive_stagger.baseline;
    let sched_flat = sched_stagger.baseline;
    let naive_best = naive_stagger.best;
    let combined = Pass3Comparison {
        naive: naive_flat.clone(),
        scheduled: sched_stagger.best,
        candidates_evaluated: sched_stagger.candidates_evaluated,
    };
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

fn slice2_runs() -> &'static [Slice2Run] {
    static RUNS: recant_meter::Once<Vec<Slice2Run>> = recant_meter::Once::new();
    RUNS.get_or_init(|| {
        SLICE2_KERNELS
            .iter()
            .map(|&(name, src, msize, _, changed)| measure_slice2(name, src, msize, changed))
            .collect()
    })
}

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

fn same_run(a: &StaggerRun, b: &StaggerRun) -> bool {
    a.events.bundles == b.events.bundles
        && a.events.cycles == b.events.cycles
        && a.tank.peak_stages() == b.tank.peak_stages()
        && (a.tank.mean_ballast_f() - b.tank.mean_ballast_f()).abs() <= 1e-24
}

#[test]
fn pass3_slice2_alone_unstaggered_and_both_best_staggered_on_stdlib_and_multi_call_kernels() {
    for (&(name, _, _, _, changed), m) in SLICE2_KERNELS.iter().zip(slice2_runs()) {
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
            "siphash_round" => {
                assert_eq!(p.events.bundles, n.events.bundles);
                assert!(
                    p.tank.mean_ballast_f() < n.tank.mean_ballast_f(),
                    "{name}: expected strictly lower unstaggered ballast"
                );
            }
            "pid_struct" | "fir_array" => {
                assert!(p.events.bundles > n.events.bundles, "{name}: more bundles");
                assert!(issues(p) < issues(n), "{name}: fewer issue groups");
                assert!(p.events.cycles < n.events.cycles, "{name}: fewer cycles");
            }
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

#[test]
fn pass3_plus_launch_stagger_search_cuts_tank_load_vs_naive_unstaggered() {
    for (&(name, _, _, heavy, changed), m) in SLICE2_KERNELS.iter().zip(slice2_runs()) {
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

#[test]
fn pass3_slice3_schedules_across_assertion_guards_alone_and_best_staggered() {
    let (mut flat, mut best) = ([0u64; 4], [0u64; 4]);
    let mut changed_kernels = 0usize;
    for (&(name, _, _, _, changed), m) in SLICE2_KERNELS.iter().zip(slice2_runs()) {
        if !SLICE3_KERNELS.contains(&name) {
            continue;
        }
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

#[test]
fn pass3_keeps_unstaggered_peak_and_staggered_cuts_it_on_signed_closed_loop_pid() {
    let name = "signed_pid_loop";
    let m = measure_slice2(name, SIGNED_PID_LOOP, 161, 6);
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
