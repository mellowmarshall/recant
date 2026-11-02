//! Heat rejection limits for heat-limited deployments (orbital radiators).

/// Stefan–Boltzmann constant, W·m⁻²·K⁻⁴ (CODATA 2018, exact in SI).
pub const STEFAN_BOLTZMANN: f64 = 5.670_374_419e-8;

/// Radiated power per unit area of one radiator face: `ε·σ·T⁴`.
pub fn radiator_flux_w_per_m2(emissivity: f64, temperature_k: f64) -> f64 {
    emissivity * STEFAN_BOLTZMANN * temperature_k.powi(4)
}
