use recant_spice::bank::QModel;
use recant_spice::bank_burst::Bench;
use recant_spice::bank_drift_summary::Report;
use recant_spice::bank_drift_trace::{Detuning, Jitter, Stimulus};
use recant_spice::bank_load_trace::LoadTrace;
use recant_spice::bank_sustainer::{Pulses, Run, SERVO, SusBench, Topology};
use recant_spice::bank_sustainer_summary::{Point, eff_142, eta_142};
use recant_spice::bank_sustainer_trace::{measure, reference};
use recant_spice::tgate_sweep;

const SEED: u64 = 1127;
const FV: f64 = 1e15;
const BASE: usize = 5;
const LOAD_SPAN: usize = 64;
const DRIVERS: [(Topology, u32, Run); 2] = [
    (Topology::Zvs(Pulses::Flat(1.05)), 8, Run::ZVS),
    (Topology::Linear(SERVO), 4, Run::LINEAR),
];

struct Context {
    bench: Bench,
    driver: tgate_sweep::Bench,
}

impl Context {
    fn new() -> Self {
        let (bench, driver) = reference().expect("the reference bank and ASAP7 tools");
        Self { bench, driver }
    }

    fn sustainer(&self, b: &Bench, driver: usize) -> SusBench {
        let (topology, fins, _) = DRIVERS[driver];
        SusBench::new(
            b,
            0.0,
            topology,
            &self.driver.cell,
            fins,
            self.driver.liberty_temp(),
        )
    }
}

#[derive(Clone)]
struct Case {
    label: String,
    driver: usize,
    detuning: Detuning,
    q: QModel,
    stimulus: Stimulus,
    span: Option<usize>,
    refine: bool,
}

impl Case {
    fn new(driver: usize, label: impl Into<String>) -> Self {
        Self {
            label: label.into(),
            driver,
            detuning: Detuning::default(),
            q: QModel::Equal,
            stimulus: Stimulus::default(),
            span: None,
            refine: false,
        }
    }

    fn run(&self, ctx: &Context) -> Report {
        let mut run = DRIVERS[self.driver].2;
        if let Some(span) = self.span {
            run.span = span;
        }
        if self.refine {
            run.steps *= 2;
        }
        let bench = if self.q == QModel::Equal {
            ctx.bench.clone()
        } else {
            Bench::of(self.q).expect("Q model bank")
        };
        let mut s = ctx.sustainer(&bench, self.driver);
        check_detuning(&bench, &mut s, self.detuning);
        let trace = self
            .stimulus
            .measure(&s, &ctx.driver.tools.tools, run)
            .unwrap_or_else(|e| panic!("{} {}: {e}", s.topology.name(), self.label));
        trace.report(&s, self.span.unwrap_or(BASE))
    }
}

fn check_detuning(b: &Bench, bench: &mut SusBench, detuning: Detuning) {
    detuning.apply(b, bench).expect("detune");
    for ((old, new), ppm) in b.d.res.iter().zip(&bench.bank.d.res).zip(detuning.0) {
        let ratio = (old.lm / new.lm).sqrt();
        assert!((ratio - (1.0 + ppm * 1e-6)).abs() <= 2.0 * f64::EPSILON);
        assert_eq!(old.cm, new.cm);
    }
}

fn rows(ctx: &Context, cases: &[Case]) -> Vec<Report> {
    let (lo, hi) = eff_142();
    println!(
        "| Case | Sustainer | E_supply (fJ/cycle) | E_gate (fJ/cycle) | E_delivered (fJ/cycle) | E_bank (fJ/cycle) | E_load (fJ/cycle) | E_drv_loss (fJ/cycle) | ΔE_stored (fJ/cycle) | η_drv | η_wall | η_wall at η_drv={lo:.2} | η_wall at η_drv={hi:.2} | Residual | RMS (mV) | Droop (mV) | Overshoot (mV) | Low center (mV) | E_switch (fJ/cycle) | Peak edge heat (fJ/event) |"
    );
    println!("|---|---|---|---|---|---|---|---|---|---|---|---|---|---|---|---|---|---|---|---|");
    let rows = std::thread::scope(|scope| {
        let jobs: Vec<_> = cases
            .iter()
            .map(|case| scope.spawn(recant_meter::carry(move || case.run(ctx))))
            .collect();
        jobs.into_iter()
            .zip(cases)
            .map(|(job, case)| {
                let report = job.join().expect("live case");
                print_row(case, &report, lo, hi);
                report
            })
            .collect::<Vec<_>>()
    });
    for (c, report) in cases.iter().zip(&rows) {
        assert!(
            report.point.live.residual.abs() < 1e-3,
            "{}: {report:?}",
            c.label
        );
    }
    recant_spice::ngspice::assert_budget_kept();
    rows
}

fn print_row(case: &Case, report: &Report, lo: f64, hi: f64) {
    let p = &report.point;
    let w = &p.live;
    let assumed = |eff| {
        if w.delivered > 0.0 {
            format!("{:.8}", eta_142(p, eff))
        } else {
            "n/a".into()
        }
    };
    println!(
        "| {} | {} | {:.6} | {:.6} | {:.6} | {:.6} | {:.6} | {:.6} | {:+.6} | {:.8} | {:.8} | {} | {} | {:+.3e} | {:.5} | {:.5} | {:.5} | {:.5} | {:.6} | {:.6} |",
        case.label,
        p.topology.name(),
        w.supply * FV,
        w.gate * FV,
        w.delivered * FV,
        w.bank * FV,
        w.load * FV,
        p.drv_loss() * FV,
        w.stored_change * FV,
        p.eta_drv(),
        p.eta_wall(),
        assumed(lo),
        assumed(hi),
        w.residual,
        w.rail_vs_target * 1e3,
        report.peak_droop * 1e3,
        report.peak_overshoot * 1e3,
        report.peak_low_center * 1e3,
        report.switch_loss * FV,
        report.peak_edge_heat * FV,
    );
}

fn assert_loss_rises(rows: &[Report]) {
    for pair in rows.windows(2) {
        let (a, b) = (&pair[0].point, &pair[1].point);
        assert!(
            b.live.bank + b.drv_loss() > a.live.bank + a.drv_loss() && b.eta_wall() < a.eta_wall(),
            "loss did not rise: {a:?} -> {b:?}"
        );
    }
}

fn metrics(p: &Point) -> [f64; 4] {
    [
        p.live.bank * FV,
        p.live.load * FV,
        p.eta_drv(),
        p.eta_wall(),
    ]
}

fn compare(a: [f64; 4], b: [f64; 4], limit: f64) {
    for (x, y) in a.into_iter().zip(b) {
        assert!((x / y - 1.0).abs() <= limit, "{x} vs {y} ({limit})");
    }
}

fn step_check(coarse: &Report, fine: &Report) {
    let (a, b) = (&coarse.point, &fine.point);
    let wall = b.eta_wall() - a.eta_wall();
    let driver = b.eta_drv() - a.eta_drv();
    let supply = b.live.supply / a.live.supply - 1.0;
    let rail = (b.live.rail_vs_target - a.live.rail_vs_target) * 1e3;
    println!(
        "Step halving {}: Δ η_wall {wall:+.6e}, Δ η_drv {driver:+.6e}, relative supply {supply:+.6e}, Δ RMS {rail:+.6e} mV",
        a.topology.name()
    );
}

#[test]
#[ignore = "needs the ASAP7 SPICE tools (scripts/spice/setup.sh)"]
fn reference_mutant_and_q_rolloff() {
    let ctx = Context::new();
    let published = [
        [87.090, 17.460, 0.8514, 0.99463],
        [86.782, 17.360, 0.7067, 0.99337],
    ];
    let cases: Vec<_> = (0..DRIVERS.len())
        .flat_map(|d| {
            let mut equal = Case::new(d, QModel::Equal.name());
            equal.stimulus.load = Some(LoadTrace::periodic(0.0, DRIVERS[d].2.span, 16));
            QModel::ALL.into_iter().map(move |q| Case {
                q,
                label: q.name().into(),
                ..equal.clone()
            })
        })
        .collect();
    let reports = rows(&ctx, &cases);
    for (d, rs) in reports
        .as_chunks::<{ QModel::ALL.len() }>()
        .0
        .iter()
        .enumerate()
    {
        let s = ctx.sustainer(&ctx.bench, d);
        let live = measure(&s, &ctx.driver.tools.tools, DRIVERS[d].2).expect("#1097 deck");
        let legacy = Point::of(&s, live.window(&s, BASE));
        assert!(legacy.live.residual.abs() < 1e-3);
        println!(
            "#1097 live {}: {:?}; published {:?}",
            s.topology.name(),
            metrics(&legacy),
            published[d]
        );
        compare(metrics(&rs[0].point), metrics(&legacy), 1e-5);
        compare(metrics(&rs[0].point), published[d], 1e-4);
        assert_loss_rises(rs);
    }
}

#[test]
#[ignore = "needs the ASAP7 SPICE tools (scripts/spice/setup.sh)"]
fn differential_and_common_mode_drift() {
    let ctx = Context::new();
    let mut cases = Vec::new();
    let shapes = [
        ("alternating", [1.0_f64, -1.5, 1.0, -1.5, 1.0]),
        ("tilt", [-1.0, -0.5, 0.0, 0.5, 1.0]),
        ("common", [1.0; 5]),
    ];
    for d in 0..DRIVERS.len() {
        cases.push(Case::new(d, "0 ppm"));
        for (name, shape) in shapes {
            let norm = Detuning(shape).rms();
            for ppm in [50.0, 143.0, 286.0] {
                cases.push(Case {
                    detuning: Detuning(shape.map(|x| x / norm * ppm)),
                    ..Case::new(d, format!("{name} {ppm} ppm RMS"))
                });
            }
        }
        cases.push(Case {
            detuning: Detuning([193.0, 118.0, 143.0, 168.0, 93.0]),
            ..Case::new(d, "common +143 ppm and differential aging")
        });
    }
    let reports = rows(&ctx, &cases);
    for (case, report) in cases.iter().zip(&reports) {
        let distortion: Vec<_> = report
            .harmonics
            .iter()
            .map(|(k, ratio)| (*k, ratio.abs(), ratio.arg().to_degrees()))
            .collect();
        println!(
            "Spectrum {} {}: {distortion:?}",
            report.point.topology.name(),
            case.label
        );
    }
    for rs in reports.as_chunks::<11>().0 {
        for spread in rs[1..7].as_chunks::<3>().0 {
            assert_loss_rises(&[&rs[0], &spread[0], &spread[1], &spread[2]].map(Clone::clone));
        }
    }
}

#[test]
#[ignore = "needs the ASAP7 SPICE tools (scripts/spice/setup.sh)"]
fn zvs_clock_jitter() {
    let ctx = Context::new();
    let case = |ps: f64| Case {
        stimulus: Stimulus {
            jitter: Jitter {
                rms_s: ps * 1e-12,
                seed: SEED,
            },
            load: None,
        },
        span: Some(Run::ZVS.span),
        ..Case::new(0, format!("{ps} ps RMS"))
    };
    let mut cases = [0.0, 50.0, 200.0, 500.0, 1000.0].map(case).to_vec();
    cases.push(Case {
        refine: true,
        label: "1000 ps RMS refined".into(),
        ..case(1000.0)
    });
    let reports = rows(&ctx, &cases);
    assert_loss_rises(&[0, 2, 3, 4].map(|i| reports[i].clone()));
    assert_loss_rises(&[3, 5].map(|i| reports[i].clone()));
    step_check(&reports[4], &reports[5]);
}

fn assert_load_rises(prev: &Point, next: &Point) {
    assert!(
        next.live.rail_vs_target > prev.live.rail_vs_target || next.drv_loss() > prev.drv_loss(),
        "load perturbation did not increase the RMS error or driver loss: {prev:?} -> {next:?}"
    );
}

#[test]
#[ignore = "needs the ASAP7 SPICE tools (scripts/spice/setup.sh)"]
fn cycle_load_switching() {
    let ctx = Context::new();
    let mut cases = Vec::new();
    for d in 0..DRIVERS.len() {
        cases.push(Case {
            span: Some(LOAD_SPAN),
            ..Case::new(d, "constant")
        });
        for periodic in [true, false] {
            for fraction in [0.1, 0.25, 0.5] {
                let load = if periodic {
                    LoadTrace::periodic(fraction, LOAD_SPAN, 16)
                } else {
                    LoadTrace::seeded(fraction, LOAD_SPAN, SEED)
                };
                let pattern = if periodic { "periodic" } else { "seeded" };
                cases.push(Case {
                    stimulus: Stimulus {
                        load: Some(load),
                        ..Stimulus::default()
                    },
                    span: Some(LOAD_SPAN),
                    ..Case::new(d, format!("{pattern} ±{}%", fraction * 100.0))
                });
            }
        }
        cases.push(Case {
            refine: true,
            label: "seeded ±50% refined".into(),
            ..cases.last().expect("seeded case").clone()
        });
    }
    let reports = rows(&ctx, &cases);
    for rs in reports.as_chunks::<8>().0 {
        for sweep in rs[1..7].as_chunks::<3>().0 {
            let mut prev = &rs[0].point;
            for r in sweep {
                let p = &r.point;
                assert_load_rises(prev, p);
                assert!(
                    r.switch_loss >= 0.0
                        && r.switch_loss <= p.live.load
                        && r.peak_edge_heat <= r.switch_loss * LOAD_SPAN as f64,
                    "{r:?}"
                );
                prev = p;
            }
        }
        assert_load_rises(&rs[5].point, &rs[7].point);
        step_check(&rs[6], &rs[7]);
    }
}
