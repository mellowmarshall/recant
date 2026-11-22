//! The measurement of issue #18's slice 3: the bank with its sustainer over
//! recorded program load traces ([`crate::bank_trace`]), at both picks and
//! both ends of the class costs; with and without the ballast, the ballast's
//! tolerance bracket, the controller under drift (its gain against none),
//! the Q models and more traces. The report is [`crate::bank_report_md`].

use crate::bank::{Design, Load, PICKS, Pick, Q, QModel};
use crate::bank_lock::{SUSTAINER, Sustainer, errors, locked};
use crate::bank_lock_account::Account;
use crate::bank_lock_ballast::{BALLAST, Ballast, STEPS as BALLAST_STEPS};
use crate::bank_sim::{Cycle, Plan, run, stored_at_start};
use crate::bank_trace::{End, Stage, loads};

/// Cycles per run: four controller updates.
pub const CYCLES: usize = 4 * SUSTAINER.update_cycles;

/// Time steps per cycle (a multiple of the controller's samples).
pub const STEPS: usize = 320;

/// The drifts of the controller cases, in bandwidths of the resonators
/// (`f/Q`, 286 ppm at [`Q`]), every resonance moved down (a warming).
pub const DRIFT_BANDWIDTHS: [f64; 2] = [0.5, 1.0];

/// The drift in ppm of `b` bandwidths.
pub fn drift_ppm(b: f64) -> f64 {
    -b * 1e6 / Q
}

/// What a case varies.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    /// The main cases: the first trace, with and without the ballast.
    Main,
    /// The ballast's tolerance bracket.
    Bracket,
    /// The controller under drift.
    Drift,
    /// The Q models.
    QModels,
    /// The other traces.
    Traces,
}

/// One run's case.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Case {
    /// What it varies.
    pub kind: Kind,
    /// The trace's index.
    pub trace: usize,
    /// The pick.
    pub pick: Pick,
    /// The class costs' end.
    pub end: End,
    /// The ballast (`None`: without).
    pub ballast: Option<Ballast>,
    /// The Q model.
    pub qm: QModel,
    /// The drift, ppm.
    pub drift_ppm: f64,
    /// The controller's integral gain.
    pub gain: f64,
}

impl Case {
    /// The main case at `pick`, `end` with ballast `b`.
    pub fn main(pick: Pick, end: End, ballast: Option<Ballast>) -> Case {
        Case {
            kind: Kind::Main,
            trace: 0,
            pick,
            end,
            ballast,
            qm: QModel::Equal,
            drift_ppm: 0.0,
            gain: SUSTAINER.gain,
        }
    }
}

/// One run's results.
#[derive(Debug, Clone, PartialEq)]
pub struct Row {
    /// The case.
    pub case: Case,
    /// The account at the driver's low and high efficiency.
    pub account: (Account, Account),
    /// The ballast's enable energy, J.
    pub enable: f64,
    /// The ballast's groups (0: none).
    pub bits: u32,
    /// Locked cycles.
    pub locked: usize,
    /// The first cycle out of lock (`None`: every cycle locked).
    pub first_unlock: Option<usize>,
    /// The largest wave error (fraction of the swing).
    pub wave: f64,
    /// The largest wave error before the controller's first update.
    pub open: f64,
    /// The largest wave error over the run's last estimator window (the
    /// last [`crate::bank_lock::Controller::samples`] cycles: settled).
    pub last: f64,
    /// Per harmonic: the largest |amplitude error| and |phase error|.
    pub worst: Vec<(usize, f64, f64)>,
    /// Correlation of the fundamental's amplitude error's change with the
    /// data load's change, cycle to cycle (`None`: a constant load).
    pub follows: Option<f64>,
    /// The data load's lowest and highest value, F.
    pub load_range: (f64, f64),
}

impl Row {
    /// Whether every cycle held lock.
    pub fn all_locked(&self) -> bool {
        self.first_unlock.is_none()
    }
}

/// The Pearson correlation of `x` and `y` (`None` when either is constant).
pub fn correlation(x: &[f64], y: &[f64]) -> Option<f64> {
    let n = x.len() as f64;
    let (mx, my) = (x.iter().sum::<f64>() / n, y.iter().sum::<f64>() / n);
    let (mut sxy, mut sxx, mut syy) = (0.0, 0.0, 0.0);
    for (a, b) in x.iter().zip(y) {
        sxy += (a - mx) * (b - my);
        sxx += (a - mx).powi(2);
        syy += (b - my).powi(2);
    }
    if sxx <= f64::EPSILON * mx * mx * n || syy == 0.0 {
        return None;
    }
    Some(sxy / (sxx * syy).sqrt())
}

/// Run case `c` over the data loads `data` with `stage`, sustainer `sus`
/// (its gain replaced by the case's), `steps` time steps per cycle.
pub fn case(c: Case, data: &[f64], stage: &Stage, sus: &Sustainer, steps: usize) -> Row {
    let sus = Sustainer {
        gain: c.gain,
        ..*sus
    };
    let plan = Ballast::plan(c.ballast, data, stage, c.pick.vdd);
    let n = data.len() as f64;
    let mean_data = data.iter().sum::<f64>() / n;
    let mean_ballast = plan.loads.iter().map(|l| l.1).sum::<f64>() / n;
    let load = |c: f64| Load { c, tau: stage.tau };
    let d = Design::new(c.pick, (load(mean_data), load(mean_ballast)), c.qm);
    let r: Vec<Cycle> = run(&Plan {
        design: &d,
        tau: stage.tau,
        cycles: &plan.loads,
        sustainer: &sus,
        steps,
        drift_ppm: c.drift_ppm,
    });
    let w0 = stored_at_start(&d, c.drift_ppm);
    let acct = |eff| Account::of(&d, &r, w0, &sus, eff, &plan.enable);
    let mut worst: Vec<(usize, f64, f64)> = d.bank.harmonics().map(|k| (k, 0.0, 0.0)).collect();
    let mut amp1 = Vec::with_capacity(r.len());
    let mut waves = Vec::with_capacity(r.len());
    for cy in &r {
        let (w, per) = errors(&d, cy);
        waves.push(w);
        for (slot, (a, p)) in worst.iter_mut().zip(&per) {
            slot.1 = slot.1.max(a.abs());
            slot.2 = slot.2.max(p.abs());
        }
        amp1.push(per[0].0);
    }
    let max = |v: &[f64]| v.iter().copied().fold(0.0, f64::max);
    let m = sus.update_cycles.min(r.len());
    // the load over a cycle: the previous one until mid-cycle, then its own;
    // cycle-to-cycle changes, so a slow drift does not mask the following
    let seen: Vec<f64> = (0..data.len())
        .map(|i| 0.5 * (data[i] + data[i.saturating_sub(1)]))
        .collect();
    let diff = |v: &[f64]| v.windows(2).map(|w| w[1] - w[0]).collect::<Vec<f64>>();
    Row {
        case: c,
        account: (acct(sus.drive_eff.0), acct(sus.drive_eff.1)),
        enable: plan.enable.iter().sum(),
        bits: plan.bits,
        locked: r.iter().filter(|cy| locked(&d, cy)).count(),
        first_unlock: r.iter().position(|cy| !locked(&d, cy)),
        wave: max(&waves),
        open: max(&waves[..m]),
        last: max(&waves[r.len() - sus.controller.samples.min(r.len())..]),
        worst,
        follows: correlation(&diff(&seen), &diff(&amp1)),
        load_range: (
            data.iter().copied().fold(f64::INFINITY, f64::min),
            data.iter().copied().fold(0.0, f64::max),
        ),
    }
}

/// Every case of the report for `traces` traces (the first is the main
/// one).
pub fn cases(traces: usize) -> Vec<Case> {
    let mut v = Vec::new();
    for pick in PICKS {
        for end in End::ALL {
            for b in [Some(BALLAST), None] {
                v.push(Case::main(pick, end, b));
            }
        }
        // the end with the larger relative load range (high: 22.5%)
        let base = Case::main(pick, End::Hi, Some(BALLAST));
        for step in BALLAST_STEPS {
            let ballast = Some(Ballast { step });
            v.push(Case {
                kind: Kind::Bracket,
                ballast,
                ..base
            });
        }
        for b in DRIFT_BANDWIDTHS {
            for gain in [0.0, SUSTAINER.gain] {
                v.push(Case {
                    kind: Kind::Drift,
                    drift_ppm: drift_ppm(b),
                    gain,
                    ..base
                });
            }
        }
        for qm in [QModel::InverseK, QModel::ConstantFq] {
            v.push(Case {
                kind: Kind::QModels,
                qm,
                ..base
            });
        }
        for trace in 1..traces {
            v.push(Case {
                kind: Kind::Traces,
                trace,
                ..base
            });
        }
    }
    v
}

/// Run every case for the named traces of recorded classes, `cycles`
/// cycles of `per_cycle` steps each (threads through
/// `recant_meter::carry`, as many at a time as the host has threads; each
/// case is its own computation, so the rows do not depend on how many).
pub fn measure(
    traces: &[(String, Vec<&str>)],
    cycles: usize,
    per_cycle: usize,
) -> Result<Vec<Row>, String> {
    measure_cases(cases(traces.len()), traces, cycles, per_cycle)
}

/// Run only the cases [`crate::bank_eta_tsv::table`] can emit (not a ballast
/// bracket, and with a ballast), skipping the 22 discarded runs when only the
/// η table is needed (`recant-bank --tsv`).
pub fn measure_tsv(
    traces: &[(String, Vec<&str>)],
    cycles: usize,
    per_cycle: usize,
) -> Result<Vec<Row>, String> {
    let selected: Vec<Case> = cases(traces.len())
        .into_iter()
        .filter(|c| c.kind != Kind::Bracket && c.ballast.is_some())
        .collect();
    measure_cases(selected, traces, cycles, per_cycle)
}

/// Run `selected` cases for `traces`, `cycles` cycles of `per_cycle` steps.
fn measure_cases(
    selected: Vec<Case>,
    traces: &[(String, Vec<&str>)],
    cycles: usize,
    per_cycle: usize,
) -> Result<Vec<Row>, String> {
    let stage = Stage::of_data()?;
    let mut work = Vec::with_capacity(selected.len());
    for c in selected {
        let data = loads(&traces[c.trace].1, cycles, c.end, &stage)?;
        work.push((c, data));
    }
    let mut rows = Vec::new();
    let at_once = std::thread::available_parallelism().map_or(4, |n| n.get());
    for chunk in work.chunks(at_once) {
        std::thread::scope(|s| {
            let hs: Vec<_> = chunk
                .iter()
                .map(|(c, data)| {
                    let st = &stage;
                    s.spawn(recant_meter::carry(move || {
                        case(*c, data, st, &SUSTAINER, per_cycle)
                    }))
                })
                .collect();
            for h in hs {
                rows.push(h.join().expect("a case run"));
            }
        });
    }
    Ok(rows)
}

/// Over the main cases with the ballast (every end and driver efficiency):
/// the η range (#142 basis), the clock-loss-over-delivered range, and
/// whether every cycle of them held lock.
pub fn summary(rows: &[Row]) -> ((f64, f64), (f64, f64), bool) {
    let with: Vec<&Row> = rows
        .iter()
        .filter(|r| r.case.kind == Kind::Main && r.case.ballast.is_some())
        .collect();
    let range = |f: &dyn Fn(&Account) -> f64| {
        with.iter()
            .flat_map(|r| [f(&r.account.0), f(&r.account.1)])
            .fold((f64::INFINITY, f64::NEG_INFINITY), |(lo, hi), e| {
                (lo.min(e), hi.max(e))
            })
    };
    let all = with.iter().all(|r| r.all_locked());
    (
        range(&Account::eta),
        range(&Account::loss_per_delivered),
        all,
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn correlation_of_known_series() {
        let x = [1.0, 2.0, 3.0, 4.0];
        assert!((correlation(&x, &[2.0, 4.0, 6.0, 8.0]).unwrap() - 1.0).abs() < 1e-12);
        assert!((correlation(&x, &[4.0, 3.0, 2.0, 1.0]).unwrap() + 1.0).abs() < 1e-12);
        assert_eq!(correlation(&[2.0; 4], &x), None);
    }

    #[test]
    fn the_cases() {
        let c = cases(3);
        let count = |k: Kind| c.iter().filter(|x| x.kind == k).count();
        assert_eq!(count(Kind::Main), 8);
        assert_eq!(count(Kind::Bracket), 2 * BALLAST_STEPS.len());
        assert_eq!(count(Kind::Drift), 2 * 2 * DRIFT_BANDWIDTHS.len());
        assert_eq!(count(Kind::Traces), 4);
        assert!((drift_ppm(1.0) + 1e6 / Q).abs() < 1e-9);
    }

    #[test]
    fn measure_tsv_matches_measure_through_bank_eta_tsv_table() {
        let traces = vec![
            (
                "t0".to_string(),
                vec!["forward", "memory", "control", "uncompute"],
            ),
            ("t1".to_string(), vec!["forward", "forward", "uncompute"]),
        ];
        let names: Vec<String> = traces.iter().map(|(n, _)| n.clone()).collect();
        let full = measure(&traces, 4, 40).expect("full measure");
        let tsv = measure_tsv(&traces, 4, 40).expect("tsv measure");
        assert!(
            tsv.len() < full.len(),
            "measure_tsv must skip discarded cases"
        );
        let full_table = crate::bank_eta_tsv::table(&names, &full);
        let tsv_table = crate::bank_eta_tsv::table(&names, &tsv);
        assert_eq!(tsv_table, full_table);
        assert!(
            tsv_table.lines().filter(|l| !l.starts_with('#')).count() > 1,
            "expected at least one data row in bank_eta_tsv::table"
        );
    }
}
