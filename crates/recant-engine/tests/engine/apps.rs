//! App A (#42, orbital) and App B (#43, 3D stack) on the report's real
//! kernels (`cases::all`), the committed tables and `recant-sim`'s
//! physics: the winners of the 10 MHz Clocked ledger (ChaCha20, the Q15
//! FIR and FFT, the INT8 GEMM tile against `qgemm`) need less radiator
//! and stack taller than Baseline A, CRC-32 needs more radiator and loses
//! stacked throughput in Clocked mode, the kernel without a Baseline A
//! row reports none, and every
//! figure carries its own set's label (CALIBRATED at 10 MHz, UNCALIBRATED
//! at 1 MHz). App 1 (#45,
//! `grid_phasor_monitor`): one grid cycle (Q15 FFT + harmonic detector +
//! ChaCha20 + CRC-32) is the exact sum of its runs' ledgers, costs less
//! than Baseline A's three-stage sum (no detector row) at every operating
//! point, falls with η and gating, and a burst
//! tank (the #18 reference bank on the real tank traces) costs less than
//! a continuous one. App 3 (#48, `infra_vibration_anomaly`): the FIR,
//! every qcnn GEMM tile and both 2 × 2 max poolings on the array, each
//! bit-exact and reversible, priced against both Baseline A `fir + qcnn`
//! sums on the same bank physics.

use recant_engine::apps_grid::{self, BASELINED, GRID_HZ, GRID_KERNELS, GridRow, GridRuns};
use recant_engine::apps_grid_harmonic::{self as det, HARMONIC_DETECTOR, Verdict};
use recant_engine::apps_orbital::{self, OrbitalRow};
use recant_engine::apps_stack3d::{self, STACK_THERMAL_LIMIT_W_PER_CM2, StackRow};
use recant_engine::apps_tank::{STARTUP_TAUS, TankProfile};
use recant_engine::apps_vib::{
    self, BASELINE_SUMS, INFERENCE_HZ, Inference, KERNELS, NOT_PRICED, VibRow,
};
use recant_engine::cases;
use recant_engine::cases_baseline::{FIR_TAPS, SIGNAL};
use recant_engine::kernels::fir;
use recant_engine::ledger::{Ledger, Mode, Shape};
use recant_engine::prices::{Prices, Tables};
use recant_engine::{baseline, tank_trace};
use recant_sim::stack_3d::MAX_STACK_TIERS;
use recant_spice::bank::{self, Design, Load, QModel};
use recant_spice::bank_lock_ballast::{BALLAST, Ballast};
use recant_spice::tank_schema::PHASES;
use recant_workloads::fir as golden_fir;
use recant_workloads::qcnn::{self, Cnn, ConvPath};

struct Apps {
    prices: Vec<Prices>,
    orbital: Vec<OrbitalRow>,
    stack: Vec<StackRow>,
}

fn apps() -> Apps {
    let t = Tables::committed().expect("tables");
    let prices = Prices::all(&t).expect("prices");
    let cs = cases::all().expect("cases");
    assert!(cs.iter().all(|c| c.matches_golden));
    Apps {
        orbital: apps_orbital::rows(&t, &cs, &prices).expect("App A"),
        stack: apps_stack3d::rows(&cs, &prices).expect("App B"),
        prices,
    }
}

const WINNERS: [&str; 4] = ["ChaCha20", "Q15 FIR", "Q15 FFT", "INT8 GEMM tile"];
const NO_BASELINE: [&str; 1] = ["ChaCha20 quarter round"];

fn ten_clocked<T>(rows: &[T], set: impl Fn(&T) -> (&str, Mode)) -> Vec<&T> {
    rows.iter()
        .filter(|r| set(r) == ("stage2-10MHz", Mode::Clocked))
        .collect()
}

#[test]
fn orbital_covers_every_kernel_pick_and_mode() {
    let a = apps();
    let names: Vec<&str> = cases::all()
        .expect("cases")
        .iter()
        .map(|c| c.name)
        .collect();
    for p in &a.prices {
        for mode in Mode::ALL {
            for n in &names {
                let k = a
                    .orbital
                    .iter()
                    .filter(|r| r.set == p.name && r.mode == mode && r.kernel == *n)
                    .count();
                // CRC-32 has two Baseline A rows (`crc32`, `crc32_table`).
                assert_eq!(k, if *n == "CRC-32" { 2 } else { 1 }, "{n} {mode:?}");
            }
        }
    }
    for r in &a.orbital {
        assert!(r.energy_j.0 > 0.0 && r.energy_j.0 <= r.energy_j.1, "{r:?}");
        assert!(r.radiator_cm2.0 <= r.radiator_cm2.1);
        assert!(r.radiator_g.0 > 0.0 && r.leo_upsets_per_day > 0.0);
        // Compute per radiator area times energy is the radiator flux.
        let f = r.runs_per_s_per_m2.0 * r.energy_j.0;
        assert!((f / (r.runs_per_s_per_m2.1 * r.energy_j.1) - 1.0).abs() < 1e-12);
        if let Some(b) = &r.baseline {
            // Matched-throughput radiator over Baseline A's is E / E_A.
            let m = b.matched_radiator_cm2.0 / b.radiator_cm2;
            assert!((m / b.area_ratio.0 - 1.0).abs() < 1e-9, "{r:?}");
            assert!(b.area_ratio.0 <= b.area_ratio.1);
        }
    }
}

#[test]
fn orbital_winners_need_less_radiator_and_crc32_more() {
    let a = apps();
    let rows = ten_clocked(&a.orbital, |r| (r.set.as_str(), r.mode));
    for r in &rows {
        match r.baseline.as_ref() {
            Some(b) if WINNERS.contains(&r.kernel) => {
                assert!(b.area_ratio.1 < 1.0, "{} {:?}", r.kernel, b.area_ratio);
                assert!(b.matched_radiator_cm2.1 < b.radiator_cm2);
            }
            Some(b) if r.kernel == "CRC-32" => {
                assert!(b.area_ratio.0 > 1.0, "{} {:?}", b.workload, b.area_ratio);
                assert!(b.matched_radiator_cm2.0 > b.radiator_cm2);
            }
            Some(b) => panic!("{} has Baseline A row {}", r.kernel, b.workload),
            None => assert!(NO_BASELINE.contains(&r.kernel), "{}", r.kernel),
        }
    }
    assert!(
        rows.iter()
            .any(|r| r.kernel == "ChaCha20 quarter round" && r.baseline.is_none())
    );
}

#[test]
fn stack_tiers_are_sustainable_and_winners_stack_taller() {
    let a = apps();
    for r in &a.stack {
        assert!(r.max_tiers.1 <= r.max_tiers.0 && r.max_tiers.0 <= MAX_STACK_TIERS);
        assert!(r.tier_load_f > 0.0 && r.eta_3d > 0.0 && r.eta_3d <= r.eta);
        // The stack at its own eta_3d stays under the thermal limit.
        let w = r.w_per_cm2_per_tier.1 * f64::from(r.max_tiers.1);
        assert!(w <= STACK_THERMAL_LIMIT_W_PER_CM2 * (1.0 + 1e-12), "{r:?}");
        if let Some(b) = &r.baseline {
            let wb = b.w_per_cm2_per_tier;
            assert!(f64::from(b.max_tiers) * wb <= STACK_THERMAL_LIMIT_W_PER_CM2);
            assert!(f64::from(b.max_tiers + 1) * wb > STACK_THERMAL_LIMIT_W_PER_CM2);
        }
    }
    let rows = ten_clocked(&a.stack, |r| (r.set.as_str(), r.mode));
    for r in rows.iter().filter(|r| WINNERS.contains(&r.kernel)) {
        let b = r.baseline.as_ref().expect("a winner has Baseline A");
        assert!(
            r.max_tiers.1 > b.max_tiers,
            "{} {}",
            r.kernel,
            r.interconnect
        );
        assert!(r.w_per_cm2_per_tier.1 < b.w_per_cm2_per_tier);
    }
    for r in rows.iter().filter(|r| r.kernel == "CRC-32") {
        let b = r.baseline.as_ref().expect("CRC-32 has Baseline A");
        assert!(
            b.throughput_ratio.0 < 1.0 && b.throughput_ratio.1 < 1.0,
            "{} {} {:?}",
            b.workload,
            r.interconnect,
            b.throughput_ratio
        );
    }
    for r in rows.iter().filter(|r| NO_BASELINE.contains(&r.kernel)) {
        assert!(r.baseline.is_none(), "{}", r.kernel);
    }
}

#[test]
fn stack_derating_reprices_the_ledger() {
    let a = apps();
    let t = Tables::committed().expect("tables");
    let p = Prices::all(&t).expect("prices").remove(0);
    let cs = cases::all().expect("cases");
    let fft = cs.iter().find(|c| c.name == "Q15 FFT").expect("FFT");
    let (k, sh) = apps_orbital::run_of(fft);
    let r = a
        .stack
        .iter()
        .find(|r| r.kernel == "Q15 FFT" && r.set == p.name && r.mode == Mode::Clocked)
        .expect("row");
    let one = Ledger::of(k, &sh, &p, r.eta, Mode::Clocked).total();
    let top = Ledger::of(k, &sh, &p, r.eta_3d, Mode::Clocked).total();
    assert!(
        top.1 >= one.1,
        "a derated stack costs at least one tier's energy"
    );
    let area = apps_orbital::array_area_cm2(sh.pes).expect("area");
    let w = one.1 / apps_orbital::run_seconds(k, &p) / area;
    assert!((w / r.w_per_cm2_per_tier.1 - 1.0).abs() < 1e-12);
}

#[test]
fn gated_stack_load_includes_clocked_null_regs_below_breakeven() {
    let a = apps();
    let qr = cases::one("chacha20-qr")
        .expect("runs")
        .expect("chacha20-qr");
    let cfg = qr.run.engine.array().config();
    let load_held = tank_trace::rows_with_null_stopped(cfg, Mode::Gated, false)
        .expect("held trace")
        .peak_f();
    let load_stopped = tank_trace::rows_with_null_stopped(cfg, Mode::Gated, true)
        .expect("stopped trace")
        .peak_f();
    assert!(load_held > 5.0 * load_stopped);
    let qr_rows: Vec<_> = a
        .stack
        .iter()
        .filter(|r| r.kernel == "ChaCha20 quarter round" && r.mode == Mode::Gated)
        .collect();
    assert_eq!(qr_rows.len(), 4);
    for r in qr_rows {
        assert!(
            (r.tier_load_f - load_held).abs() < 1e-18,
            "{} {} expected clocked NullZero load {load_held:e}, got {:e}",
            r.set,
            r.interconnect,
            r.tier_load_f
        );
        assert!(
            r.eta_3d < r.eta,
            "{} {} expected derated eta_3d < {}, got {}",
            r.set,
            r.interconnect,
            r.eta,
            r.eta_3d
        );
    }
}

#[test]
fn every_rendered_table_carries_its_set_label() {
    let a = apps();
    let orbital = apps_orbital::markdown(&a.orbital);
    let stack = apps_stack3d::markdown(&a.stack);
    for p in &a.prices {
        let label = p.label();
        assert_eq!(label, crate::want_label(&p.name));
        assert!(
            orbital.contains(&label) && stack.contains(&label),
            "{label}"
        );
    }
    for r in &a.orbital {
        assert_eq!(r.label, crate::want_label(&r.set));
    }
    for r in &a.stack {
        assert_eq!(r.label, crate::want_label(&r.set));
    }
    for md in [&orbital, &stack] {
        assert!(md.contains("| INT8 GEMM tile |") && md.contains("`qgemm`"));
        assert!(md.contains("| ChaCha20 quarter round |") && md.contains("none |"));
    }
    assert!(
        orbital.contains("`assume pe-area`") && orbital.contains("`assume radiator-areal-density`")
    );
    assert!(stack.contains("`assume pe-area`") && stack.contains("`assume stack-thermal-limit`"));
    assert_eq!(orbital, apps_orbital::markdown(&a.orbital), "deterministic");
}

struct Grid {
    prices: Vec<Prices>,
    runs: GridRuns,
    rows: Vec<GridRow>,
    tank: Vec<TankProfile>,
    verdicts: Vec<Verdict>,
}

fn grid() -> Grid {
    let t = Tables::committed().expect("tables");
    let prices = Prices::all(&t).expect("prices");
    let cs = cases::all().expect("cases");
    assert!(cs.iter().all(|c| c.matches_golden));
    Grid {
        rows: apps_grid::rows(&cs, &prices).expect("App 1"),
        tank: apps_grid::tank(&cs, &prices).expect("App 1 tank"),
        runs: GridRuns::of(&cs).expect("App 1 runs"),
        verdicts: det::verdicts().expect("App 1 verdicts"),
        prices,
    }
}

/// The harmonic detector's two runs' cycles.
const DETECTOR_CYCLES: u64 = 574;

fn close(x: f64, want: f64, rel: f64) -> bool {
    (x / want - 1.0).abs() < rel
}

fn grid_row<'a>(g: &'a Grid, set: &str, mode: Mode, eta: f64) -> &'a GridRow {
    g.rows
        .iter()
        .find(|r| r.set == set && r.mode == mode && r.eta == eta)
        .expect("grid row")
}

#[test]
fn grid_cycle_is_the_sum_of_its_runs_ledgers_at_every_operating_point() {
    let g = grid();
    let points: usize = g.prices.iter().map(|p| p.etas().len()).sum();
    assert_eq!(g.rows.len(), points * Mode::ALL.len());
    let runs = g.runs.runs();
    let names: Vec<&str> = runs.iter().map(|r| r.0).collect();
    // The FFT, the detector's power and decision runs, ChaCha20, CRC-32.
    let d = HARMONIC_DETECTOR;
    assert_eq!(names, ["Q15 FFT", d, d, "ChaCha20", "CRC-32"]);
    let cycles: u64 = runs.iter().map(|r| r.1.engine.counters().cycles).sum();
    let detector = g.runs.detector.cycles();
    assert_eq!((cycles - detector, detector), (6297, DETECTOR_CYCLES));
    // Baseline A's committed rows (`baseline_a*.tsv`), summed by hand.
    let a = |n: &str, w: &str| {
        baseline::rows_for(n)
            .expect("Baseline A")
            .into_iter()
            .find(|b| b.workload == w)
            .expect("row")
            .energy
    };
    assert!(
        baseline::rows_for(HARMONIC_DETECTOR)
            .expect("none")
            .is_empty()
    );
    let bitwise = a("Q15 FFT", "fft") + a("ChaCha20", "chacha20") + a("CRC-32", "crc32");
    let table = a("Q15 FFT", "fft") + a("ChaCha20", "chacha20") + a("CRC-32", "crc32_table");
    assert!(close(bitwise, 895.375e-9, 1e-12) && close(table, 843.954e-9, 1e-12));
    for p in &g.prices {
        for mode in Mode::ALL {
            for &eta in p.etas() {
                let r = grid_row(&g, &p.name, mode, eta);
                assert_eq!((r.cycles, r.label.clone()), (cycles, p.label()));
                assert_eq!(r.detector_cycles, detector);
                let mut sum = (0.0, 0.0);
                for (k, (name, e)) in GRID_KERNELS.iter().zip(&r.parts) {
                    let mut want = (0.0, 0.0);
                    for (_, run) in runs.iter().filter(|x| x.0 == *k) {
                        let en = &run.engine;
                        let sh = Shape::of(en.array().config());
                        let l = Ledger::of(en.counters(), &sh, p, eta, mode).total();
                        want = (want.0 + l.0, want.1 + l.1);
                    }
                    assert_eq!((*name, *e), (*k, want));
                    assert!(e.0 > 0.0);
                    sum = (sum.0 + e.0, sum.1 + e.1);
                }
                // total == FFT64 + detector + ChaCha20 + CRC-32, both ends.
                assert_eq!(r.energy_j, sum, "{} {mode:?} {eta}", p.name);
                assert!(r.energy_j.0 > 0.0 && r.energy_j.0 < r.energy_j.1);
                let want = [
                    (vec!["fft", "chacha20", "crc32"], bitwise),
                    (vec!["fft", "chacha20", "crc32_table"], table),
                ];
                assert_eq!(r.baseline.len(), want.len());
                for (b, (w, e)) in r.baseline.iter().zip(want) {
                    assert_eq!(b.workloads, w);
                    assert!(close(b.energy_j, e, 1e-12));
                    assert_eq!(
                        b.ratio,
                        (r.energy_j.0 / b.energy_j, r.energy_j.1 / b.energy_j)
                    );
                }
            }
        }
    }
    assert_eq!(BASELINED.len() + 1, GRID_KERNELS.len());
}

#[test]
fn grid_cycle_energies_and_baseline_a_ratios_are_pinned() {
    let g = grid();
    // The set's middle η, nJ (low, high), UNCALIBRATED.
    let pins = [
        ("stage2-10MHz", Mode::Clocked, 0.977, (268.650, 362.061)),
        ("stage2-10MHz", Mode::Gated, 0.977, (27.592, 30.483)),
        ("stage2-1MHz", Mode::Clocked, 0.9768, (239.410, 297.851)),
        ("stage2-1MHz", Mode::Gated, 0.9768, (24.776, 26.743)),
    ];
    for (set, mode, eta, (lo, hi)) in pins {
        let r = grid_row(&g, set, mode, eta);
        let e = (r.energy_j.0 * 1e9, r.energy_j.1 * 1e9);
        assert!(
            close(e.0, lo, 2e-5) && close(e.1, hi, 2e-5),
            "{set} {mode:?} {e:?}"
        );
    }
    let r = grid_row(&g, "stage2-10MHz", Mode::Clocked, 0.977);
    let (fft, det) = (r.parts[0].1, r.parts[1].1);
    assert!(close(fft.0 * 1e9, 115.459, 2e-5) && close(fft.1 * 1e9, 155.606, 2e-5));
    // The harmonic detector: 574 cycles, about 8 % of the Clocked cycle.
    assert_eq!(r.parts[1].0, HARMONIC_DETECTOR);
    assert!(close(det.0 * 1e9, 22.443, 5e-5) && close(det.1 * 1e9, 30.246, 5e-5));
    let gd = grid_row(&g, "stage2-10MHz", Mode::Gated, 0.977).parts[1].1;
    assert!(close(gd.0 * 1e9, 1.333, 5e-4) && close(gd.1 * 1e9, 1.464, 5e-4));
    // The grid cycle, detector included, costs less than Baseline A's
    // three stages at every operating point; the worst is 10 MHz Clocked
    // at the lowest η against `crc32_table`.
    let worst = g
        .rows
        .iter()
        .flat_map(|r| r.baseline.iter().map(|b| b.ratio.1))
        .fold(0.0, f64::max);
    assert!(close(worst, 0.930981, 1e-5) && worst < 1.0, "{worst}");
    let r = grid_row(&g, "stage2-10MHz", Mode::Gated, 0.977);
    assert!(close(r.baseline[0].ratio.0, 0.0308165, 1e-5));
    assert!(close(r.baseline[1].ratio.1, 0.0361195, 1e-5));
}

#[test]
fn grid_cycle_falls_with_eta_and_with_gating() {
    let g = grid();
    for p in &g.prices {
        for mode in Mode::ALL {
            let rows: Vec<&GridRow> = p
                .etas()
                .iter()
                .map(|&e| grid_row(&g, &p.name, mode, e))
                .collect();
            for w in rows.windows(2) {
                assert!(w[0].eta < w[1].eta);
                assert!(w[1].energy_j.0 < w[0].energy_j.0 && w[1].energy_j.1 < w[0].energy_j.1);
                for (b0, b1) in w[0].baseline.iter().zip(&w[1].baseline) {
                    assert!(b1.ratio.1 < b0.ratio.1, "{} {mode:?}", p.name);
                }
                for (a, b) in w[0].parts.iter().zip(&w[1].parts) {
                    assert!(b.1.1 < a.1.1, "{} {mode:?} {}", p.name, a.0);
                }
            }
        }
        for &eta in p.etas() {
            let c = grid_row(&g, &p.name, Mode::Clocked, eta);
            let gt = grid_row(&g, &p.name, Mode::Gated, eta);
            assert!(gt.energy_j.1 < c.energy_j.0, "{} {eta}", p.name);
        }
    }
}

#[test]
fn grid_burst_beats_continuous_on_the_real_bank_and_tank_trace() {
    let g = grid();
    assert_eq!(g.tank.len(), g.prices.len() * Mode::ALL.len());
    let runs = g.runs.runs();
    for t in &g.tank {
        let p = g.prices.iter().find(|p| p.name == t.set).expect("set");
        let traces: Vec<tank_trace::Trace> = runs
            .iter()
            .map(|r| tank_trace::rows(r.1.engine.array().config(), t.mode).expect("trace"))
            .collect();
        let data: Vec<f64> = traces
            .iter()
            .flat_map(|x| x.rows.iter().map(|r| r.data_f))
            .collect();
        let n = data.len() as f64;
        let peak = traces.iter().map(|x| x.peak_f()).fold(0.0, f64::max);
        assert_eq!((t.busy_cycles, t.peak_f), (data.len() as u64, peak));
        assert!(close(t.mean_f, data.iter().sum::<f64>() / n, 1e-12));
        assert_eq!(t.period_cycles, (p.hz / GRID_HZ) as u64);
        // The #18 reference bank of one rail, rebuilt from the trace.
        let pick = *bank::PICKS.iter().find(|b| b.f == p.hz).expect("pick");
        let stage = traces[0].stage;
        let plan = Ballast::plan(Some(BALLAST), &data, &stage, pick.vdd);
        let ballast = plan.loads.iter().map(|l| l.1).sum::<f64>() / n;
        let load = |c: f64| Load { c, tau: stage.tau };
        let d = Design::new(pick, (load(t.mean_f), load(ballast)), QModel::Equal);
        let steady = d.steady();
        let rails = PHASES as f64;
        let stored = rails * steady.iter().map(|h| h.stored).sum::<f64>();
        assert!(close(t.stored_j, stored, 1e-12));
        assert!(close(t.loss_per_cycle_j, rails * d.loss_per_cycle(), 1e-12));
        let tau = steady.iter().map(|h| d.tau_cycles(h)).fold(0.0, f64::max);
        assert!(close(t.tau_cycles, tau, 1e-12));
        assert!(close(t.startup_cycles, STARTUP_TAUS * tau, 1e-12));
        // The bank's static capacitance (C_REF) and motional branches
        // store far more than the rail load alone at full swing.
        let rail_only = rails * 0.5 * peak * pick.vdd * pick.vdd;
        assert!(t.stored_j > 5.0 * rail_only, "{t:?}");
        let burst = stored + t.startup_cycles * t.loss_per_cycle_j;
        assert!(close(t.burst_j, burst + t.enable_j, 1e-12));
        assert!(close(
            t.breakeven_idle_cycles,
            burst / t.loss_per_cycle_j,
            1e-12
        ));
        let idle = (t.period_cycles - t.busy_cycles) as f64;
        let cont = idle * t.loss_per_cycle_j + t.enable_j;
        assert!(close(t.continuous_j, cont, 1e-12));
        // Every grid period idles past the break-even: burst wins.
        assert!((5000.0..7000.0).contains(&t.breakeven_idle_cycles), "{t:?}");
        assert!(idle > t.breakeven_idle_cycles && t.burst_j < t.continuous_j);
        assert!(t.burst_fits && t.startup_cycles + n <= t.period_cycles as f64);
        assert_eq!(t.ledger_j, grid_row(&g, &t.set, t.mode, t.eta).energy_j);
        match t.mode {
            // Clocked: a flat load, no ballast.
            Mode::Clocked => {
                assert!(close(t.peak_f * 1e12, 39.608, 1e-4) && close(t.mean_f, t.peak_f, 1e-12));
                assert_eq!((t.ballast_bits, t.enable_j), (0, 0.0));
            }
            Mode::Gated => {
                assert!(close(t.peak_f * 1e12, 17.447, 1e-4) && t.mean_f < 0.5 * t.peak_f);
                assert!(t.ballast_bits > 0 && t.enable_j > 0.0);
            }
        }
    }
    let at = |set: &str, mode: Mode| {
        g.tank
            .iter()
            .find(|t| t.set == set && t.mode == mode)
            .expect("profile")
    };
    // Pinned: 10 MHz Clocked (CALIBRATED) and 1 MHz Gated (UNCALIBRATED).
    let ten = at("stage2-10MHz", Mode::Clocked);
    assert!(close(ten.stored_j * 1e12, 524.657, 1e-5));
    assert!(close(ten.loss_per_cycle_j * 1e15, 1423.594, 1e-5));
    assert!(close(ten.tau_cycles, 1015.985, 1e-5));
    assert!(close(ten.breakeven_idle_cycles, 5448.466, 1e-5));
    assert!(close(ten.continuous_j * 1e9, 274.937356, 1e-6));
    assert_eq!(ten.busy_cycles, 6297 + DETECTOR_CYCLES);
    assert!(close(ten.burst_j * 1e9, 7.75641, 1e-5));
    let one = at("stage2-1MHz", Mode::Gated);
    assert!(close(one.stored_j * 1e12, 171.615, 1e-5));
    assert!(close(one.breakeven_idle_cycles, 6393.208, 1e-5));
    assert!(close(one.continuous_j * 1e9, 6.113042, 1e-6));
    assert!(close(one.burst_j * 1e9, 3.042256, 1e-6));
}

#[test]
fn grid_tables_carry_their_set_labels_and_the_harmonic_detector_disclosures() {
    let g = grid();
    let md = apps_grid::markdown(&g.rows, &g.tank, &g.verdicts);
    for p in &g.prices {
        let label = p.label();
        assert_eq!(label, crate::want_label(&p.name));
        assert!(md.contains(&format!("### {} ({label})", p.name)), "{label}");
    }
    assert!(g.rows.iter().all(|r| r.label == crate::want_label(&r.set)));
    assert!(g.tank.iter().all(|t| t.label == crate::want_label(&t.set)));
    assert!(
        md.contains("One grid cycle = Q15 FFT + Harmonic detector + ChaCha20 + CRC-32 once each")
    );
    assert!(md.contains("Baseline A rows of Q15 FFT + ChaCha20 + CRC-32"));
    assert!(md.contains("so every ratio is conservative against the array [I]"));
    assert!(md.contains("harmonics 1..=10 of bin 1 [I]"));
    assert!(md.contains("class V ≤ 1.0 kV [I]"));
    assert!(md.contains(&format!("clean ({DETECTOR_CYCLES} cycles)")));
    assert!(!md.contains("not measured"));
    let mut head = 0;
    let (mut ledger, mut tank, mut verdicts) = (0, 0, 0);
    for line in md.lines().filter(|l| l.starts_with('|')) {
        let cells = line.matches('|').count();
        if ["| Mode |", "| Set |", "| Waveform |"]
            .iter()
            .any(|h| line.starts_with(h))
        {
            head = cells;
        }
        assert_eq!(cells, head, "{line}");
        if line.starts_with("| Clocked |") || line.starts_with("| Gated |") {
            ledger += 1;
        }
        if line.starts_with("| stage2-") {
            assert!(crate::line_has_label(line), "{line}");
            tank += 1;
        }
        if line.ends_with("` |") && line.contains("| `0x") {
            verdicts += 1;
        }
    }
    assert_eq!(ledger, 2 * g.rows.len());
    assert_eq!(tank, g.tank.len());
    assert_eq!(verdicts, g.verdicts.len());
    assert!(md.contains("| 3rd 4 %, 5th 6 %, 7th 4 %, 9th 0.5 % | V ≤ 1.0 kV |"));
    assert!(md.contains("| h3, h5, h7 | yes | `0x00a9` |"));
    assert!(md.contains("LOWER BOUND") && md.contains("UPPER BOUND"));
    // Every assumption of the tank is marked [I] where it is rendered.
    assert!(md.contains("5-τ ring-up [I]"));
    assert!(md.contains(
        "the four stages' runs (the FFT, the detector's two lane runs, ChaCha20, CRC-32) back to back on one tank, configuration load not priced [I]"
    ));
    assert!(md.contains("one grid period at 50 Hz [I]"));
    assert_eq!(
        md,
        apps_grid::markdown(&g.rows, &g.tank, &g.verdicts),
        "deterministic"
    );
}

struct Vib {
    prices: Vec<Prices>,
    inf: Inference,
    rows: Vec<VibRow>,
    tank: Vec<TankProfile>,
}

fn vib() -> Vib {
    let t = Tables::committed().expect("tables");
    let prices = Prices::all(&t).expect("prices");
    let cs = cases::all().expect("cases");
    let inf = Inference::run(&cs).expect("App 3 inference");
    Vib {
        rows: apps_vib::rows(&inf, &prices).expect("App 3"),
        tank: apps_vib::tank(&inf, &prices).expect("App 3 tank"),
        inf,
        prices,
    }
}

fn vib_row<'a>(v: &'a Vib, set: &str, mode: Mode, eta: f64) -> &'a VibRow {
    v.rows
        .iter()
        .find(|r| r.set == set && r.mode == mode && r.eta == eta)
        .expect("vib row")
}

#[test]
fn vib_every_tile_is_bit_exact_with_the_qcnn_trace_and_the_fir_with_its_golden() {
    let v = vib();
    let cnn = Cnn::fixed();
    let x = qcnn::input();
    let tr = cnn.trace(&x, ConvPath::Im2col);
    assert_eq!(tr, cnn.trace(&x, ConvPath::Direct), "both qcnn paths");
    // (layer, tiles, output channels, golden output, tile rows of A).
    let layers = [
        ("conv1", 64, 4, &tr.conv1.data, 4),
        ("conv2", 8, 8, &tr.conv2.data, 4),
        ("fc", 1, 4, &tr.logits, 1),
    ];
    let mut seen = 0;
    for (name, count, n, want, real) in layers {
        let tiles: Vec<_> = v.inf.tiles.iter().filter(|t| t.layer == name).collect();
        assert_eq!(tiles.len(), count, "{name}");
        assert_eq!(
            tiles.len() * real * 4,
            want.len(),
            "{name} covers its output"
        );
        for t in &tiles {
            let (r0, c0) = t.at;
            assert_eq!((r0 % 4, c0 % 4, t.c.len()), (0, 0, 16), "{name}");
            for i in 0..real {
                for j in 0..4 {
                    let g = want[(r0 + i) * n + c0 + j];
                    assert_eq!(t.c[i * 4 + j], g, "{name} ({r0}, {c0}) [{i}][{j}]");
                }
            }
            assert_eq!(t.want, t.c[..real * 4], "{name} ({r0}, {c0})");
        }
        seen += tiles.len();
    }
    assert_eq!(seen, v.inf.tiles.len());
    // (pooling, runs, golden output): one pooled output per PE, 16 a run
    let pools = [("pool1", 16, &tr.pool1.data), ("pool2", 2, &tr.pool2.data)];
    let mut seen = 0;
    for (name, count, want) in pools {
        let runs: Vec<_> = v.inf.pools.iter().filter(|t| t.part == name).collect();
        assert_eq!((runs.len(), runs.len() * 16), (count, want.len()), "{name}");
        for (k, t) in runs.iter().enumerate() {
            let gold: Vec<i32> = want[16 * k..16 * k + 16]
                .iter()
                .map(|&v| v.into())
                .collect();
            assert_eq!(
                (t.at, &t.out, &t.want),
                (16 * k, &gold, &gold),
                "{name} run {k}"
            );
            assert_eq!(t.run.engine.counters().cycles, 68, "{name}: 4 taps a PE");
        }
        seen += runs.len();
    }
    assert_eq!(seen, v.inf.pools.len());
    assert_eq!(v.inf.logits, cnn.forward(&x, ConvPath::Direct));
    let shapes = [&cnn.conv1, &cnn.conv2, &cnn.fc].map(|l| l.filter.shape);
    assert_eq!(shapes, [[4, 3, 3, 1], [8, 3, 3, 4], [4, 1, 1, 32]]);
    assert_eq!(v.inf.weight_bytes, 4 * 9 + 8 * 36 + 4 * 32);
    assert_eq!(v.inf.weight_bytes, 452);
    let (y, run) = fir::run(&FIR_TAPS, &SIGNAL).expect("FIR");
    assert_eq!(y, golden_fir::filter(&FIR_TAPS, &SIGNAL));
    assert_eq!(fir::outputs(&v.inf.fir, FIR_TAPS.len(), SIGNAL.len()), y);
    assert_eq!(run.engine.state(), v.inf.fir.engine.state());
}

#[test]
fn vib_every_run_reverses_to_its_clean_initial_state() {
    let v = vib();
    let runs = v.inf.runs();
    assert_eq!(runs.len(), 1 + 64 + 16 + 8 + 2 + 1);
    let mut order: Vec<&str> = runs.iter().map(|r| r.0).collect();
    order.dedup();
    assert_eq!(order, KERNELS, "the parts in the order they run");
    let fir = &v.inf.fir;
    assert_eq!(fir.engine.state().regs, fir.initial.regs, "FIR registers");
    assert_eq!(
        fir.engine.state().latches,
        fir.initial.latches,
        "FIR latches"
    );
    for (name, run) in runs {
        let mut e = run.engine.clone();
        let fwd = e.state().clone();
        let n = e.counters().cycles;
        assert!(
            n > 0 && e.counters().backward_cycles == 0,
            "{name}: priced forward only"
        );
        assert!(e.state().outputs.iter().any(|o| !o.is_empty()), "{name}");
        assert_eq!(e.run(n, true), Ok(n), "{name}");
        assert_eq!(e.state(), &run.initial, "{name}: initial state restored");
        let k = e.counters();
        assert_eq!((k.backward_cycles, &k.backward), (n, &k.forward), "{name}");
        assert_eq!(e.run(n, false), Ok(n), "{name}: forward again");
        assert_eq!(e.state(), &fwd, "{name}: the same final state");
        assert!(apps_vib::reverses(run), "{name}");
    }
}

#[test]
fn vib_inference_is_the_sum_of_its_runs_ledgers_against_both_baseline_a_sums() {
    let v = vib();
    let points: usize = v.prices.iter().map(|p| p.etas().len()).sum();
    assert_eq!(v.rows.len(), points * Mode::ALL.len());
    let cycles: u64 = v
        .inf
        .runs()
        .iter()
        .map(|r| r.1.engine.counters().cycles)
        .sum();
    // Baseline A's committed rows (`baseline_a.tsv`), summed by hand.
    let a = |w: &'static str| {
        baseline::Baseline::row(recant_energy::BASELINE_A_TSV, w)
            .expect("row")
            .energy
    };
    let sums = [a("fir") + a("qcnn"), a("fir") + a("qcnn_im2col")];
    assert!(close(sums[0], 14506.470e-9, 1e-12) && close(sums[1], 10540.758e-9, 1e-12));
    for p in &v.prices {
        for mode in Mode::ALL {
            for &eta in p.etas() {
                let r = vib_row(&v, &p.name, mode, eta);
                assert_eq!((r.cycles, r.label.clone()), (cycles, p.label()));
                let mut want = KERNELS.map(|k| (k, (0.0, 0.0)));
                for (name, run) in v.inf.runs() {
                    let e = &run.engine;
                    let sh = recant_engine::ledger::Shape::of(e.array().config());
                    let (lo, hi) = Ledger::of(e.counters(), &sh, p, eta, mode).total();
                    let x = want.iter_mut().find(|x| x.0 == name).expect("part");
                    x.1 = (x.1.0 + lo, x.1.1 + hi);
                }
                assert_eq!(r.parts, want.to_vec(), "{} {mode:?} {eta}", p.name);
                let total = r
                    .parts
                    .iter()
                    .fold((0.0, 0.0), |s, x| (s.0 + x.1.0, s.1 + x.1.1));
                assert_eq!(r.energy_j, total);
                assert!(r.energy_j.0 > 0.0 && r.energy_j.0 < r.energy_j.1);
                assert_eq!(r.baseline.len(), BASELINE_SUMS.len());
                for ((b, w), e) in r.baseline.iter().zip(BASELINE_SUMS).zip(sums) {
                    assert_eq!(b.workloads, w);
                    assert!(close(b.energy_j, e, 1e-12));
                    assert_eq!(
                        b.ratio,
                        (r.energy_j.0 / b.energy_j, r.energy_j.1 / b.energy_j)
                    );
                    // A whole inference costs less than either network.
                    assert!(b.ratio.1 < 1.0, "{} {mode:?} {eta} {w:?}", p.name);
                }
                // The im2col network costs Baseline A less: its ratio is higher.
                assert!(r.baseline[1].ratio.1 > r.baseline[0].ratio.1);
            }
        }
    }
    for p in &v.prices {
        for mode in Mode::ALL {
            let es: Vec<_> = p
                .etas()
                .iter()
                .map(|&e| vib_row(&v, &p.name, mode, e).energy_j)
                .collect();
            assert!(es.windows(2).all(|w| w[1].0 < w[0].0 && w[1].1 < w[0].1));
        }
        for &eta in p.etas() {
            let c = vib_row(&v, &p.name, Mode::Clocked, eta);
            let g = vib_row(&v, &p.name, Mode::Gated, eta);
            assert!(g.energy_j.1 < c.energy_j.0, "{} {eta}", p.name);
        }
    }
}

#[test]
fn vib_tank_is_the_real_bank_physics_and_a_burst_beats_ringing_on() {
    let v = vib();
    assert_eq!(v.tank.len(), v.prices.len() * Mode::ALL.len());
    for t in &v.tank {
        let p = v.prices.iter().find(|p| p.name == t.set).expect("set");
        let traces: Vec<tank_trace::Trace> = v
            .inf
            .runs()
            .iter()
            .map(|r| tank_trace::rows(r.1.engine.array().config(), t.mode).expect("trace"))
            .collect();
        let data: Vec<f64> = traces
            .iter()
            .flat_map(|x| x.rows.iter().map(|r| r.data_f))
            .collect();
        let n = data.len() as f64;
        let peak = traces.iter().map(|x| x.peak_f()).fold(0.0, f64::max);
        assert_eq!((t.busy_cycles, t.peak_f), (data.len() as u64, peak));
        assert!(close(t.mean_f, data.iter().sum::<f64>() / n, 1e-12));
        assert_eq!(t.period_cycles, (p.hz / INFERENCE_HZ) as u64);
        let pick = *bank::PICKS.iter().find(|b| b.f == p.hz).expect("pick");
        let stage = traces[0].stage;
        let plan = Ballast::plan(Some(BALLAST), &data, &stage, pick.vdd);
        let ballast = plan.loads.iter().map(|l| l.1).sum::<f64>() / n;
        let load = |c: f64| Load { c, tau: stage.tau };
        let d = Design::new(pick, (load(t.mean_f), load(ballast)), QModel::Equal);
        let steady = d.steady();
        let rails = PHASES as f64;
        let stored = rails * steady.iter().map(|h| h.stored).sum::<f64>();
        assert!(close(t.stored_j, stored, 1e-12));
        assert!(close(t.loss_per_cycle_j, rails * d.loss_per_cycle(), 1e-12));
        let tau = steady.iter().map(|h| d.tau_cycles(h)).fold(0.0, f64::max);
        assert!(close(t.tau_cycles, tau, 1e-12));
        assert!(close(t.startup_cycles, STARTUP_TAUS * tau, 1e-12));
        assert_eq!(t.ballast_bits, plan.bits);
        assert_eq!(t.enable_j, plan.enable.iter().fold(0.0, |a, x| a + x));
        let burst = stored + t.startup_cycles * t.loss_per_cycle_j;
        assert!(close(t.burst_j, burst + t.enable_j, 1e-12));
        assert!(close(
            t.breakeven_idle_cycles,
            burst / t.loss_per_cycle_j,
            1e-12
        ));
        let idle = (t.period_cycles - t.busy_cycles) as f64;
        assert!(close(
            t.continuous_j,
            idle * t.loss_per_cycle_j + t.enable_j,
            1e-12
        ));
        // An inference a second idles far past the break-even.
        assert!(idle > 10.0 * t.breakeven_idle_cycles && t.burst_j < t.continuous_j);
        assert!(t.burst_fits);
        let mid = vib_row(&v, &t.set, t.mode, t.eta);
        assert_eq!(t.ledger_j, mid.energy_j);
        assert_eq!(t.eta, apps_orbital::mid_eta(p));
        match t.mode {
            Mode::Clocked => assert_eq!((t.ballast_bits, t.enable_j), (0, 0.0)),
            Mode::Gated => assert!(t.ballast_bits > 0 && t.enable_j > 0.0),
        }
    }
}

#[test]
fn vib_tables_carry_their_set_labels_and_mark_what_is_not_priced() {
    let v = vib();
    let md = apps_vib::markdown(&v.inf, &v.rows, &v.tank);
    for p in &v.prices {
        let label = p.label();
        assert_eq!(label, crate::want_label(&p.name));
        assert!(md.contains(&format!("### {} ({label})", p.name)), "{label}");
    }
    assert!(v.rows.iter().all(|r| r.label == crate::want_label(&r.set)));
    assert!(v.tank.iter().all(|t| t.label == crate::want_label(&t.set)));
    assert!(NOT_PRICED.contains("every pooling run") && NOT_PRICED.contains("flatten"));
    assert!(!NOT_PRICED.contains("max pooling") && !NOT_PRICED.contains("controller-side 2×2"));
    assert!(NOT_PRICED.starts_with("the configuration load of each run"));
    assert!(NOT_PRICED.contains("controller-side im2col (every tile's A matrix"));
    assert!(NOT_PRICED.contains("Tier-2") && NOT_PRICED.matches("not priced [I]").count() == 4);
    assert!(md.contains(&format!("Not priced: {NOT_PRICED} (452 weight bytes)")));
    assert!(md.contains("Q15 FIR + 73 qcnn GEMM tiles (conv1, conv2, fc) + 18 max-pooling runs"));
    assert!(md.contains("| pool1 (nJ) |") && md.contains("| pool2 (nJ) |"));
    let mut head = 0;
    let (mut ledger, mut tank) = (0, 0);
    for line in md.lines().filter(|l| l.starts_with('|')) {
        let cells = line.matches('|').count();
        if line.starts_with("| Mode |") || line.starts_with("| Set |") {
            head = cells;
        }
        assert_eq!(cells, head, "{line}");
        if line.starts_with("| Clocked |") || line.starts_with("| Gated |") {
            assert!(line.contains("`fir + qcnn"), "{line}");
            ledger += 1;
        }
        if line.starts_with("| stage2-") {
            assert!(crate::line_has_label(line), "{line}");
            tank += 1;
        }
    }
    assert_eq!(ledger, 2 * v.rows.len());
    assert_eq!(tank, v.tank.len());
    assert!(md.contains("LOWER BOUND") && md.contains("UPPER BOUND"));
    assert!(md.contains("5-τ ring-up [I]"));
    assert!(md.contains(
        "every tile and every pooling run back to back on one tank, configuration load not priced [I]"
    ));
    assert!(md.contains("one inference at 1 Hz [I]"));
    assert_eq!(
        md,
        apps_vib::markdown(&v.inf, &v.rows, &v.tank),
        "deterministic"
    );
}

#[test]
fn vib_inference_energies_baseline_a_ratios_and_tank_are_pinned() {
    let v = vib();
    assert_eq!(v.inf.cycles(), 18604 + 18 * 68);
    // The set's middle η, nJ (low, high).
    let pins = [
        ("stage2-10MHz", Mode::Clocked, 0.977, (775.256, 1044.818)),
        ("stage2-10MHz", Mode::Gated, 0.977, (179.173, 203.658)),
        ("stage2-1MHz", Mode::Clocked, 0.9768, (690.878, 859.525)),
        ("stage2-1MHz", Mode::Gated, 0.9768, (160.092, 176.325)),
    ];
    for (set, mode, eta, (lo, hi)) in pins {
        let r = vib_row(&v, set, mode, eta);
        let e = (r.energy_j.0 * 1e9, r.energy_j.1 * 1e9);
        assert!(
            close(e.0, lo, 2e-5) && close(e.1, hi, 2e-5),
            "{set} {mode:?} {e:?}"
        );
    }
    let r = vib_row(&v, "stage2-10MHz", Mode::Clocked, 0.977);
    let conv1 = r.parts[1].1;
    assert!(close(conv1.0 * 1e9, 507.975, 2e-5) && close(conv1.1 * 1e9, 684.601, 2e-5));
    let [pool1, pool2] = [2, 4].map(|i| r.parts[i].1);
    assert!(close(pool1.0 * 1e9, 42.540, 2e-5) && close(pool1.1 * 1e9, 57.331, 2e-5));
    assert!(close(pool2.0 * 1e9, 5.317, 2e-4) && close(pool2.1 * 1e9, 7.166, 2e-4));
    assert!(close(r.baseline[0].ratio.1, 0.072024, 1e-4));
    assert!(close(r.baseline[1].ratio.1, 0.099122, 1e-4));
    // The worst: 10 MHz Clocked at the lowest η against `fir + qcnn_im2col`.
    let worst = v
        .rows
        .iter()
        .flat_map(|r| r.baseline.iter().map(|b| b.ratio.1))
        .fold(0.0, f64::max);
    assert!(close(worst, 0.21510, 1e-4) && worst < 1.0, "{worst}");
    let at = |set: &str, mode: Mode| {
        v.tank
            .iter()
            .find(|t| t.set == set && t.mode == mode)
            .expect("profile")
    };
    let ten = at("stage2-10MHz", Mode::Clocked);
    assert_eq!((ten.busy_cycles, ten.period_cycles), (19828, 10_000_000));
    assert!(close(ten.stored_j * 1e12, 524.657, 1e-5));
    assert!(close(ten.continuous_j * 1e9, 14207.717, 1e-5));
    assert!(close(ten.burst_j * 1e9, 7.756, 1e-3));
    let one = at("stage2-1MHz", Mode::Gated);
    assert_eq!(one.ballast_bits, 14);
    assert!(close(one.stored_j * 1e12, 194.554, 1e-5));
    assert!(close(one.continuous_j * 1e9, 509.310, 1e-5));
    assert!(close(one.burst_j * 1e9, 4.0145, 1e-3));
    assert!(close(one.breakeven_idle_cycles, 6355.0, 1e-4));
}
