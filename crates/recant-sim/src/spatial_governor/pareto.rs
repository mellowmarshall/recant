use super::{GovernorPolicy, solve};
use crate::spatial_cosim::SpatialSimTopology;
use crate::spatial_transient::{TransientConfig, TransientVerdict};

/// [I] UNCALIBRATED objectives of one complete, passing trajectory.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Point {
    /// Requested control setpoint in °C.
    pub target_c: f64,
    /// Largest observed temperature in °C.
    pub peak_temp_c: f64,
    /// Normalized work over the entire requested horizon.
    pub delivered_work_fraction: f64,
}

/// Shift the warning and parking thresholds with each target. Retain
/// passing runs only, ordered by target.
pub fn sweep(
    topology: &SpatialSimTopology,
    cfg: &TransientConfig,
    policy: &GovernorPolicy,
    targets: &[f64],
) -> Result<Vec<Point>, &'static str> {
    policy.validate()?;
    if targets.is_empty() {
        return Err("empty governor sweep");
    }
    let mut points = Vec::new();
    for &target_c in targets {
        let p = GovernorPolicy {
            warn_c: target_c - (policy.target_c - policy.warn_c),
            wdm_park_c: target_c + (policy.wdm_park_c - policy.target_c),
            target_c,
            ..*policy
        };
        let run = solve(topology, cfg, &p)?;
        if run.transient.verdict == TransientVerdict::Pass {
            points.push(Point {
                target_c,
                peak_temp_c: run.peak_temp_c,
                delivered_work_fraction: run.delivered_work_fraction,
            });
        }
    }
    if points.is_empty() {
        return Err("no passing governor setpoint");
    }
    points.sort_by(|a, b| a.target_c.total_cmp(&b.target_c));
    Ok(points)
}

/// Minimize temperature and maximize work. Equal objectives retain the
/// lowest setpoint, independent of input order.
pub fn frontier(points: &[Point]) -> Vec<Point> {
    let mut sorted = points.to_vec();
    sorted.sort_by(|a, b| {
        a.peak_temp_c
            .total_cmp(&b.peak_temp_c)
            .then_with(|| {
                b.delivered_work_fraction
                    .total_cmp(&a.delivered_work_fraction)
            })
            .then_with(|| a.target_c.total_cmp(&b.target_c))
    });
    let mut best = f64::NEG_INFINITY;
    sorted.retain(|p| {
        if p.delivered_work_fraction > best {
            best = p.delivered_work_fraction;
            true
        } else {
            false
        }
    });
    sorted
}
