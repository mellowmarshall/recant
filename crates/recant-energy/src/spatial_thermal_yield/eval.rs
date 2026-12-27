use super::space::Corner;
use recant_sim::spatial_cosim::{
    SignoffVerdict, SpatialSimTopology, Violation, links::Signal, solve, transient_step,
};

/// Primary signoff result. Thermal failures take precedence over signal failures.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Outcome {
    /// Stable point with all margins met.
    Pass,
    /// Cutoff, divergence or unresolved thermal iteration.
    ThermalRunaway,
    /// At least one island exceeded its local cap.
    ThermalCapViolation,
    /// Phase, serial BER, optical budget or clock Q failed.
    LinkMarginViolation,
}

/// Measurements available only at a stable operating point.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Solved {
    /// Hottest junction in degrees Celsius.
    pub peak_c: f64,
    /// Minimum remaining island margin to the local limit or cutoff in K.
    /// Zero when any limit has been reached.
    pub headroom_k: f64,
    /// Total power at equilibrium in watts.
    pub coupled_w: f64,
    /// WDM channels including the incremental laser supply loss in watts.
    pub optical_w: f64,
    /// Worst carrier margin across all WDM links, absent without WDM.
    pub optical_margin_db: Option<f64>,
}

/// One [I] UNCALIBRATED solver evaluation, including simultaneous violations.
#[derive(Clone, Debug, PartialEq)]
pub struct Draw {
    /// Physical coordinates after correlation.
    pub corner: Corner,
    /// Mutually exclusive primary result.
    pub outcome: Outcome,
    /// All solver violations with original island and channel IDs.
    pub violations: Vec<Violation>,
    /// Total power in watts with every junction held at the sink temperature.
    pub decoupled_w: f64,
    /// Absent on runaway.
    pub solved: Option<Solved>,
}

impl Draw {
    /// Self-heating multiplier for this draw, including stable signoff failures.
    pub fn amplification(&self) -> Option<f64> {
        self.solved.map(|p| p.coupled_w / self.decoupled_w)
    }
}

/// Replay a physical corner through the full spatial solver.
pub fn evaluate(base: &SpatialSimTopology, corner: Corner) -> Result<Draw, String> {
    base.validate()?;
    corner.validate()?;
    evaluate_validated(base, corner)
}

/// The simulator exposes its local power ledger through the implicit step.
/// A very short step from uniform ambient makes C/dt dominate the thermal
/// Jacobian. Accept only the unmodified initial temperatures. Lift the cutoff
/// for this measurement alone so a runaway still has a cold reference.
fn ambient_power(mut trial: SpatialSimTopology) -> Result<f64, String> {
    let ambient = trial.config.ambient_c;
    trial.config.t_runaway_c = f64::MAX;
    let initial = vec![ambient; trial.islands.len()];
    let point = transient_step(&trial, &initial, 1e-24)?
        .point
        .ok_or("unresolved ambient power")?;
    let power = point.power_w();
    if point.islands.iter().any(|p| p.junction_c != ambient) || !power.is_normal() || power <= 0.0 {
        return Err("invalid isothermal power reference".into());
    }
    Ok(power)
}

pub(super) fn evaluate_validated(
    base: &SpatialSimTopology,
    corner: Corner,
) -> Result<Draw, String> {
    let (trial, extra_w) = corner.apply(base)?;
    let sim = solve(&trial)?;
    let violations = match sim.verdict {
        SignoffVerdict::Pass => Vec::new(),
        SignoffVerdict::Fail(issues) => issues,
    };
    let outcome = if sim.point.is_none() {
        Outcome::ThermalRunaway
    } else if violations
        .iter()
        .any(|v| matches!(v, Violation::Junction(_)))
    {
        Outcome::ThermalCapViolation
    } else if !violations.is_empty() {
        Outcome::LinkMarginViolation
    } else {
        Outcome::Pass
    };
    let cutoff = trial.config.t_runaway_c;
    let solved = sim.point.map(|point| {
        let mut optical_w = extra_w;
        let mut optical_margin_db = None;
        for link in &point.links {
            if let Signal::Optical { margin_db, .. } = link.signal {
                optical_w += link.power_w();
                optical_margin_db =
                    Some(optical_margin_db.map_or(margin_db, |m: f64| m.min(margin_db)));
            }
        }
        Solved {
            peak_c: point
                .islands
                .iter()
                .map(|p| p.junction_c)
                .reduce(f64::max)
                .unwrap(),
            headroom_k: point
                .islands
                .iter()
                .zip(&trial.islands)
                .map(|(p, a)| a.t_max_c.unwrap_or(cutoff).min(cutoff) - p.junction_c)
                .fold(f64::INFINITY, f64::min)
                .max(0.0),
            coupled_w: point.power_w(),
            optical_w,
            optical_margin_db,
        }
    });
    let decoupled_w = ambient_power(trial)?;
    if solved.is_some_and(|p| !(p.coupled_w / decoupled_w).is_finite()) {
        return Err("power amplification overflow".into());
    }
    Ok(Draw {
        corner,
        outcome,
        violations,
        decoupled_w,
        solved,
    })
}
