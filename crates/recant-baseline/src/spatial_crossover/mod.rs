#![doc = "Edition 2028 spatial energy projections from checked forward pipeline runs."]

mod calibration;
mod model;
mod report;
mod solver;
mod workload;

pub use calibration::Anchor;
pub use model::{Config, Energy, Fabric, Point, evaluate};
pub use report::{Scorecard, scorecard};
pub use solver::{Breakeven, solve};
pub use workload::{Channel, Island, Workload, workloads};

fn positive(value: f64, unit: &str) -> Result<f64, String> {
    if value.is_finite() && value > 0.0 {
        Ok(value)
    } else {
        Err(format!("expected finite positive {unit}"))
    }
}
