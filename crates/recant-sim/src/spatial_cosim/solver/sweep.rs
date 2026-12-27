use super::{SignoffVerdict, SpatialSimTopology, Violation, solve};

/// Vary one physical input with constant channel traffic.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SweepAxis {
    /// Sink temperature in degrees Celsius.
    AmbientC,
    /// Extra watts divided equally among all islands.
    AddedPowerW,
    /// Common multiplier on all workload clocks.
    FrequencyScale,
}

/// [I] UNCALIBRATED bracket of the signoff boundary at floating-point resolution.
#[derive(Clone, Debug, PartialEq)]
pub struct Headroom {
    /// Nominal value of the swept quantity.
    pub baseline: f64,
    /// Highest passing value.
    pub last_pass: f64,
    /// Adjacent failing value in the same units.
    pub first_fail: f64,
    /// Physical failure at the upper bound.
    pub violations: Vec<Violation>,
}

/// Refine a passing-to-failing bracket on the monotone operating branch.
/// Bounds depend on thermal tolerances and the iteration limit. Reject
/// unbracketed and invalid cases instead of extrapolating a critical value.
pub fn sweep_headroom(
    topology: &SpatialSimTopology,
    axis: SweepAxis,
    upper: f64,
) -> Result<Headroom, &'static str> {
    let baseline = match axis {
        SweepAxis::AmbientC => topology.config.ambient_c,
        SweepAxis::AddedPowerW => 0.0,
        SweepAxis::FrequencyScale => 1.0,
    };
    if !upper.is_finite() || upper <= baseline || solve(topology)?.verdict != SignoffVerdict::Pass {
        return Err("expected a passing baseline and a higher finite limit");
    }
    let evaluate = |x: f64| {
        let mut trial = topology.clone();
        let n = trial.islands.len() as f64;
        match axis {
            SweepAxis::AmbientC => trial.config.ambient_c = x,
            SweepAxis::AddedPowerW => trial.islands.iter_mut().for_each(|a| a.fixed_w += x / n),
            SweepAxis::FrequencyScale => trial.islands.iter_mut().for_each(|a| a.frequency_hz *= x),
        }
        Ok::<_, &'static str>(solve(&trial)?.verdict)
    };
    let SignoffVerdict::Fail(mut violations) = evaluate(upper)? else {
        return Err("sweep has no failing endpoint");
    };
    let (mut last_pass, mut first_fail) = (baseline, upper);
    loop {
        let mid = last_pass.midpoint(first_fail);
        if mid == last_pass || mid == first_fail {
            break;
        }
        match evaluate(mid)? {
            SignoffVerdict::Pass => last_pass = mid,
            SignoffVerdict::Fail(v) => {
                first_fail = mid;
                violations = v;
            }
        }
    }
    Ok(Headroom {
        baseline,
        last_pass,
        first_fail,
        violations,
    })
}
