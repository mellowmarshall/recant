//! The power-clock delivery path: package, bumps, and in 3D hybrid bonds and
//! TSVs, in series with the tank (#2 §4.5, §4.6).

use std::f64::consts::PI;

/// One kind of series element: its resistance and how many are in parallel.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Segment {
    /// Resistance of one element, ohms.
    pub ohm: f64,
    /// Number of identical elements in parallel (at least 1).
    pub parallel: u32,
}

/// Total series resistance of the path: `Σ R_i / n_i`. `None` if a segment has
/// no element.
pub fn series_resistance_ohm(path: &[Segment]) -> Option<f64> {
    path.iter().try_fold(0.0, |acc, s| {
        (s.parallel > 0).then(|| acc + s.ohm / f64::from(s.parallel))
    })
}

/// Loaded Q of a tank of unloaded quality `Q_tank` behind the delivery path:
/// `1/Q = 1/Q_tank + ω·R_s·C`.
pub fn loaded_q(q_tank: f64, frequency_hz: f64, series_ohm: f64, load_f: f64) -> f64 {
    1.0 / (1.0 / q_tank + 2.0 * PI * frequency_hz * series_ohm * load_f)
}
