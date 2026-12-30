#![doc = "Magnetic, electrostatic and thermal analysis of resonators."]
mod band;
mod cap_fem;
mod catalog;
mod coil_fem;
mod coil_opt;
mod core_loss;
mod glass;
pub mod interface_b;
mod neumann;
mod peec;
mod plane;
mod quad;
mod rf_cap;
mod strip;
mod thermal_fem;
mod thermal_validation;

pub use coil_fem::{Winding, WoundResult, solve_winding};
pub use coil_opt::{
    Family, Geometry, Performance, Search, evaluate, evaluate_with_plane,
    evaluate_with_plane_model, optimize, optimize_family,
};
pub use interface_b::{export, sweep, validate};
pub use peec::{Loop, inductance, skin_depth};
pub use plane::{PlaneModel, ReferencePlane};
pub use thermal_fem::{Stack, Temperatures, solve_stack};
pub use thermal_validation::thermal_validation;

use std::f64::consts::PI;
const MU0: f64 = 4e-7 * PI;
const EPS0: f64 = 8.8541878128e-12;
const ALPHA: f64 = 0.00393;
type Result<T> = std::result::Result<T, &'static str>;
fn positive(x: f64) -> bool {
    x.is_finite() && x > 0.
}

fn sigma(temp: f64) -> f64 {
    5.8e7 / (1. + ALPHA * (temp - 20.))
}

fn srf(l: f64, c: f64, r: f64) -> Result<f64> {
    let hz = (1. - r * r * c / l).sqrt() / (2. * PI * (l * c).sqrt());
    if [l, c, r, hz].into_iter().all(positive) {
        Ok(hz)
    } else {
        Err("invalid or overdamped resonator")
    }
}
