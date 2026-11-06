//! The break-even map of issue #130: whether S2LAL plus a real power-clock
//! supply beats CMOS at any reachable operating point (ramp time, supply,
//! inductor Q, transfer-gate size, gate drive). [`crate::breakeven_sweep`]
//! runs it (resumable through [`crate::s2lal_cache`]) and
//! [`crate::breakeven_report`] writes it (binary `recant-clockgen
//! --breakeven`).
//!
//! **A site** is one supply and ramp time ([`VDDS`] × [`RAMPS`]; the cycle
//! is ten ramps, [`crate::clocks::Timing`]). There the #88 buffer (LVT, TT,
//! buffer load) with ideal clocks costs `E` per operation and its clock
//! pair delivers `D`; the conventional inverter FO1, α = ¼, at the same
//! cycle time (its leakage over the cycle included, as in #88) costs
//! `CMOS`. A generator on a load of [`LOAD`] per rail drives
//! `LOAD / c_cell` buffers; its loss per buffer adds to `E`. The total
//! beats CMOS when it is lower, i.e. when the generator's efficiency is
//! above `1 − (CMOS − E) / D` ([`crate::s2lal_report_clocks::eta_break_even`]).
//!
//! **Generators.** The flying inductor of #105 with clamps of
//! [`CLAMPS`] and transfer gates of [`TRANSFER_FINS`], its transfer time
//! calibrated at every point, at [`QS`]. Three gate drives: ideal sources
//! (the bound for any drive that recovers the gate charge), the chains of
//! #105, and the resonant tank of [`crate::breakeven_gate`] (a circuit).
//!
//! **Fewest points.** At each site the transfer gates are swept at the
//! highest Q and the first clamp size only; the other Q and clamp size are
//! run at the best of them (by ideal and by chain drive; Q changes only
//! the inductor's series loss). A site where the cell alone costs at least
//! `CMOS` cannot break even and runs no generator. The resonant gate drive
//! is run where the ideal-drive efficiency is within [`RESONANT_SLACK`] of
//! break-even (it cannot beat ideal sources by more than the effect of its
//! slower gate edges), and at [`FORCED_RESONANT`] for every Q (the #105
//! point, 10⁴ fins).

use crate::breakeven_gate::TankRun;
use crate::clockgen_measure::GenRun;
use crate::clockgen_sweep::LOAD;
use crate::s2lal_bench::Outcome;
use crate::s2lal_report_clocks::eta_break_even;

/// Supplies, volts (LVT conducts down to 0.5 V, #86).
pub const VDDS: [f64; 3] = [0.5, 0.6, 0.7];

/// Ramp times, seconds.
pub const RAMPS: [f64; 6] = [1e-9, 2e-9, 3e-9, 5e-9, 10e-9, 20e-9];

/// Inductor quality factors, the highest first.
pub const QS: [f64; 2] = [100.0, 50.0];

/// Fins of each transfer-gate device.
pub const TRANSFER_FINS: [u32; 3] = [1000, 3000, 10000];

/// Fins of each clamp: the best of #105 at Q 50 with chain drive, the best
/// at Q 20, and smaller (smaller clamps cost less to drive and leak less,
/// but hold the rails less flat).
pub const CLAMPS: [u32; 3] = [1000, 300, 100];

/// How far below break-even the ideal-drive efficiency may be for the
/// resonant gate drive still to be run.
pub const RESONANT_SLACK: f64 = 0.01;

/// The largest tank inductance taken as practical on chip at the tank's
/// frequencies, henries (an estimate; see the report's realism section).
pub const ON_CHIP_L: f64 = 20e-9;

/// `pts` with only the tanks whose inductor is practical on chip
/// ([`ON_CHIP_L`]).
pub fn on_chip(pts: &[Point]) -> Vec<Point> {
    pts.iter()
        .map(|p| Point {
            tanks: p
                .tanks
                .iter()
                .filter(|t| t.inductance() <= ON_CHIP_L)
                .cloned()
                .collect(),
            ..p.clone()
        })
        .collect()
}

/// The most half periods a calibrated tank's on time may be.
pub const TANK_CAL_LIMIT: f64 = 3.0;

/// At the lowest-CMOS supply of each ramp, the resonant gate drive is also
/// run on every transfer-gate size whose lowest ideal-drive total is at
/// least this margin against that CMOS (the cross-supply comparison).
pub const FLOOR_SLACK: f64 = 0.8;

/// The resonant gate drive is always run here, at every Q: `(Vdd, ramp,
/// transfer fins)`.
pub const FORCED_RESONANT: (f64, f64, u32) = (0.7, 1e-9, 10000);

/// One site: supply and ramp, the cell with ideal clocks and the CMOS
/// baseline.
#[derive(Debug, Clone, PartialEq)]
pub struct Site {
    /// Supply, volts.
    pub vdd: f64,
    /// Ramp time, seconds.
    pub ramp: f64,
    /// The buffer with ideal clocks.
    pub cell: Outcome,
    /// CMOS FO1, α = ¼, per operation, joules.
    pub cmos: f64,
}

impl Site {
    /// The cell's energy per operation, joules.
    pub fn e(&self) -> f64 {
        self.cell.per_op()
    }

    /// The energy the clock pair delivers per operation, joules.
    pub fn d(&self) -> f64 {
        let p = crate::clockgen_run::PHASE;
        (self.cell.phases[p].delivered + self.cell.phases[p + 4].delivered) / self.cell.ops as f64
    }

    /// Buffers on one generator.
    pub fn buffers(&self) -> f64 {
        (LOAD / crate::clockgen_results::c_cell(&self.cell, self.vdd)).round()
    }

    /// The generator efficiency of break-even (`None`: the cell alone costs
    /// at least `CMOS`).
    pub fn eta_needed(&self) -> Option<f64> {
        (self.cmos > self.e()).then(|| eta_break_even(self.e(), self.d(), self.cmos))
    }

    /// The total per operation with a generator losing `loss` per cycle.
    pub fn total(&self, loss: f64) -> f64 {
        self.e() + loss / self.buffers()
    }
}

/// The gate drive of a point.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Drive {
    /// Ideal gate sources (net energy, about 0: the bound).
    Ideal,
    /// The tapered chains of #105.
    Chain,
    /// The resonant tank of [`crate::breakeven_gate`].
    Resonant,
}

impl Drive {
    /// A label.
    pub fn name(self) -> &'static str {
        match self {
            Drive::Ideal => "ideal",
            Drive::Chain => "chain",
            Drive::Resonant => "resonant",
        }
    }
}

/// The resonant gate drive of a point.
#[derive(Debug, Clone, PartialEq)]
pub struct Tank {
    /// The tank's half period, seconds.
    pub half: f64,
    /// Fins of the tank's transfer gate and of its clamps.
    pub fins: (u32, u32),
    /// The gate capacitance per gate it is sized for, farads.
    pub c_gate: f64,
    /// The tank's on time, calibrated in the generator, seconds.
    pub t_on: f64,
    /// The clock generator's calibrated on time with it, seconds.
    pub main_t_on: f64,
    /// The tank alone (calibrated): its loss per cycle with its own chains,
    /// joules.
    pub isolated_loss: f64,
    /// The clock generator with the tank (its pulses: clamps, then the
    /// tank's gates).
    pub run: GenRun,
    /// The tank in the generator.
    pub tank: TankRun,
    /// Chain energy per cycle of the generator's clamps and of the tank's
    /// own gates, joules.
    pub chains: (f64, f64),
}

impl Tank {
    /// The tank's loss per cycle: its supply's net and its chains, joules.
    pub fn loss(&self) -> f64 {
        self.tank.supply + self.chains.1
    }

    /// The generator's whole loss per cycle with the tank, joules.
    pub fn total_loss(&self) -> f64 {
        self.run.loss(self.chains.0) + self.tank.supply + self.chains.1
    }

    /// Whether the tank's calibration found its zero: an on time within
    /// [`TANK_CAL_LIMIT`] half periods (a failed one, without a zero in its
    /// window, falls back to a long on time and swings the gates back).
    pub fn calibrated(&self) -> bool {
        self.t_on <= TANK_CAL_LIMIT * self.half
    }

    /// The tank's inductance, henries.
    pub fn inductance(&self) -> f64 {
        let cell = crate::clockgen::Inductor {
            c_nom: self.c_gate,
            q: crate::breakeven_gate::TANK_Q,
            fins_t: self.fins.0,
            fins_c: self.fins.1,
            t_on: self.t_on,
        };
        cell.l(self.half)
    }

    /// The generator's efficiency with the tank.
    pub fn eta(&self) -> f64 {
        1.0 - self.total_loss() / self.run.circulated
    }
}

/// A flying-inductor point at a site.
#[derive(Debug, Clone, PartialEq)]
pub struct Point {
    /// The site's index in [`crate::breakeven_sweep::Results::sites`].
    pub site: usize,
    /// The inductor's Q.
    pub q: f64,
    /// Fins of each transfer-gate device.
    pub fins: u32,
    /// Fins of each clamp.
    pub clamps: u32,
    /// The calibrated transfer time, seconds.
    pub t_on: f64,
    /// The run with PWL gate sources.
    pub run: GenRun,
    /// The chains' gate energy per cycle, joules.
    pub gate_real: f64,
    /// The resonant gate drives run (one per tank half period).
    pub tanks: Vec<Tank>,
}

impl Point {
    /// The loss per cycle with gate drive `d` (`None`: not run), joules.
    pub fn loss(&self, d: Drive) -> Option<f64> {
        match d {
            Drive::Ideal => Some(self.run.loss(self.run.gate_ideal)),
            Drive::Chain => Some(self.run.loss(self.gate_real)),
            Drive::Resonant => self.best_tank().map(Tank::total_loss),
        }
    }

    /// The efficiency with gate drive `d`.
    pub fn eta(&self, d: Drive) -> Option<f64> {
        match d {
            Drive::Resonant => self.best_tank().map(Tank::eta),
            _ => self.loss(d).map(|l| 1.0 - l / self.run.circulated),
        }
    }

    /// The resonant drive of the lowest loss.
    pub fn best_tank(&self) -> Option<&Tank> {
        self.best_tank_by(|_| true)
    }

    /// The calibrated resonant drive of the lowest loss that passes `f`.
    pub fn best_tank_by(&self, f: impl Fn(&Tank) -> bool) -> Option<&Tank> {
        self.tanks
            .iter()
            .filter(|t| t.calibrated() && f(t))
            .min_by(|a, b| a.total_loss().total_cmp(&b.total_loss()))
    }
}

/// CMOS over the total: above 1 the S2LAL buffer and its supply use less.
pub fn margin(cmos: f64, total: f64) -> f64 {
    cmos / total
}

/// The point of `pts` with the lowest loss per cycle with drive `d` that
/// passes `f` (at one site, the lowest total per operation).
pub fn best(pts: &[Point], d: Drive, f: impl Fn(&Point) -> bool) -> Option<&Point> {
    pts.iter()
        .filter(|p| f(p) && p.loss(d).is_some())
        .min_by(|a, b| {
            a.loss(d)
                .unwrap_or(f64::MAX)
                .total_cmp(&b.loss(d).unwrap_or(f64::MAX))
        })
}

/// The inductor Q at which a total per operation of `hi` at `q_hi` and
/// `lo` at `q_lo` (the same point otherwise) reaches `cmos`, taking the
/// total as `a + b / Q` (the inductor's series loss is `∝ 1 / Q`); `None`
/// if the total does not fall with Q or never reaches `cmos`.
pub fn q_needed((q_hi, hi): (f64, f64), (q_lo, lo): (f64, f64), cmos: f64) -> Option<f64> {
    let b = (lo - hi) / (1.0 / q_lo - 1.0 / q_hi);
    let a = hi - b / q_hi;
    (b > 0.0 && cmos > a).then(|| b / (cmos - a))
}

/// The total per operation and the margin of `p` at `s` with drive `d`.
pub fn total(s: &Site, p: &Point, d: Drive) -> Option<(f64, f64)> {
    let t = s.total(p.loss(d)?);
    Some((t, margin(s.cmos, t)))
}

/// One candidate: its site, the point, the drive, the total and the margin
/// (against CMOS at its own supply).
pub type Best<'a> = (&'a Site, &'a Point, Drive, f64, f64);

/// Every point that passes `f` with each of `drives` it has.
fn candidates<'a>(
    sites: &'a [Site],
    pts: &'a [Point],
    drives: &'a [Drive],
    f: impl Fn(&Point) -> bool + 'a,
) -> impl Iterator<Item = Best<'a>> + 'a {
    pts.iter().filter(move |p| f(p)).flat_map(move |p| {
        drives.iter().filter_map(move |&d| {
            let s = &sites[p.site];
            total(s, p, d).map(|(t, m)| (s, p, d, t, m))
        })
    })
}

/// The real drives (circuits): chain and resonant.
pub const REAL: [Drive; 2] = [Drive::Chain, Drive::Resonant];

/// The best of the points that pass `f` with a real drive, by margin
/// against CMOS at the same supply.
pub fn best_real<'a>(
    sites: &'a [Site],
    pts: &'a [Point],
    f: impl Fn(&Point) -> bool + 'a,
) -> Option<Best<'a>> {
    candidates(sites, pts, &REAL, f).max_by(|a, b| a.4.total_cmp(&b.4))
}

/// The point that passes `f` with the lowest total per operation with one
/// of `drives`, at any supply (for the comparison with CMOS at another
/// supply).
pub fn lowest_total<'a>(
    sites: &'a [Site],
    pts: &'a [Point],
    drives: &'a [Drive],
    f: impl Fn(&Point) -> bool + 'a,
) -> Option<Best<'a>> {
    candidates(sites, pts, drives, f).min_by(|a, b| a.3.total_cmp(&b.3))
}

/// The lowest CMOS energy per operation over the sites at `ramp` (the same
/// cycle time at every supply), and its site.
pub fn cmos_floor(sites: &[Site], ramp: f64) -> Option<&Site> {
    sites
        .iter()
        .filter(|s| s.ramp == ramp)
        .min_by(|a, b| a.cmos.total_cmp(&b.cmos))
}

/// Whether the resonant drive is worth running for a point of ideal-drive
/// efficiency `eta_ideal` at a site that needs `needed`.
pub fn worth_resonant(eta_ideal: f64, needed: Option<f64>) -> bool {
    needed.is_some_and(|n| eta_ideal >= n - RESONANT_SLACK)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::energy::Flow;

    fn run(circulated: f64, supply: f64, gate_ideal: f64) -> GenRun {
        GenRun {
            circulated,
            load_net: 0.0,
            supply,
            gate_ideal,
            tanks: 0.0,
            hold_dev: 0.0,
            input_rms: 0.0,
            residual: 0.0,
            ramp: 0.0,
            i_zero: 0.0,
            r_loss: 0.0,
            switch_loss: 0.0,
            pulses: Vec::new(),
        }
    }

    fn site(e: f64, d_rail: f64, cmos: f64) -> Site {
        let f = |d: f64, r: f64| Flow {
            delivered: d,
            returned: r,
        };
        // one op; the pair delivers d_rail per rail and dissipates e
        let mut phases = vec![f(0.0, 0.0); 8];
        phases[1] = f(d_rail, d_rail - e);
        phases[5] = f(d_rail, d_rail);
        Site {
            vdd: 0.7,
            ramp: 1e-9,
            cell: Outcome {
                ops: 1,
                phases,
                data: f(0.0, 0.0),
                supply: f(0.0, 0.0),
                clamps: f(0.0, 0.0),
                swing_error: 0.0,
                worst: String::new(),
                track: None,
                devices: None,
                loads: 0.0,
                transistors: 0,
                points: 0,
            },
            cmos,
        }
    }

    #[test]
    fn site_break_even() {
        // E 10, D 200, CMOS 40: break-even at 1 − 30/200
        let s = site(10e-18, 100e-18, 40e-18);
        assert!((s.e() - 10e-18).abs() < 1e-30 && (s.d() - 200e-18).abs() < 1e-30);
        assert!((s.eta_needed().unwrap() - 0.85).abs() < 1e-12);
        // c_cell = D / V²: the generator's load holds LOAD / c_cell buffers
        assert_eq!(s.buffers(), (LOAD * 0.49 / 200e-18).round());
        // a generator at exactly break-even makes the total equal CMOS
        let loss = 0.15 * 200e-18 * s.buffers();
        assert!((s.total(loss) - 40e-18).abs() < 1e-21);
        assert!(site(50e-18, 100e-18, 40e-18).eta_needed().is_none());
        assert!((margin(40.0, 50.0) - 0.8).abs() < 1e-15);
    }

    #[test]
    fn drives_and_choices() {
        let p = |fins, supply| Point {
            site: 0,
            q: 100.0,
            fins,
            clamps: 1000,
            t_on: 1e-9,
            run: run(10.0, supply, 0.1),
            gate_real: 0.5,
            tanks: Vec::new(),
        };
        let a = p(1000, 1.0);
        assert_eq!(a.loss(Drive::Ideal), Some(1.1));
        assert!((a.eta(Drive::Chain).unwrap() - 0.85).abs() < 1e-12);
        assert_eq!(a.eta(Drive::Resonant), None);
        let mut b = p(3000, 0.8);
        let tank = |supply: f64| Tank {
            half: 1e-10,
            fins: (300, 300),
            c_gate: 1e-13,
            t_on: 1e-10,
            main_t_on: 1e-9,
            isolated_loss: 0.2,
            run: run(10.0, 0.8, 0.0),
            tank: TankRun {
                supply,
                r_loss: 0.0,
                i_zero: 0.0,
                edge: 0.0,
                mid: 0.0,
                pulses: Vec::new(),
            },
            chains: (0.05, 0.1),
        };
        b.tanks = vec![tank(0.3), tank(0.1)];
        let t = b.best_tank().unwrap();
        assert!((t.loss() - 0.2).abs() < 1e-12 && (t.total_loss() - 1.05).abs() < 1e-12);
        let pts = [a, b];
        assert_eq!(best(&pts, Drive::Ideal, |_| true).unwrap().fins, 3000);
        assert_eq!(best(&pts, Drive::Resonant, |_| true).unwrap().fins, 3000);
        assert_eq!(
            best(&pts, Drive::Chain, |p| p.fins == 1000).unwrap().fins,
            1000
        );
        assert!(worth_resonant(0.86, Some(0.865)) && !worth_resonant(0.85, Some(0.865)));
        assert!(!worth_resonant(0.99, None));
        let sites = [site(10e-18, 100e-18, 40e-18), site(5e-18, 100e-18, 30e-18)];
        assert_eq!(cmos_floor(&sites, 1e-9).map(|s| s.cmos), Some(30e-18));
        assert!(cmos_floor(&sites, 2e-9).is_none());
        // by margin at its own supply against by lowest total at any supply:
        // c, at the site of the cheaper CMOS, loses 90% of b's resonant
        // loss (lower total, lower margin)
        let mut c = pts[1].clone();
        (c.site, c.tanks, c.run.supply) = (1, Vec::new(), 0.445);
        let all = [pts[0].clone(), pts[1].clone(), c];
        let by_margin = best_real(&sites, &all, |_| true).unwrap();
        let by_total = lowest_total(&sites, &all, &REAL, |_| true).unwrap();
        assert_eq!((by_margin.1.site, by_margin.2), (0, Drive::Resonant));
        assert_eq!((by_total.1.site, by_total.2), (1, Drive::Chain));
        assert!(by_total.3 < by_margin.3 && by_total.4 < by_margin.4);
        // a tank whose calibration failed is not used
        let mut d = pts[1].clone();
        d.tanks[1].t_on = 10.0 * d.tanks[1].half;
        assert!((d.best_tank().unwrap().total_loss() - 1.25).abs() < 1e-12);
        let (_, bp, bd, _, m) = best_real(&sites, &pts, |_| true).unwrap();
        assert_eq!((bp.fins, bd), (3000, Drive::Resonant));
        assert!((m - total(&sites[0], bp, bd).unwrap().1).abs() < 1e-15);
        // a + b / Q with a = 30, b = 500: 35 at Q 100, 40 at Q 50; 38 at Q 62.5
        let q = q_needed((100.0, 35.0), (50.0, 40.0), 38.0).unwrap();
        assert!((q - 62.5).abs() < 1e-9);
        assert_eq!(q_needed((100.0, 35.0), (50.0, 40.0), 29.0), None);
        assert_eq!(q_needed((100.0, 40.0), (50.0, 35.0), 38.0), None);
    }
}
