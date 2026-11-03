//! The results of the power-clock experiments of issue #105
//! ([`crate::clockgen_sweep`]): the rail perturbations of experiment 1, the
//! generator points, the buffer runs on generators, and the two reductions
//! the report needs (the flatness spec and the real gate drive energy).

use crate::clockgen::Generator;
use crate::clockgen_measure::{GenRun, Pulse};
use crate::clockgen_run::Chain;
use crate::clockgen_wave::Perturb;
use crate::clocks::TICKS;
use crate::s2lal_bench::Outcome;

/// The rail perturbations of experiment 1 (the buffer is on `φ_1`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    /// `φ̂_1`'s inactive (low) level raised.
    HatInactive,
    /// `φ̌_1`'s inactive (high) level lowered.
    CupInactive,
    /// `φ̂_1`'s active (high) level lowered.
    HatActive,
    /// `φ̌_1`'s active (low) level raised.
    CupActive,
    /// A ripple on both flats of `φ̂_1`.
    HatRipple,
}

impl Kind {
    /// All kinds.
    pub const ALL: [Kind; 5] = [
        Kind::HatInactive,
        Kind::CupInactive,
        Kind::HatActive,
        Kind::CupActive,
        Kind::HatRipple,
    ];

    /// A label.
    pub fn name(self) -> &'static str {
        match self {
            Kind::HatInactive => "φ̂1 inactive (low) level +ΔV",
            Kind::CupInactive => "φ̌1 inactive (high) level −ΔV",
            Kind::HatActive => "φ̂1 active (high) level −ΔV",
            Kind::CupActive => "φ̌1 active (low) level +ΔV",
            Kind::HatRipple => "φ̂1 ripple ±ΔV on both flats",
        }
    }

    /// The perturbation of size `dv`.
    pub fn perturb(self, dv: f64) -> Perturb {
        let (hat, cup) = (crate::s2lal::ACT, crate::s2lal::ACT + TICKS / 2);
        let p = |phase, low, high, ripple| Perturb {
            phase,
            low,
            high,
            ripple,
        };
        match self {
            Kind::HatInactive => p(hat, dv, 0.0, 0.0),
            Kind::CupInactive => p(cup, 0.0, -dv, 0.0),
            Kind::HatActive => p(hat, 0.0, -dv, 0.0),
            Kind::CupActive => p(cup, dv, 0.0, 0.0),
            Kind::HatRipple => p(hat, 0.0, 0.0, dv),
        }
    }
}

/// One generator point.
#[derive(Debug, Clone, PartialEq)]
pub struct GenPoint {
    /// The generator (the flying inductor calibrated).
    pub generator: Generator,
    /// The load per rail, farads.
    pub load: f64,
    /// The buffers it drives: the load is that many buffers' clock
    /// capacitance (a ±30% load is ±30% buffers).
    pub buffers: f64,
    /// Whether the transfer time was calibrated on this load.
    pub calibrated: bool,
    /// The run.
    pub run: GenRun,
    /// Gate drive energy per cycle with the real chains, joules.
    pub gate_real: f64,
}

impl GenPoint {
    /// Efficiency with the ideal gate drive.
    pub fn eta_ideal(&self) -> f64 {
        self.run.eta(self.run.gate_ideal)
    }

    /// Efficiency with the real gate drive.
    pub fn eta_real(&self) -> f64 {
        self.run.eta(self.gate_real)
    }

    /// The generator's loss with the real gate drive per buffer and cycle
    /// (= per operation), joules.
    pub fn per_buffer(&self) -> f64 {
        self.run.loss(self.gate_real) / self.buffers
    }
}

/// A buffer run on a generator (experiment 5).
#[derive(Debug, Clone, PartialEq)]
pub struct Driven {
    /// The generator point it reproduces.
    pub point: GenPoint,
    /// The buffer's outcome (the clock pair metered at the cell).
    pub outcome: Outcome,
    /// The generator in this run (loads: the cells).
    pub run: GenRun,
    /// The `reltol` the run needed (`None`: the header's; see
    /// [`crate::clockgen_run::bench`]).
    pub reltol: Option<f64>,
}

/// Everything the report shows.
#[derive(Debug, Default)]
pub struct Results {
    /// The buffer with ideal trapezoidal clocks.
    pub baseline: Option<Outcome>,
    /// Clock capacitance of one buffer per rail of the pair, farads.
    pub c_cell: f64,
    /// Buffers per generator ([`crate::clockgen_sweep::LOAD`] / `c_cell`).
    pub cells: f64,
    /// The conventional inverter FO1, α = ¼, same cycle time, joules.
    pub cmos: f64,
    /// Experiment 1.
    pub flat: Vec<(Kind, f64, Outcome)>,
    /// Experiment 2: ramp, linear, half-cosine.
    pub shape: Vec<(f64, Outcome, Outcome)>,
    /// The gate-driver chains: fins, PMOS, measurement.
    pub chains: Vec<(u32, bool, Chain)>,
    /// The gate edge (0–100%) of every generator gate source, seconds.
    pub edge: f64,
    /// Experiment 3.
    pub inductor: Vec<GenPoint>,
    /// Experiment 4.
    pub stepwise: Vec<GenPoint>,
    /// Experiment 5.
    pub driven: Vec<Driven>,
}

/// The clock capacitance of one cell per rail of its pair `φ̂_1`/`φ̌_1`
/// from the energy the ideal clocks deliver (`C = 2 D_phase / V²`, averaged
/// over the two rails), farads.
pub fn c_cell(o: &Outcome, vdd: f64) -> f64 {
    let p = crate::clockgen_run::PHASE;
    (o.phases[p].delivered + o.phases[p + 4].delivered) / (o.ops as f64 * vdd * vdd)
}

/// Whether a run's tanks drift by more than [`crate::clockgen_run::TANK_TOL`]
/// of its loss (not in its periodic state).
pub fn drifting(run: &GenRun) -> bool {
    run.tanks.abs() > crate::clockgen_run::TANK_TOL * run.loss(run.gate_ideal).abs()
}

/// The energy rise that sets the flatness spec (10%).
pub const SPEC_RISE: f64 = 0.1;

/// The flatness spec of `r`: the smallest `ΔV` of the kinds that raise the
/// energy at which it rises by [`SPEC_RISE`], and the kind.
pub fn flat_spec(r: &Results) -> Option<(f64, Kind)> {
    let e0 = r.baseline.as_ref()?.per_op();
    Kind::ALL
        .into_iter()
        .filter_map(|k| {
            let pts: Vec<(f64, f64)> = r
                .flat
                .iter()
                .filter(|p| p.0 == k)
                .map(|p| (p.1, p.2.per_op()))
                .collect();
            spec(e0, &pts, SPEC_RISE).map(|dv| (dv, k))
        })
        .min_by(|a, b| a.0.total_cmp(&b.0))
}

/// The point of `pts` on the load `load` that passes `f` with the highest
/// real-drive efficiency.
pub fn best(pts: &[GenPoint], load: f64, f: impl Fn(&GenPoint) -> bool) -> Option<&GenPoint> {
    pts.iter()
        .filter(|p| p.load == load && f(p))
        .max_by(|a, b| a.eta_real().total_cmp(&b.eta_real()))
}

/// The smallest perturbation (linear between the points of `pts`, `(ΔV,
/// E)`) at which `E` reaches `(1 + rise) e0`; `None` if none does.
pub fn spec(e0: f64, pts: &[(f64, f64)], rise: f64) -> Option<f64> {
    let goal = (1.0 + rise) * e0;
    let mut prev = (0.0, e0);
    for &(dv, e) in pts {
        if e >= goal {
            return Some(prev.0 + (dv - prev.0) * (goal - prev.1) / (e - prev.1));
        }
        prev = (dv, e);
    }
    None
}

/// The real gate drive energy per cycle of the gates `pulses` (fins, PMOS,
/// pulses per cycle, as [`GenRun::pulses`]) with the chains `ch`.
pub fn gate_real(pulses: &[Pulse], ch: &[(u32, bool, Chain)], cycle: f64) -> Result<f64, String> {
    let mut e = 0.0;
    for &(fins, pmos, n) in pulses {
        let c = ch
            .iter()
            .find(|c| c.0 == fins && c.1 == pmos)
            .ok_or(format!("no chain for {fins} fins"))?
            .2;
        e += n * c.e_pulse + c.p_leak * cycle;
    }
    Ok(e)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn spec_interpolates() {
        let pts = [(1.0, 10.5), (2.0, 11.5), (4.0, 20.0)];
        assert!((spec(10.0, &pts, 0.1).unwrap() - 1.5).abs() < 1e-12);
        assert!((spec(10.0, &pts, 0.02).unwrap() - 0.4).abs() < 1e-12);
        assert_eq!(spec(10.0, &pts, 2.0), None);
    }

    #[test]
    fn kinds() {
        let p = Kind::CupInactive.perturb(0.01);
        assert_eq!((p.phase, p.low, p.high), (5, 0.0, -0.01));
        assert_eq!(Kind::HatRipple.perturb(0.02).ripple, 0.02);
        assert_eq!(Kind::ALL.len(), 5);
    }

    #[test]
    fn real_gate_energy() {
        let c = Chain {
            e_pulse: 2.0,
            p_leak: 0.5,
            edge: 1e-11,
        };
        let run = GenRun {
            circulated: 1.0,
            load_net: 0.0,
            supply: 0.0,
            gate_ideal: 0.0,
            tanks: 0.0,
            hold_dev: 0.0,
            input_rms: 0.0,
            residual: 0.0,
            ramp: 0.0,
            i_zero: 0.0,
            r_loss: f64::NAN,
            switch_loss: f64::NAN,
            pulses: vec![(300, false, 2.0), (300, true, 1.0)],
        };
        let ch = [(300, false, c), (300, true, c)];
        assert_eq!(
            gate_real(&run.pulses, &ch, 2.0).unwrap(),
            4.0 + 1.0 + 2.0 + 1.0
        );
        assert!(gate_real(&run.pulses, &ch[..1], 2.0).is_err());
    }
}
