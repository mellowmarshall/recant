use super::model::Model;
use super::{Config, Fabric, Point, Workload, positive};

/// Energy equality at fixed distance or fixed frequency. Absent roots
/// mean the model has no positive crossing in that dimension.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Breakeven {
    /// Evaluated at the specified clock and distance.
    pub point: Point,
    /// Adiabatic energy minimum between the leakage and ramp regimes.
    pub minimum_mhz: f64,
    /// Lower edge of the adiabatic win interval.
    pub leakage_edge_mhz: Option<f64>,
    /// Upper edge of the adiabatic win interval.
    pub f_breakeven_mhz: Option<f64>,
    /// Uniform channel length where both batch energies agree.
    pub d_breakeven_mm: Option<f64>,
}

fn check(point: Point) -> Result<(), String> {
    if (point.energy_ratio - 1.0).abs() >= 1e-6 {
        return Err("breakeven residual exceeds tolerance".into());
    }
    Ok(())
}

/// Solve a f + b/f = margin at the selected route length. Recover the
/// small root by the product of roots to avoid cancellation. At fixed
/// frequency the dual-rail fabric pays exactly one extra copy of the link.
pub fn solve(w: &Workload, fabric: Fabric, cfg: Config) -> Result<Breakeven, String> {
    let model = Model::new(w, fabric, cfg)?;
    let f = cfg.frequency_mhz;
    let d = cfg.distance_mm;
    let point = model.point(f, d)?;
    let a = positive(model.ramp_per_mhz + model.clock_per_mhz, "slope")?;
    let b = positive(model.leak_pj_mhz, "leakage coefficient")?;
    let minimum_mhz = positive(b.sqrt() / a.sqrt(), "optimal frequency")?;
    let overhead = model.commits + model.clock_fixed;
    let available = model.cmos_compute + model.cmos_clock + model.cmos_leakage - overhead;
    let half = (available - point.cmos.link_pj) / 2.0;
    let threshold = a.sqrt() * b.sqrt();
    let roundoff = 8.0 * f64::EPSILON * point.cmos.total_pj;
    let (low, high) = if half + roundoff < threshold {
        (None, None)
    } else if half <= threshold {
        check(model.point(minimum_mhz, d)?)?;
        (Some(minimum_mhz), Some(minimum_mhz))
    } else {
        let numerator = half + (half - threshold).sqrt() * (half + threshold).sqrt();
        let low = positive(b / numerator, "lower crossing")?;
        let high = positive(numerator / a, "upper crossing")?;
        check(model.point(low, d)?)?;
        check(model.point(high, d)?)?;
        (Some(low), Some(high))
    };
    let budget = (available - a * f - b / f) / model.bits;
    let distance = model.link.distance(budget)?;
    if let Some(mm) = distance {
        check(model.point(f, mm)?)?;
    }
    Ok(Breakeven {
        point,
        minimum_mhz,
        leakage_edge_mhz: low,
        f_breakeven_mhz: high,
        d_breakeven_mm: distance,
    })
}
