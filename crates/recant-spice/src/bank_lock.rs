//! Sustaining, lock and ballast of one phase's bank (issue #18, slice 3).
//!
//! **Sustainer.** Per harmonic, a current injected at the rail node,
//! `Re{J_k e^{jkθ}}`, set by a phase-locked amplitude/phase controller: a
//! feed-forward term, the node's admittance at `kω` (the trim's model)
//! times the target phasor, so the sustainer replaces exactly the bank's
//! and the load's losses; plus an integral term updated every
//! [`Sustainer::update_cycles`] cycles, `J_k ← J_k (1 + g (T_k/V̂_k − 1))`:
//! each harmonic's node response is linear in its current, so `J_k/V̂_k` is
//! the node's admittance as measured, and a gain of 1 would put the next
//! interval on target once the bank has settled (the interval is longer
//! than its envelope time). The trim's model gives only the start. The
//! estimate `V̂_k` is the one the controller's energy model pays for:
//! [`Controller::samples`] samples of the node in the interval's last `S`
//! cycles, once the bank has settled, sample `j` in cycle `M − S + j` at
//! phase `2πj/S` (equivalent-time sampling), and `V̂_k = (2/S) Σ_j v_j e^{−jkθ_j}` (exact for harmonics
//! below `S/2`). The reference (the clock's phase) is ideal. Under drift
//! ([`crate::bank_sim::Plan::drift_ppm`]) the plant differs from the trim's
//! model, and only the loop corrects it.
//!
//! **The sustainer's energy.** The driver delivers the net energy it puts
//! into the node at efficiency [`Sustainer::drive_eff`] (#142's 50–80%
//! row: driver loss on the replaced energy only). The controller spends,
//! per update, one conversion per sample, `FOM_W · 2^bits` each (a Walden
//! figure of merit), and one multiply-accumulate per sample and quadrature
//! per harmonic ([`Controller::per_update`]).
//!
//! **Ballast.** Dummy 2LAL stages in binary-weighted groups on the rail,
//! each enabled per cycle so that the data load plus the ballast is the
//! trace's highest load, to the nearest [`Ballast::step`] stages. A
//! ballast stage costs its own resistive loss (simulated, the same branch
//! as the data load) and its enable's gate charge, `½ c_gate V²` per edge
//! of each stage whose group toggles ([`Ballast::plan`]).
//!
//! **Lock.** A cycle is locked when the node stays within
//! [`WAVE_MARGIN`] of the bank's own wave (the tracking check follows the
//! bank's own edges, owner decision on #274) and every harmonic's phasor is
//! within [`PHASE_MARGIN_DEG`] and [`AMP_MARGIN`] of its target.

use crate::bank::{Cx, Design};
use crate::bank_sim::{Cycle, Loads};
use crate::bank_trace::Stage;

/// The largest distance from the bank's own wave, fraction of the swing:
/// #274's adiabatic-rule level of the plain bank (1.1% of Vdd), the
/// deviation the picks were shown to hold with.
pub const WAVE_MARGIN: f64 = 0.011;

/// The largest phase error per harmonic, degrees of that harmonic: #269's
/// smallest measured error step (2° on the 3rd harmonic raised ΔE/D from
/// 6.4 to 7.8%).
pub const PHASE_MARGIN_DEG: f64 = 2.0;

/// The largest amplitude error per harmonic (the same 2%).
pub const AMP_MARGIN: f64 = 0.02;

/// The controller's energy model.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Controller {
    /// Samples of the node per update (equivalent-time, one per cycle at
    /// the interval's end).
    pub samples: usize,
    /// Converter resolution, bits.
    pub bits: u32,
    /// Walden figure of merit, J per conversion step: 5 fJ, five times the
    /// best low-rate converters of the Murmann ADC survey (about 1 fJ) [I].
    pub fom_w: f64,
    /// One 16-bit multiply-accumulate, J: 1 pJ, between Horowitz's 45 nm
    /// 8-bit (0.2 pJ) and 32-bit (3.1 pJ) multiplies (ISSCC 2014) [I].
    pub mac: f64,
}

impl Controller {
    /// Energy per update for `harmonics` harmonics, J.
    pub fn per_update(&self, harmonics: usize) -> f64 {
        let conv = self.samples as f64 * self.fom_w * 2f64.powi(self.bits as i32);
        let macs = (2 * harmonics * self.samples) as f64 * self.mac;
        conv + macs
    }
}

/// The sustainer.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Sustainer {
    /// Cycles between controller updates.
    pub update_cycles: usize,
    /// Integral gain per update.
    pub gain: f64,
    /// Driver efficiency range (#142).
    pub drive_eff: (f64, f64),
    /// The controller's energy model.
    pub controller: Controller,
}

/// The sustainer of the measurements. The update interval is over three
/// of the bank's slowest envelope times (the fundamental's, about 1200
/// cycles), so each estimate sees a settled bank and a gain of 1 lands near
/// the target in one update; 4 samples per harmonic per update. Driver efficiency 0.5–0.8 is
/// #142's [I] row.
pub const SUSTAINER: Sustainer = Sustainer {
    update_cycles: 4096,
    gain: 1.0,
    drive_eff: (0.5, 0.8),
    controller: Controller {
        samples: 20,
        bits: 10,
        fom_w: 5e-15,
        mac: 1e-12,
    },
};

/// The controller's running state.
pub struct Ctl {
    j: Vec<Cx>,
    t: Vec<Cx>,
    gain: f64,
    every: usize,
    count: usize,
    taken: Vec<(f64, f64)>,
}

impl Sustainer {
    /// The controller at the start: the feed-forward currents.
    pub fn start(&self, d: &Design) -> Ctl {
        let y: Vec<Cx> = d
            .bank
            .harmonics()
            .map(|k| d.node_y(d.w(k), d.trim))
            .collect();
        let t: Vec<Cx> = d.bank.harmonics().map(|k| d.target(k)).collect();
        Ctl {
            j: y.iter().zip(&t).map(|(y, t)| *y * *t).collect(),
            t,
            gain: self.gain,
            every: self.update_cycles,
            count: self.controller.samples,
            taken: Vec::with_capacity(self.controller.samples),
        }
    }

    /// The controller's energy per cycle for `harmonics` harmonics, J.
    pub fn controller_per_cycle(&self, harmonics: usize) -> f64 {
        self.controller.per_update(harmonics) / self.update_cycles as f64
    }
}

impl Ctl {
    /// The cosine and sine coefficients of harmonic number `hk`.
    pub fn coefficients(&self, hk: usize) -> (f64, f64) {
        (self.j[hk].re, -self.j[hk].im)
    }

    /// The injected current at cycle phase `theta`.
    pub fn current(&self, harmonics: &[usize], theta: f64) -> f64 {
        harmonics
            .iter()
            .enumerate()
            .map(|(hk, &k)| {
                let (a, b) = self.coefficients(hk);
                a * (k as f64 * theta).cos() + b * (k as f64 * theta).sin()
            })
            .sum()
    }

    /// The sample index taken at step `s` of `steps` in cycle `cycle` of
    /// the run, if any (module notes).
    pub fn sample_at(&self, cycle: usize, s: usize, steps: usize) -> Option<usize> {
        let (m, n) = (self.every, self.count);
        let c = cycle % m;
        let j = (c + n).checked_sub(m)?;
        (s == j * steps / n).then_some(j)
    }

    /// Record the node voltage `v` at sample `j`.
    pub fn record(&mut self, j: usize, v: f64) {
        self.taken
            .push((2.0 * std::f64::consts::PI * j as f64 / self.count as f64, v));
    }

    /// The interval's estimate of harmonic `k`'s phasor.
    pub fn estimate(&self, k: usize) -> Cx {
        let n = self.taken.len() as f64;
        self.taken.iter().fold(Cx::default(), |a, (th, v)| {
            a + Cx::polar(2.0 * v / n, -(k as f64) * th)
        })
    }

    /// One update at an interval's end for bank `d`: the step from the
    /// interval's estimate, through the measured admittance.
    pub fn update(&mut self, d: &Design) {
        assert_eq!(self.taken.len(), self.count, "one estimate per interval");
        for (hk, k) in d.bank.harmonics().enumerate() {
            let v = self.estimate(k);
            let ratio = self.t[hk] / v - Cx::new(1.0, 0.0);
            self.j[hk] = self.j[hk] + (self.j[hk] * ratio).scale(self.gain);
        }
        self.taken.clear();
    }
}

/// The ballast.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Ballast {
    /// Stages in its smallest group (its resolution).
    pub step: u32,
}

/// The ballast of the measurements: one stage per step, so the total load
/// is exact. That relies on the model's loads being whole numbers of
/// identical stages ([`crate::bank_trace::loads`]); a real ballast depends
/// on how well its dummy stages match the data stages.
pub const BALLAST: Ballast = Ballast { step: 1 };

/// The ballast steps of the tolerance bracket, stages.
pub const STEPS: [u32; 9] = [1, 2, 4, 8, 16, 32, 64, 128, 256];

/// A ballast plan: the loads of each cycle and the enable energy.
#[derive(Debug, Clone, PartialEq)]
pub struct Planned {
    /// Data load and ballast of each cycle, F.
    pub loads: Vec<Loads>,
    /// Enable energy of each cycle, J.
    pub enable: Vec<f64>,
    /// Binary-weighted groups needed for the range.
    pub bits: u32,
}

impl Ballast {
    /// The plan for the data loads `data` with stage `s` at swing `vdd`
    /// (`None`: no ballast).
    pub fn plan(b: Option<Ballast>, data: &[f64], s: &Stage, vdd: f64) -> Planned {
        let Some(b) = b else {
            return Planned {
                loads: data.iter().map(|&c| (c, 0.0)).collect(),
                enable: vec![0.0; data.len()],
                bits: 0,
            };
        };
        let hi = data.iter().copied().fold(0.0, f64::max);
        let lsb = f64::from(b.step) * s.c;
        let mut code = 0u64;
        let mut top = 0u64;
        let mut loads = Vec::with_capacity(data.len());
        let mut enable = Vec::with_capacity(data.len());
        for &c in data {
            let next = ((hi - c) / lsb).round() as u64;
            let toggled = (0..64)
                .filter(|g| (code ^ next) >> g & 1 == 1)
                .map(|g| (1u64 << g) as f64 * f64::from(b.step))
                .sum::<f64>();
            enable.push(toggled * 0.5 * s.c_gate * vdd * vdd);
            loads.push((c, next as f64 * lsb));
            top = top.max(next);
            code = next;
        }
        Planned {
            loads,
            enable,
            bits: 64 - top.leading_zeros(),
        }
    }
}

/// The lock errors of one cycle: the largest wave error (fraction of the
/// swing) and per harmonic the amplitude error (fraction) and phase error
/// (degrees of the harmonic).
pub fn errors(d: &Design, c: &Cycle) -> (f64, Vec<(f64, f64)>) {
    let per =
        c.v.iter()
            .zip(d.bank.harmonics())
            .map(|(v, k)| {
                let t = d.target(k);
                let r = *v / t;
                (r.abs() - 1.0, r.arg().to_degrees())
            })
            .collect();
    (c.wave_err / d.pick.vdd, per)
}

/// Whether cycle `c` is locked.
pub fn locked(d: &Design, c: &Cycle) -> bool {
    let (w, per) = errors(d, c);
    w <= WAVE_MARGIN
        && per
            .iter()
            .all(|(a, p)| a.abs() <= AMP_MARGIN && p.abs() <= PHASE_MARGIN_DEG)
}

/// The energy account of a run, totals over its cycles, J.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct Account {
    /// Cycles.
    pub cycles: usize,
    /// Energy into the data load while it took energy.
    pub delivered: f64,
    /// Energy back from the data load.
    pub recovered: f64,
    /// The logic's own resistive loss.
    pub cell: f64,
    /// Motional loss.
    pub res: f64,
    /// Net energy the sustainer put in.
    pub sustained: f64,
    /// The driver's loss on it.
    pub drive_loss: f64,
    /// The controller's energy.
    pub controller: f64,
    /// Ballast: resistive loss and enable energy.
    pub ballast: f64,
    /// Charge sharing at the load changes (data load and ballast).
    pub shared: f64,
    /// Stored energy at the end minus at the start.
    pub stored_change: f64,
    /// `C_T V²` per cycle, `C_T` the bank's `C₀` plus the mean data load.
    pub ct_v2: f64,
}

impl Account {
    /// The account of `run` (started from `stored0`) with driver
    /// efficiency `eff` and the ballast plan's enable energy.
    pub fn of(
        d: &Design,
        run: &[Cycle],
        stored0: f64,
        s: &Sustainer,
        eff: f64,
        enable: &[f64],
    ) -> Account {
        let mut a = Account {
            cycles: run.len(),
            ..Account::default()
        };
        let mut mean_load = 0.0;
        for (c, en) in run.iter().zip(enable) {
            a.delivered += c.delivered;
            a.recovered += c.recovered;
            a.cell += c.cell;
            a.res += c.res;
            a.sustained += c.sustained;
            a.drive_loss += (1.0 / eff - 1.0) * c.sustained.abs();
            a.ballast += c.ballast_rc + en;
            a.shared += c.shared;
            mean_load += c.loads.0 / run.len() as f64;
        }
        a.controller = s.controller_per_cycle(d.res.len()) * run.len() as f64;
        a.stored_change = run.last().map_or(0.0, |c| c.stored) - stored0;
        a.ct_v2 = (d.c0() + mean_load) * d.pick.vdd * d.pick.vdd;
        a
    }

    /// The clock's losses: bank, sustainer (driver and controller),
    /// ballast and the data load's charge sharing.
    pub fn clock_loss(&self) -> f64 {
        self.res + self.drive_loss + self.controller + self.ballast + self.shared
    }

    /// Clock loss over the energy delivered to the logic (the second basis).
    pub fn loss_per_delivered(&self) -> f64 {
        self.clock_loss() / self.delivered
    }

    /// η on #142's basis: 1 − clock loss / (`C_T V²` per cycle).
    pub fn eta(&self) -> f64 {
        1.0 - self.clock_loss() / (self.ct_v2 * self.cycles as f64)
    }

    /// Energy supplied from outside: the driver's input, the controller and
    /// the ballast's enables.
    pub fn supplied(&self, enable: f64) -> f64 {
        self.sustained + self.drive_loss + self.controller + enable
    }

    /// The balance residual: supplied minus every loss minus the stored
    /// change, J (zero but for the numerics).
    pub fn residual(&self, enable: f64) -> f64 {
        self.supplied(enable) - self.clock_loss() - self.cell - self.stored_change
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::bank::{C_REF, Load, PICKS, QModel};
    use crate::bank_sim::{Plan, run, stored_at_start};

    fn bank(pick: usize) -> (Stage, Design) {
        let s = Stage::of_data().expect("stage");
        let data = Load {
            c: C_REF,
            tau: s.tau,
        };
        let none = Load { c: 0.0, tau: s.tau };
        (s, Design::new(PICKS[pick], (data, none), QModel::Equal))
    }

    fn constant(
        d: &Design,
        s: &Stage,
        sus: &Sustainer,
        cycles: usize,
        steps: usize,
        drift: f64,
    ) -> Vec<Cycle> {
        let loads = vec![(C_REF, 0.0); cycles];
        run(&Plan {
            design: d,
            tau: s.tau,
            cycles: &loads,
            sustainer: sus,
            steps,
            drift_ppm: drift,
        })
    }

    fn check_constant_load(cycles: usize, steps: usize, update_cycles: usize) {
        let (s, d) = bank(0);
        let sus = Sustainer {
            update_cycles,
            ..SUSTAINER
        };
        let r = constant(&d, &s, &sus, cycles, steps, 0.0);
        let a = Account::of(
            &d,
            &r,
            stored_at_start(&d, 0.0),
            &sus,
            0.8,
            &vec![0.0; r.len()],
        );
        // supplied = every loss + the stored change; the sustainer's own
        // energy (driver and controller) is a clock loss
        assert!(a.residual(0.0).abs() < 1e-6 * a.clock_loss(), "{a:?}");
        let ctl = sus.controller_per_cycle(d.res.len()) * a.cycles as f64;
        assert!((a.controller - ctl).abs() < 1e-24 && a.controller > 0.0);
        assert!((a.drive_loss - 0.25 * a.sustained).abs() < 1e-6 * a.drive_loss);
        let parts = a.res + a.drive_loss + a.controller + a.ballast + a.shared;
        assert!((a.clock_loss() - parts).abs() < 1e-24);
        // the controller of the parts: 20 conversions of 5 fJ × 2^10 and 200
        // multiply-accumulates of 1 pJ
        assert!(
            (SUSTAINER.controller.per_update(5) - (20.0 * 5e-15 * 1024.0 + 200e-12)).abs() < 1e-18
        );
        // the bank alone loses about 0.5% of C_T V² per cycle here
        let res = a.res / (a.ct_v2 * a.cycles as f64);
        assert!(res > 0.004 && res < 0.0055, "{res}");
        assert!(r.iter().all(|c| locked(&d, c)));
        assert_eq!(
            r.iter().filter(|c| c.updated).count(),
            cycles / update_cycles
        );
    }

    #[test]
    fn constant_load_holds_lock_and_balances_sample() {
        check_constant_load(64, 40, 32);
    }

    #[test]
    #[ignore = "tier2"]
    fn tier2_constant_load_holds_lock_and_balances() {
        let _budget = recant_meter::budget!();
        check_constant_load(300, 320, 64);
    }

    #[test]
    fn the_estimator_takes_its_costed_samples() {
        let (_, d) = bank(1);
        let mut ctl = SUSTAINER.start(&d);
        let steps = 80;
        // one sample per index per interval, at its phase
        let mut seen = vec![0; SUSTAINER.controller.samples];
        for cycle in 0..SUSTAINER.update_cycles {
            for s in 0..steps {
                if let Some(j) = ctl.sample_at(cycle, s, steps) {
                    seen[j] += 1;
                    let th = 2.0 * std::f64::consts::PI * s as f64 / steps as f64;
                    ctl.record(j, d.pick.vdd / 2.0 + 0.1 * (3.0 * th + 0.4).cos());
                }
            }
        }
        assert!(seen.iter().all(|n| *n == 1), "{seen:?}");
        let e = ctl.estimate(3);
        assert!((e.abs() - 0.1).abs() < 1e-12 && (e.arg() - 0.4).abs() < 1e-12);
        assert!(ctl.estimate(1).abs() < 1e-12);
    }

    #[test]
    fn the_loop_beats_feed_forward_under_drift() {
        // every resonance half a bandwidth low: the feed-forward alone leaves
        // a large error; the loop locks it again within the run
        let (s, d) = bank(1);
        let drift = -0.5e6 / crate::bank::Q;
        let sus = SUSTAINER;
        let last = |gain: f64| {
            let sus = Sustainer { gain, ..sus };
            let r = constant(&d, &s, &sus, 4 * sus.update_cycles, 20, drift);
            let a = Account::of(
                &d,
                &r,
                stored_at_start(&d, drift),
                &sus,
                0.8,
                &vec![0.0; r.len()],
            );
            assert!(a.residual(0.0).abs() < 1e-6 * a.clock_loss(), "{a:?}");
            r[r.len() - sus.controller.samples..]
                .iter()
                .map(|c| errors(&d, c).0)
                .fold(0.0, f64::max)
        };
        let (open, closed) = (last(0.0), last(SUSTAINER.gain));
        println!(
            "drift: settled wave error (the last 20 cycles) gain 0 {open:.5}, gain 1 {closed:.5}"
        );
        assert!(
            open > WAVE_MARGIN && closed < WAVE_MARGIN,
            "{open} {closed}"
        );
    }

    #[test]
    fn ballast_plan_steps() {
        let s = Stage::of_data().expect("stage");
        let data: Vec<f64> = [100.0, 104.0, 100.0, 107.0]
            .iter()
            .map(|n| n * s.c)
            .collect();
        let p = Ballast::plan(Some(Ballast { step: 1 }), &data, &s, 0.7);
        // exact: the total is the highest load every cycle
        assert!(
            p.loads
                .iter()
                .all(|l| ((l.0 + l.1) / s.c - 107.0).abs() < 1e-9)
        );
        assert_eq!(p.bits, 3);
        // the enables of every toggled stage
        let edge = 0.5 * s.c_gate * 0.49;
        assert!((p.enable[0] - 7.0 * edge).abs() < 1e-24);
        // codes 7 → 3: the 4-stage group toggles
        assert!((p.enable[1] - 4.0 * edge).abs() < 1e-24);
        let coarse = Ballast::plan(Some(Ballast { step: 4 }), &data, &s, 0.7);
        assert!(
            coarse
                .loads
                .iter()
                .all(|l| ((l.0 + l.1) / s.c - 107.0).abs() <= 2.0 + 1e-9)
        );
        let none = Ballast::plan(None, &data, &s, 0.7);
        assert!(none.loads.iter().all(|l| l.1 == 0.0) && none.enable.iter().all(|e| *e == 0.0));
    }
}
