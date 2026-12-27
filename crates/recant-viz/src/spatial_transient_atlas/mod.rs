#![doc = "Edition 2028 spatial thermal excursions and steady-state signoff from live simulations."]

mod atlas;
mod data;
mod manifest;
mod panels;
mod style;
mod svg;

pub use crate::VizError as AtlasError;
pub use atlas::AtlasOutput;
pub use data::{Atlas, Scenario, capture_scenarios};
pub use svg::{diagnostics_svg, temperature_svg};
