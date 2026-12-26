//! Junction self-heating and orbital heat rejection.

/// Stefan–Boltzmann constant, W·m⁻²·K⁻⁴ (CODATA 2018, exact in SI).
pub const STEFAN_BOLTZMANN: f64 = 5.670_374_419e-8;

/// Radiated power per unit area of one radiator face: `ε·σ·T⁴`.
pub fn radiator_flux_w_per_m2(emissivity: f64, temperature_k: f64) -> f64 {
    emissivity * STEFAN_BOLTZMANN * temperature_k.powi(4)
}

/// Subthreshold leakage in watts and its exact local slope in W/K.
/// Zero reference power disables leakage even at large excursions.
pub(crate) fn leakage(reference_w: f64, delta_k: f64, doubling_k: f64) -> (f64, f64) {
    if reference_w == 0.0 {
        return (0.0, 0.0);
    }
    let power = reference_w * (delta_k / doubling_k).exp2();
    (power, power * std::f64::consts::LN_2 / doubling_k)
}
