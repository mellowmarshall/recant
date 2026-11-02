//! Constant-capacitance tank (#2 §4.1): ballast capacitance per cycle and the
//! injection-lock check on the total tank capacitance.

use crate::tank::max_capacitance_variation;

/// Ballast needed in each cycle so that active plus ballast capacitance equals
/// the tank capacitance, which is sized to the peak active set.
///
/// Returns `None` if some cycle's active capacitance exceeds the tank
/// capacitance (the tank is undersized).
pub fn ballast_trace(active_f: &[f64], tank_f: f64) -> Option<Vec<f64>> {
    active_f
        .iter()
        .map(|&a| (a <= tank_f).then_some(tank_f - a))
        .collect()
}

/// The smallest tank capacitance that needs no negative ballast: the peak of
/// the active trace. `None` for an empty trace or one holding a value that is
/// not a finite, non-negative capacitance.
pub fn tank_for(active_f: &[f64]) -> Option<f64> {
    if active_f.is_empty() || active_f.iter().any(|a| !a.is_finite() || *a < 0.0) {
        return None;
    }
    Some(active_f.iter().copied().fold(0.0, f64::max))
}

/// Whether every cycle's total tank capacitance stays inside the Adler lock
/// window around `nominal_f`: `|C − C0| / C0 ≤ I_inj / (I_osc · Q)`. A
/// nominal capacitance that is not positive and finite never locks.
pub fn stays_locked(total_f: &[f64], nominal_f: f64, q: f64, injection_ratio: f64) -> bool {
    if !(nominal_f.is_finite() && nominal_f > 0.0) {
        return false;
    }
    let limit = max_capacitance_variation(q, injection_ratio);
    total_f
        .iter()
        .all(|&c| ((c - nominal_f) / nominal_f).abs() <= limit)
}
