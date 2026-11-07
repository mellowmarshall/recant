//! The measurement of issue #18's slice 3 and its report: the bank with
//! its sustainer, with and without ballast, over a recorded program's load
//! trace, at both picks and both ends of the class costs
//! ([`crate::bank_trace`]).

use crate::bank::{Design, Load, PICKS, Pick};
use crate::bank_lock::{
    AMP_MARGIN, Account, BALLAST, Ballast, COARSE_BALLAST, PHASE_MARGIN_DEG, SUSTAINER,
    WAVE_MARGIN, errors, locked,
};
use crate::bank_sim::{Cycle, Plan, run, stored_at_start};
use crate::bank_trace::{End, Stage, loads};

/// Cycles per run: four controller updates.
pub const CYCLES: usize = 4 * SUSTAINER.update_cycles;

/// Time steps per cycle.
pub const STEPS: usize = 256;

/// One run's case.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Case {
    /// The pick.
    pub pick: Pick,
    /// The class costs' end.
    pub end: End,
    /// The ballast (`None`: without).
    pub ballast: Option<Ballast>,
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
    /// Stages in the ballast's smallest group (0: none).
    pub lsb_stages: f64,
    /// Locked cycles.
    pub locked: usize,
    /// The first cycle out of lock (`None`: every cycle locked).
    pub first_unlock: Option<usize>,
    /// The largest wave error (fraction of the swing).
    pub wave: f64,
    /// Per harmonic: the largest |amplitude error| and |phase error|.
    pub worst: Vec<(usize, f64, f64)>,
    /// The largest wave error before the controller's first update (the
    /// bank and its feed-forward alone).
    pub open: f64,
    /// Correlation of the fundamental's amplitude error's change with the
    /// data load's change, cycle to cycle (`None`: a constant load).
    pub follows: Option<f64>,
    /// The data load's lowest and highest value, F.
    pub load_range: (f64, f64),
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

/// Run one case over the data loads `data` with `stage`, `steps` time
/// steps per cycle.
pub fn case(c: Case, data: &[f64], stage: &Stage, steps: usize) -> Row {
    let plan = Ballast::plan(c.ballast, data, stage, c.pick.vdd);
    let n = data.len() as f64;
    let mean_data = data.iter().sum::<f64>() / n;
    let mean_ballast = plan.loads.iter().map(|l| l.1).sum::<f64>() / n;
    let load = |c: f64| Load { c, tau: stage.tau };
    let d = Design::new(c.pick, (load(mean_data), load(mean_ballast)));
    let r: Vec<Cycle> = run(&Plan {
        design: &d,
        tau: stage.tau,
        cycles: &plan.loads,
        sustainer: &SUSTAINER,
        steps,
    });
    let w0 = stored_at_start(&d);
    let acct = |eff| Account::of(&d, &r, w0, &SUSTAINER, eff, &plan.enable);
    let mut worst: Vec<(usize, f64, f64)> = d.bank.harmonics().map(|k| (k, 0.0, 0.0)).collect();
    let mut wave = 0.0f64;
    let mut amp1 = Vec::with_capacity(r.len());
    for cy in &r {
        let (w, per) = errors(&d, cy);
        wave = wave.max(w);
        for (slot, (a, p)) in worst.iter_mut().zip(&per) {
            slot.1 = slot.1.max(a.abs());
            slot.2 = slot.2.max(p.abs());
        }
        amp1.push(per[0].0);
    }
    // the load over a cycle: the previous one until mid-cycle, then its own;
    // cycle-to-cycle changes, so a slow drift does not mask the following
    let seen: Vec<f64> = (0..data.len())
        .map(|i| 0.5 * (data[i] + data[i.saturating_sub(1)]))
        .collect();
    let diff = |v: &[f64]| v.windows(2).map(|w| w[1] - w[0]).collect::<Vec<f64>>();
    let open = r
        .iter()
        .take(SUSTAINER.update_cycles)
        .map(|cy| errors(&d, cy).0)
        .fold(0.0, f64::max);
    Row {
        case: c,
        account: (acct(SUSTAINER.drive_eff.0), acct(SUSTAINER.drive_eff.1)),
        enable: plan.enable.iter().sum(),
        lsb_stages: plan.lsb_stages,
        locked: r.iter().filter(|cy| locked(&d, cy)).count(),
        first_unlock: r.iter().position(|cy| !locked(&d, cy)),
        wave,
        worst,
        follows: correlation(&diff(&seen), &diff(&amp1)),
        open,
        load_range: (
            data.iter().copied().fold(f64::INFINITY, f64::min),
            data.iter().copied().fold(0.0, f64::max),
        ),
    }
}

/// Every case for the recorded classes `steps` over `cycles` cycles
/// (threads through `recant_meter::carry`, four at a time).
pub fn measure(steps: &[&str], cycles: usize, per_cycle: usize) -> Result<Vec<Row>, String> {
    let stage = Stage::of_data()?;
    let mut cases = Vec::new();
    for pick in PICKS {
        for end in End::ALL {
            for ballast in [Some(BALLAST), None] {
                cases.push((
                    Case { pick, end, ballast },
                    loads(steps, cycles, end, &stage)?,
                ));
            }
        }
        // the coarse ballast, at the end with the larger relative range
        let coarse = Some(COARSE_BALLAST);
        let end = End::Lo;
        cases.push((
            Case {
                pick,
                end,
                ballast: coarse,
            },
            loads(steps, cycles, end, &stage)?,
        ));
    }
    let mut rows = Vec::new();
    for chunk in cases.chunks(4) {
        std::thread::scope(|s| {
            let hs: Vec<_> = chunk
                .iter()
                .map(|(c, data)| {
                    let st = &stage;
                    s.spawn(recant_meter::carry(move || case(*c, data, st, per_cycle)))
                })
                .collect();
            for h in hs {
                rows.push(h.join().expect("a case run"));
            }
        });
    }
    Ok(rows)
}

/// The ballast's label.
fn ballast_name(b: Option<Ballast>) -> String {
    b.map_or("no".into(), |b| format!("{} bits", b.bits))
}

/// The measured η range over the cases with the ballast (every end and driver
/// efficiency), and whether every cycle of them held lock.
pub fn summary(rows: &[Row]) -> ((f64, f64), bool) {
    let with: Vec<&Row> = rows
        .iter()
        .filter(|r| r.case.ballast == Some(BALLAST))
        .collect();
    let etas = with
        .iter()
        .flat_map(|r| [r.account.0.eta(), r.account.1.eta()]);
    let range = etas.fold((f64::INFINITY, f64::NEG_INFINITY), |(lo, hi), e| {
        (lo.min(e), hi.max(e))
    });
    let all = with.iter().all(|r| r.locked == r.account.0.cycles);
    (range, all)
}

/// Percent of `x`.
fn pct(x: f64) -> String {
    format!("{:.3}", 100.0 * x)
}

/// The report: the trace's description `trace` and the rows.
pub fn markdown(trace: &str, rows: &[Row]) -> String {
    let ((lo, hi), all) = summary(rows);
    let mut s = format!(
        "# Resonator bank: lock and energy over a recorded load trace (#18, slice 3)\n\n\
         **With ballast: η {lo:.4}–{hi:.4} (#142 basis); lock {}.** {trace}\n\n\
         Lock margins: wave within {} % of the swing of the bank's own wave, every harmonic \
         within {} % amplitude and {PHASE_MARGIN_DEG}° phase. Sustainer update every {} cycles, \
         driver efficiency {}–{}, controller {:.1} pJ per update.\n\n",
        if all {
            "holds on every cycle"
        } else {
            "does NOT hold on every cycle"
        },
        pct(WAVE_MARGIN),
        pct(AMP_MARGIN),
        SUSTAINER.update_cycles,
        SUSTAINER.drive_eff.0,
        SUSTAINER.drive_eff.1,
        1e12 * SUSTAINER
            .controller
            .per_update(crate::bank::ORDER.div_ceil(2)),
    );
    s.push_str(
        "## Lock\n\n| pick | class costs | ballast | data load (pF) | locked cycles | first unlocked cycle \
         | worst wave before the first update / overall (% swing) | worst amplitude / phase per harmonic (% / °) | fundamental's \
         amplitude error change vs load change (correlation) |\n|---|---|---|---|---|---|---|---|---|\n",
    );
    for r in rows {
        let per: Vec<String> = r
            .worst
            .iter()
            .map(|(k, a, p)| format!("{k}: {} / {p:.3}", pct(*a)))
            .collect();
        s.push_str(&format!(
            "| {} | {} | {} | {:.2}–{:.2} | {} of {} | {} | {} / {} | {} | {} |\n",
            r.case.pick.name,
            r.case.end.name(),
            ballast_name(r.case.ballast),
            r.load_range.0 * 1e12,
            r.load_range.1 * 1e12,
            r.locked,
            r.account.0.cycles,
            r.first_unlock.map_or("none".into(), |c| c.to_string()),
            pct(r.open),
            pct(r.wave),
            per.join("; "),
            r.follows
                .map_or("constant load".into(), |c| format!("{c:.3}")),
        ));
    }
    s.push_str(
        "\n## Energy per cycle\n\nPer cycle, pJ (driver efficiency low / high where it matters). \
         Delivered / recovered: into and back out of the data load; cell: the logic's own \
         resistive loss. η = 1 − clock loss / (C_T V²), C_T = C₀ + mean data load (#142's basis).\n\n\
         | pick | class costs | ballast | delivered | recovered | cell | C_T V² | resonators | \
         driver | controller | ballast | load switching | clock loss | η | balance residual (of loss) |\n\
         |---|---|---|---|---|---|---|---|---|---|---|---|---|---|---|\n",
    );
    for r in rows {
        let (a, b) = (&r.account.0, &r.account.1);
        let pc = |x: f64| format!("{:.4}", 1e12 * x / a.cycles as f64);
        s.push_str(&format!(
            "| {} | {} | {} | {} | {} | {} | {} | {} | {} / {} | {} | {} | {} | {} / {} | {:.4} / {:.4} | {:.1e} |\n",
            r.case.pick.name,
            r.case.end.name(),
            ballast_name(r.case.ballast),
            pc(a.delivered),
            pc(a.recovered),
            pc(a.cell),
            pc(a.ct_v2 * a.cycles as f64),
            pc(a.res),
            pc(a.drive_loss),
            pc(b.drive_loss),
            pc(a.controller),
            pc(a.ballast),
            pc(a.shared),
            pc(a.clock_loss()),
            pc(b.clock_loss()),
            a.eta(),
            b.eta(),
            a.residual(r.enable) / a.clock_loss(),
        ));
    }
    s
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
}
