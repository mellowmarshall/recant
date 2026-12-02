//! The #18 reference bank behind a package in ngspice 45.2 (issue #1094;
//! src/bank_pkg.rs): steady windows over `R_pkg`, `L_pkg` and Q against
//! the phasor steady state, the ceilings on `R_pkg` and three mutants
//! (no package against #1068's steady window, `R_pkg` doubled, half Q).
//! Run with `cargo test --release -p recant-spice --test spice
//! bank_pkg_live -- --ignored --nocapture`.

use recant_spice::bank::{C_REF, Q, QModel};
use recant_spice::bank_burst::{Bench, Deck, Run, STEPS};
use recant_spice::bank_burst_summary::Steady;
use recant_spice::bank_pkg::{Drive, Package, PkgBench};
use recant_spice::bank_pkg_summary::{HEADER, Point, q_crossover, r_pkg_max, rail_error, scaled};
use recant_spice::bank_pkg_trace::measure;
use recant_spice::ngspice;
use std::f64::consts::PI;

/// The steady window: cycles, the last ones averaged.
const WINDOW: (usize, usize) = (20, 10);
/// The energy balance's bound over the energy delivered.
const RESIDUAL: f64 = 1e-4;
/// The `R_pkg` sweep, Ω.
const R_SWEEP: [f64; 10] = [0.0, 0.1, 0.5, 1.0, 2.0, 5.0, 10.0, 20.0, 50.0, 100.0];
/// The `L_pkg` sweep, nH.
const L_SWEEP: [f64; 6] = [0.0, 0.5, 2.0, 5.0, 20.0, 50.0];
/// The `L_pkg` sweep's and the fixed drive's `R_pkg`, Ω.
const R_REP: f64 = 1.0;
/// The Q sweep, and its package `R_pkg` (Ω).
const Q_SWEEP: [f64; 6] = [500.0, 1000.0, 2000.0, 3500.0, 5000.0, 10000.0];
const R_Q: f64 = 2.0;

fn reference() -> Bench {
    Bench::reference().expect("the data stage")
}

fn rel(a: f64, b: f64) -> f64 {
    a / b - 1.0
}

/// The steady window's run: 4 × [`STEPS`] (as #1068's), 64 samples.
fn run() -> Run {
    Run {
        steps: 4 * STEPS,
        samples: 64,
        ..Run::of(WINDOW.0)
    }
}

/// One live point of `p` at Q scale `q`, checked for its balance and
/// against its phasor steady state (1e-4; 1e-3 for the fixed drive, whose
/// detuned bank is the more sensitive to the trapezoid's warping).
fn point(p: &PkgBench, q: f64) -> Point {
    let w = measure(p, run()).expect("ngspice").window(p, WINDOW.1);
    let pt = Point::of(p, q, w);
    assert!(w.residual.abs() < RESIDUAL, "{:?}: {w:?}", p.pkg);
    let gap = if p.drive == Drive::Fixed { 1e-3 } else { 1e-4 };
    assert!(pt.model_gap() < gap, "{:?}: {}", p.pkg, pt.model_gap());
    pt
}

fn table(rows: &[Point]) {
    println!("{HEADER}");
    rows.iter().for_each(|r| println!("{}", r.row()));
}

#[test]
#[ignore = "needs the ASAP7 SPICE tools (scripts/spice/setup.sh)"]
fn pkg_r_sweep_and_ceilings() {
    let b = reference();
    println!(
        "reference bank: C_L = C_REF = {:.1} pF, C₀ = {:.1} pF, R_L = {:.4} Ω, C_T V² = {:.3} pJ",
        C_REF * 1e12,
        b.d.c0() * 1e12,
        b.load.r(),
        PkgBench::trimmed(&b, Package::NONE, 1.0).ct_v2() * 1e12
    );
    let pts: Vec<Point> = R_SWEEP
        .iter()
        .map(|&r| point(&PkgBench::trimmed(&b, Package { r, l: 0.0 }, 1.0), 1.0))
        .collect();
    table(&pts);
    for w in pts.windows(2) {
        assert!(w[1].eta_total() < w[0].eta_total(), "{:?}", w[1].pkg);
    }
    for p in &pts {
        assert!(p.live.rail_vs_target < 2e-4, "{:?}", p.pkg);
        assert!(p.live.pkg <= 1.0001 * 35.39e-15 * p.pkg.r);
    }
    println!(
        "| η_total target | R_pkg_max (Ω, 20 pF) | τ_pkg = R_pkg C_L (ps) | R_pkg_max at 1 nF (mΩ) | live bracket (Ω) |\n|---|---|---|---|---|"
    );
    for eta in [0.99, 0.98, 0.95, 0.90] {
        let r = r_pkg_max(&b, eta, 0.0, 1.0).expect("a ceiling");
        let hi = pts.iter().position(|p| p.eta_total() < eta).expect("past");
        let (a, z) = (&pts[hi - 1], &pts[hi]);
        assert!(a.pkg.r <= r && r <= z.pkg.r, "{eta}: {r}");
        println!(
            "| {eta:.2} | {r:.3} | {:.2} | {:.1} | {}–{} |",
            r * b.load.c * 1e12,
            scaled(&b, r) * 1e3,
            a.pkg.r,
            z.pkg.r
        );
    }
    let cross = r_pkg_max(&b, 1.0 - 2.0 * pts[0].live.bank / pts[0].ct_v2, 0.0, 1.0);
    let x = cross.expect("E_pkg = E_bank");
    println!(
        "E_pkg = E_bank at R_pkg = {x:.3} Ω (τ_pkg {:.1} ps; {:.1} mΩ at 1 nF)",
        x * b.load.c * 1e12,
        scaled(&b, x) * 1e3
    );
    ngspice::assert_budget_kept();
}

#[test]
#[ignore = "needs the ASAP7 SPICE tools (scripts/spice/setup.sh)"]
fn pkg_l_sweep_and_fixed_drive() {
    let b = reference();
    let w9 = b.d.w(9);
    println!("| L_pkg (nH) | f_res L_pkg–C_L (MHz) | (ω₉)² L_pkg C_L |\n|---|---|---|");
    for l in L_SWEEP.iter().skip(1) {
        let l = l * 1e-9;
        let f = 1.0 / (2.0 * PI * (l * b.load.c).sqrt());
        println!(
            "| {:.1} | {:.0} | {:.4} |",
            l * 1e9,
            f * 1e-6,
            w9 * w9 * l * b.load.c
        );
    }
    let trimmed: Vec<Point> = L_SWEEP
        .iter()
        .map(|&l| {
            let pkg = Package {
                r: R_REP,
                l: l * 1e-9,
            };
            point(&PkgBench::trimmed(&b, pkg, 1.0), 1.0)
        })
        .collect();
    table(&trimmed);
    for p in &trimmed {
        assert!(p.live.rail_vs_target < 2e-4, "{:?}", p.pkg);
        assert!(rel(p.live.pkg, trimmed[0].live.pkg).abs() < 1e-3);
    }
    let fixed = [
        Package::NONE,
        Package { r: R_REP, l: 0.0 },
        Package { r: 5.0, l: 0.0 },
        Package { r: R_REP, l: 2e-9 },
        Package { r: R_REP, l: 20e-9 },
    ];
    println!("Fixed #18 sustainer and trim (untrimmed for the package):");
    println!(
        "| R_pkg (Ω) | L_pkg (nH) | |V_rail,1|/|T_1| | worst |V_rail,k|/|T_k| (k) | rail−target RMS phasor (mV) | live (mV) | η_total |\n|---|---|---|---|---|---|---|"
    );
    let mut pts = Vec::new();
    for pkg in fixed {
        let p = PkgBench::fixed(&b, pkg);
        let pt = point(&p, 1.0);
        let s = p.steady();
        let ratio = |h: &recant_spice::bank_pkg::PkgHarmonic| h.rail.abs() / p.d.target(h.k).abs();
        let worst = s.iter().map(|h| (ratio(h), h.k)).fold((1.0f64, 1), |a, x| {
            if (x.0 - 1.0).abs() > (a.0 - 1.0).abs() {
                x
            } else {
                a
            }
        });
        let model = rail_error(&p);
        println!(
            "| {:.1} | {:.1} | {:.4} | {:.4} ({}) | {:.2} | {:.2} | {:.5} |",
            pkg.r,
            pkg.l * 1e9,
            ratio(&s[0]),
            worst.0,
            worst.1,
            model * 1e3,
            pt.live.rail_vs_target * 1e3,
            pt.eta_total()
        );
        assert!((pt.live.rail_vs_target - model).abs() < 2e-4, "{pkg:?}");
        pts.push(pt);
    }
    table(&pts);
    assert!(pts[0].live.rail_vs_target < 2e-4);
    assert!(pts[1..].iter().all(|p| p.live.rail_vs_target > 1e-3));
    ngspice::assert_budget_kept();
}

#[test]
#[ignore = "needs the ASAP7 SPICE tools (scripts/spice/setup.sh)"]
fn pkg_q_sweep_and_models() {
    let b = reference();
    let mut rows = Vec::new();
    for r in [0.0, R_Q] {
        let pts: Vec<Point> = Q_SWEEP
            .iter()
            .map(|q| {
                let p = PkgBench::trimmed(&b, Package { r, l: 0.0 }, q / Q);
                point(&p, q / Q)
            })
            .collect();
        for p in &pts {
            assert!(
                rel(p.live.bank * p.q, pts[3].live.bank).abs() < 0.01,
                "{p:?}"
            );
            assert!(rel(p.live.pkg, pts[3].live.pkg).abs() < 1e-3 || r == 0.0);
        }
        rows.extend(pts);
    }
    table(&rows);
    let pkg = Package { r: R_Q, l: 0.0 };
    let x = q_crossover(&b, pkg).expect("a crossover") * Q;
    let live = &rows[Q_SWEEP.len()..];
    let at = live
        .iter()
        .position(|p| p.live.bank < p.live.pkg)
        .expect("past");
    assert!(Q_SWEEP[at - 1] < x && x < Q_SWEEP[at], "{x}");
    println!(
        "E_bank = E_pkg at R_pkg = {R_Q} Ω: Q = {x:.0} (live: between {} and {})",
        Q_SWEEP[at - 1],
        Q_SWEEP[at]
    );
    println!("Q models (each bank split for its model, trimmed for the package):");
    let mut models = Vec::new();
    for qm in [QModel::InverseK, QModel::ConstantFq] {
        let base = Bench::of(qm).expect("the data stage");
        for r in [0.0, R_Q] {
            let p = PkgBench::trimmed(&base, Package { r, l: 0.0 }, 1.0);
            let pt = point(&p, 1.0);
            println!(
                "{}: R_pkg {r} Ω, η_bank {:.5}, η_total {:.5}",
                qm.name(),
                pt.eta_bank(),
                pt.eta_total()
            );
            models.push(pt);
        }
    }
    table(&models);
    assert!(models.iter().all(|m| m.live.bank > rows[3].live.bank));
    ngspice::assert_budget_kept();
}

#[test]
#[ignore = "needs the ASAP7 SPICE tools (scripts/spice/setup.sh)"]
fn pkg_mutants() {
    let b = reference();
    let zero = point(&PkgBench::trimmed(&b, Package::NONE, 1.0), 1.0);
    let st = recant_spice::bank_burst_trace::measure(&b, Deck::Steady, run()).expect("steady");
    let s = Steady::of(&b, &st.cycles(&b), WINDOW.1);
    let at = |r: f64, q: f64| point(&PkgBench::trimmed(&b, Package { r, l: 0.0 }, q), q);
    let pairs = [(at(1.0, 1.0), at(2.0, 1.0)), (at(5.0, 1.0), at(10.0, 1.0))];
    let (full, half) = (at(R_Q, 1.0), at(R_Q, 0.5));
    println!("| Mutant | Quantity | Reference | Mutant | Ratio / check |\n|---|---|---|---|---|");
    println!(
        "| no package | E_bank, E_load (fJ/cycle) | #1068 {:.4}, {:.4} | {:.4}, {:.4} | {:+.1e}, {:+.1e}; E_pkg {:.1e} |",
        s.motional * 1e15,
        s.load * 1e15,
        zero.live.bank * 1e15,
        zero.live.load * 1e15,
        rel(zero.live.bank, s.motional),
        rel(zero.live.load, s.load),
        zero.live.pkg
    );
    for (a, z) in &pairs {
        println!(
            "| R_pkg {} → {} Ω | E_pkg (fJ/cycle), η_total | {:.4}, {:.5} | {:.4}, {:.5} | {:.5} |",
            a.pkg.r,
            z.pkg.r,
            a.live.pkg * 1e15,
            a.eta_total(),
            z.live.pkg * 1e15,
            z.eta_total(),
            z.live.pkg / a.live.pkg
        );
        assert!(rel(z.live.pkg / a.live.pkg, 2.0).abs() < 1e-3);
        assert!(z.eta_total() < a.eta_total());
    }
    println!(
        "| half Q (R_pkg {R_Q} Ω) | E_bank, E_pkg (fJ/cycle) | {:.4}, {:.4} | {:.4}, {:.4} | {:.4}, {:.5} |",
        full.live.bank * 1e15,
        full.live.pkg * 1e15,
        half.live.bank * 1e15,
        half.live.pkg * 1e15,
        half.live.bank / full.live.bank,
        half.live.pkg / full.live.pkg
    );
    assert!(rel(zero.live.bank, s.motional).abs() < 1e-4);
    assert!(rel(zero.live.load, s.load).abs() < 1e-4);
    assert!(zero.live.pkg == 0.0);
    assert!((zero.live.bank * 1e15 - 87.085).abs() < 87.085e-4);
    assert!((zero.live.load * 1e15 - 17.434).abs() < 17.434e-4);
    assert!(rel(half.live.bank / full.live.bank, 2.0).abs() < 0.01);
    assert!(rel(half.live.pkg, full.live.pkg).abs() < 1e-3);
    ngspice::assert_budget_kept();
}
