//! A real ASAP7 BSIM-CMG sustainer on the #18 reference bank in ngspice
//! 45.2 (issue #1097; src/bank_sustainer.rs): the switched flat-top clamp
//! and the linear class-AB push-pull, their sizing, the clamp's windows,
//! drift of the bank and three mutants (the ideal sustainer against
//! #1068's steady window, the sizing trade, drift's reactive-current
//! penalty). Run with `cargo test --release -p recant-spice --test spice
//! bank_sustainer_live -- --ignored --nocapture --test-threads=1` (each
//! test runs [`THREADS`] decks at once).

use recant_spice::bank_burst::{Deck, Run as BurstRun, STEPS};
use recant_spice::bank_burst_summary::Steady;
use recant_spice::bank_sustainer::{Pulses, Run, SERVO, SusBench, Topology};
use recant_spice::bank_sustainer_summary::{Point, eff_142, eta_142, table};
use recant_spice::bank_sustainer_trace::{measure, reference};
use recant_spice::ngspice;

/// Decks run at once.
const THREADS: usize = 4;
/// Cycles averaged at the end of a span.
const WINDOW: usize = 5;
/// The bank side's balance bound over the energy delivered.
const RESIDUAL: f64 = 1e-3;
/// The bound on a settled point's convergence.
const SETTLED: f64 = 1e-3;
/// The fin sweep.
const NFIN: [u32; 6] = [1, 2, 4, 8, 16, 32];
/// The drift sweep, ppm.
const DRIFT: [f64; 7] = [0.0, 50.0, -50.0, 143.0, -143.0, 286.0, -286.0];
/// The measured best sizes (the sizing tests check them): the clamp's
/// and the linear stage's fins per device.
const ZVS_NFIN: u32 = 8;
const LIN_NFIN: u32 = 4;
/// The clamp on the whole flat.
const FLAT: Topology = Topology::Zvs(Pulses::Flat(1.0));
/// The clamp window that holds the 0 ppm bank at the target (measured:
/// `E_bank` 87.09 fJ, the sizing test's windows).
const HELD: Topology = Topology::Zvs(Pulses::Flat(1.05));
const LINEAR: Topology = Topology::Linear(SERVO);

type Job = (f64, Topology, u32, Run);

struct Ctx {
    b: recant_spice::bank_burst::Bench,
    tg: recant_spice::tgate_sweep::Bench,
}

fn ctx() -> Ctx {
    let (b, tg) = reference().expect("the data stage and the tools");
    Ctx { b, tg }
}

fn rel(a: f64, b: f64) -> f64 {
    a / b - 1.0
}

/// One live point, its bank-side balance checked.
fn point(c: &Ctx, &(ppm, topology, nfin, run): &Job) -> Point {
    let s = SusBench::new(&c.b, ppm, topology, &c.tg.cell, nfin, c.tg.liberty_temp());
    let w = measure(&s, &c.tg.tools.tools, run)
        .expect("ngspice")
        .window(&s, WINDOW);
    assert!(
        w.residual.abs() < RESIDUAL,
        "{:?} {nfin} {ppm}: {w:?}",
        topology
    );
    Point::of(&s, w)
}

/// Every job's point, [`THREADS`] at once, in order.
fn points(c: &Ctx, jobs: &[Job]) -> Vec<Point> {
    jobs.chunks(THREADS)
        .flat_map(|chunk| {
            std::thread::scope(|s| {
                let hs: Vec<_> = chunk
                    .iter()
                    .map(|j| s.spawn(recant_meter::carry(move || point(c, j))))
                    .collect();
                hs.into_iter()
                    .map(|h| h.join().expect("a point"))
                    .collect::<Vec<_>>()
            })
        })
        .collect()
}

fn settled(p: &Point) {
    assert!(p.live.convergence.abs() < SETTLED, "{p:?}");
}

/// The index of the best `η_drv`.
fn best(pts: &[Point]) -> usize {
    (0..pts.len())
        .max_by(|&a, &b| pts[a].eta_drv().total_cmp(&pts[b].eta_drv()))
        .expect("points")
}

#[test]
#[ignore = "needs the ASAP7 SPICE tools (scripts/spice/setup.sh)"]
fn sustainer_ideal_mutant() {
    let c = ctx();
    let p = point(&c, &(0.0, Topology::Ideal, 1, Run::IDEAL));
    let run = BurstRun {
        steps: 4 * STEPS,
        samples: 64,
        ..BurstRun::of(20)
    };
    let st = recant_spice::bank_burst_trace::measure(&c.b, Deck::Steady, run).expect("steady");
    let s = Steady::of(&c.b, &st.cycles(&c.b), 10);
    print!("{}", table(std::slice::from_ref(&p)));
    println!(
        "| Mutant 1 | #1068 | ideal sustainer | rel |\n|---|---|---|---|\n| E_bank (fJ) | {:.4} | {:.4} | {:+.1e} |\n| E_load (fJ) | {:.4} | {:.4} | {:+.1e} |\n| η_drv | 1 | {:.6} | |",
        s.motional * 1e15,
        p.live.bank * 1e15,
        rel(p.live.bank, s.motional),
        s.load * 1e15,
        p.live.load * 1e15,
        rel(p.live.load, s.load),
        p.eta_drv()
    );
    assert!(rel(p.live.bank, s.motional).abs() < 1e-4);
    assert!(rel(p.live.load, s.load).abs() < 1e-4);
    assert!((p.live.bank * 1e15 - 87.085).abs() < 87.085e-4);
    assert!((p.live.load * 1e15 - 17.434).abs() < 17.434e-4);
    assert!((p.eta_drv() - 1.0).abs() < 1e-12 && p.live.gate == 0.0);
    assert!(p.live.residual.abs() < 1e-4 && p.live.rail_vs_target < 2e-4);
    ngspice::assert_budget_kept();
}

#[test]
#[ignore = "needs the ASAP7 SPICE tools (scripts/spice/setup.sh)"]
fn sustainer_zvs_sizing_and_windows() {
    let c = ctx();
    let fine = Run {
        steps: 8192,
        ..Run::ZVS
    };
    let mut jobs: Vec<Job> = NFIN.iter().map(|&n| (0.0, FLAT, n, Run::ZVS)).collect();
    jobs.push((0.0, FLAT, ZVS_NFIN, fine));
    let shapes = [
        Pulses::Flat(0.25),
        Pulses::Flat(0.9),
        Pulses::Flat(1.05),
        Pulses::Flat(1.1),
        Pulses::Edges(0.15),
        Pulses::Edges(0.3),
    ];
    jobs.extend(
        shapes
            .iter()
            .map(|&w| (0.0, Topology::Zvs(w), ZVS_NFIN, Run::ZVS)),
    );
    let pts = points(&c, &jobs);
    let (sweep, check, windows) = (&pts[..NFIN.len()], &pts[NFIN.len()], &pts[NFIN.len() + 1..]);
    println!("Flat-top clamp (whole flat), fin sweep:");
    print!("{}", table(sweep));
    sweep.iter().for_each(settled);
    let at = best(sweep);
    let zvs = sweep.iter().position(|p| p.nfin == ZVS_NFIN).expect("nfin");
    println!(
        "best: nfin* = {} at η_drv* = {:.4}; step check (8192 steps): η_drv {:.4} ({:+.1e}), E_supply {:+.1e}",
        sweep[at].nfin,
        sweep[at].eta_drv(),
        check.eta_drv(),
        check.eta_drv() - sweep[zvs].eta_drv(),
        rel(check.live.supply, sweep[zvs].live.supply)
    );
    assert!(sweep[zvs].eta_drv() > sweep[at].eta_drv() - 5e-3);
    assert!((check.eta_drv() - sweep[zvs].eta_drv()).abs() < 1e-3);
    println!(
        "Mutant 2 (sizing): | nfin | E_gate (fJ) | channel loss / E_delivered | flat sag (mV) | rail−target (mV) |\n|---|---|---|---|---|"
    );
    for p in sweep {
        println!(
            "| {} | {:.4} | {:.4} | {:.2} | {:.2} |",
            p.nfin,
            p.live.gate * 1e15,
            p.channel() / p.live.delivered,
            p.live.sag * 1e3,
            p.live.rail_vs_target * 1e3
        );
    }
    for w in sweep.windows(2) {
        assert!(w[1].live.gate > w[0].live.gate, "{}", w[1].nfin);
        assert!(w[1].live.sag < w[0].live.sag, "{}", w[1].nfin);
        assert!(w[1].live.rail_vs_target < w[0].live.rail_vs_target);
    }
    let frac = |p: &Point| p.channel() / p.live.delivered;
    assert!(frac(&sweep[zvs]) < frac(&sweep[0]));
    println!("Clamp windows at nfin {ZVS_NFIN}:");
    let mut rows = vec![sweep[zvs].clone()];
    rows.extend(windows.iter().cloned());
    print!("{}", table(&rows));
    let flat = |w: f64| {
        rows.iter()
            .find(|p| p.topology == Topology::Zvs(Pulses::Flat(w)))
    };
    let (narrow, full) = (flat(0.25).expect("0.25"), flat(1.0).expect("1"));
    assert!(narrow.live.rail_vs_target > 0.05 && narrow.live.bank < 0.5 * full.live.bank);
    let widths: Vec<&Point> = [0.9, 1.0, 1.05, 1.1]
        .iter()
        .filter_map(|&w| flat(w))
        .collect();
    let h = rows.iter().find(|p| p.topology == HELD).expect("held");
    assert!((h.live.bank * 1e15 / 87.085 - 1.0).abs() < 1e-2 && h.live.rail_vs_target < 3e-3);
    for w in widths.windows(2) {
        settled(w[1]);
        assert!(w[1].live.bank > w[0].live.bank && w[1].eta_drv() < w[0].eta_drv());
    }
    if let Some(w) = widths
        .windows(2)
        .find(|w| w[0].live.v1_ratio < 1.0 && w[1].live.v1_ratio >= 1.0)
    {
        let x = (1.0 - w[0].live.v1_ratio) / (w[1].live.v1_ratio - w[0].live.v1_ratio);
        println!(
            "V₁/T₁ = 1 between flat windows {} and {}: η_drv ≈ {:.4} (interpolated)",
            w[0].topology.name(),
            w[1].topology.name(),
            w[0].eta_drv() + x * (w[1].eta_drv() - w[0].eta_drv())
        );
    }
    ngspice::assert_budget_kept();
}

#[test]
#[ignore = "needs the ASAP7 SPICE tools (scripts/spice/setup.sh)"]
fn sustainer_linear_sizing() {
    let c = ctx();
    let fine = Run {
        steps: 16384,
        ..Run::LINEAR
    };
    let mut jobs: Vec<Job> = NFIN
        .iter()
        .map(|&n| (0.0, LINEAR, n, Run::LINEAR))
        .collect();
    jobs.push((0.0, LINEAR, LIN_NFIN, fine));
    let all = points(&c, &jobs);
    let (pts, check) = (&all[..NFIN.len()], &all[NFIN.len()]);
    println!("Linear class-AB push-pull, fin sweep (and the step check, 16384 steps):");
    print!("{}", table(&all));
    let at = best(pts);
    let lin = pts.iter().position(|p| p.nfin == LIN_NFIN).expect("nfin");
    println!(
        "best: nfin* = {} at η_drv* = {:.4}; step check: η_drv {:+.1e}, E_supply {:+.1e}",
        pts[at].nfin,
        pts[at].eta_drv(),
        check.eta_drv() - pts[lin].eta_drv(),
        rel(check.live.supply, pts[lin].live.supply)
    );
    assert!(pts[lin].eta_drv() > pts[at].eta_drv() - 1e-2);
    assert!((check.eta_drv() - pts[lin].eta_drv()).abs() < 5e-3);
    for w in pts[1..].windows(2) {
        assert!(w[1].live.gate > w[0].live.gate, "{}", w[1].nfin);
    }
    for p in &pts[1..] {
        assert!(p.live.rail_vs_target < 3e-3, "{}", p.nfin);
    }
    pts[1..pts.len() - 1].iter().for_each(settled);
    assert!(pts[0].live.rail_vs_target > pts[lin].live.rail_vs_target);
    assert!(pts[0].live.bank < pts[lin].live.bank);
    ngspice::assert_budget_kept();
}

#[test]
#[ignore = "needs the ASAP7 SPICE tools (scripts/spice/setup.sh)"]
fn sustainer_drift_and_mutant() {
    let c = ctx();
    let mut jobs: Vec<Job> = Vec::new();
    for t in [FLAT, HELD] {
        jobs.extend(DRIFT.iter().map(|&p| (p, t, ZVS_NFIN, Run::ZVS)));
    }
    jobs.extend(DRIFT.iter().map(|&p| (p, LINEAR, LIN_NFIN, Run::LINEAR)));
    let pts = points(&c, &jobs);
    let n = DRIFT.len();
    let (zvs, held, lin) = (&pts[..n], &pts[n..2 * n], &pts[2 * n..]);
    println!(
        "Drift: the clamp (nfin {ZVS_NFIN}) on the whole flat and on the window that holds the 0 ppm bank at the target, its timing fixed; the linear stage (nfin {LIN_NFIN}) holding the target:"
    );
    print!("{}", table(&pts));
    pts.iter().for_each(settled);
    println!(
        "Mutant 3 (drift): | driver | Δf/f (ppm) | E_drv_loss (fJ) | ×0 ppm | η_drv | Δη_drv | η_wall | Δη_wall | I_rms (µA) |\n|---|---|---|---|---|---|---|---|---|"
    );
    for set in [zvs, held, lin] {
        let z = &set[0];
        for p in set {
            println!(
                "| {} | {:+.0} | {:.3} | {:.3} | {:.4} | {:+.4} | {:.5} | {:+.5} | {:.3} |",
                p.topology.name(),
                p.ppm,
                p.drv_loss() * 1e15,
                p.drv_loss() / z.drv_loss(),
                p.eta_drv(),
                p.eta_drv() - z.eta_drv(),
                p.eta_wall(),
                p.eta_wall() - z.eta_wall(),
                p.live.i_rms * 1e6
            );
        }
        for p in set.iter().filter(|p| p.ppm.abs() > 100.0) {
            assert!(p.drv_loss() > z.drv_loss(), "{p:?}");
            assert!(
                p.eta_drv() < z.eta_drv() && p.eta_wall() < z.eta_wall(),
                "{p:?}"
            );
        }
        for (a, b) in [(3, 5), (4, 6)] {
            assert!(set[b].drv_loss() > set[a].drv_loss(), "{:?}", set[b]);
        }
    }
    assert!(lin.iter().all(|p| p.live.rail_vs_target < 5e-3));
    let (lo, hi) = eff_142();
    println!(
        "#142 basis: | driver | η_drv measured | η_wall measured | η_wall at #142 η_drv {lo} | at {hi} |\n|---|---|---|---|---|"
    );
    for p in [&zvs[0], &held[0], &lin[0]] {
        println!(
            "| {} | {:.4} | {:.5} | {:.5} | {:.5} |",
            p.topology.name(),
            p.eta_drv(),
            p.eta_wall(),
            eta_142(p, lo),
            eta_142(p, hi)
        );
    }
    assert!(zvs[0].eta_drv() > held[0].eta_drv() && held[0].eta_drv() > lin[0].eta_drv());
    assert!((held[0].live.bank / zvs[0].live.bank - 1.0) > 0.1);
    ngspice::assert_budget_kept();
}
