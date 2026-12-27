#![doc = "Edition 2028 spatial rooflines. Each operation is one reversible adder equivalent.
All energy and EDP comparisons are per operation, including the CMOS instruction proxies."]

mod model;
mod pareto;
mod report;
mod workload;

pub use model::{Bottleneck, Ceilings, Config, Fabric, Point};
pub use pareto::{Comparison, Objectives, Sensitivity, extract_pareto};
pub use report::{Report, SCHEMA};
pub use workload::{Workload, workloads};

use crate::spatial_crossover::Anchor;
use std::collections::BTreeMap;
use std::fmt;

#[doc = "Maximum points in one suite or frontier input."]
pub const MAX_POINTS: usize = 4096;
#[doc = "Maximum distinct work profiles in a suite."]
pub const MAX_WORKLOADS: usize = 64;
#[doc = "Maximum requested clock settings per fabric."]
pub const MAX_FREQS: usize = 128;
#[doc = "Canonical sweep in Hz. Includes the stage-2 anchor at 10 MHz."]
pub const FREQUENCIES_HZ: [f64; 8] = [1e5, 1e6, 1e7, 5e7, 1e8, 2.5e8, 5e8, 1e9];
#[doc = "Provenance of all derived spatial quantities."]
pub const PROJECTION: &str = "[I] UNCALIBRATED";

#[doc = "No partial suite is returned after a failed evaluation."]
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum RooflineError {
    #[doc = "Non-finite input or numerical result."]
    NonFinite(&'static str),
    #[doc = "Invalid physical input or inconsistent data."]
    Invalid(&'static str),
    #[doc = "Missing data for a requested sweep."]
    Empty(&'static str),
    #[doc = "Allocation or work bound exceeded."]
    Limit(&'static str),
    #[doc = "No complete island and FIFO fit."]
    AreaExhausted,
    #[doc = "Static power consumes the entire TDP or more."]
    PowerExhausted,
    #[doc = "The shared source model or a checked workload failed."]
    Source(String),
}

impl fmt::Display for RooflineError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::NonFinite(s) => write!(f, "non-finite {s}"),
            Self::Invalid(s) => write!(f, "invalid {s}"),
            Self::Empty(s) => write!(f, "empty {s}"),
            Self::Limit(s) => write!(f, "too many {s}"),
            Self::AreaExhausted => f.write_str("area cannot fit one island and its FIFO"),
            Self::PowerExhausted => f.write_str("no power available above leakage"),
            Self::Source(s) => f.write_str(s),
        }
    }
}

impl std::error::Error for RooflineError {}

fn positive(value: f64, field: &'static str) -> Result<f64, RooflineError> {
    if !value.is_finite() {
        Err(RooflineError::NonFinite(field))
    } else if value <= 0.0 {
        Err(RooflineError::Invalid(field))
    } else {
        Ok(value)
    }
}

fn count(n: usize, max: usize, field: &'static str) -> Result<(), RooflineError> {
    if n == 0 {
        Err(RooflineError::Empty(field))
    } else if n > max {
        Err(RooflineError::Limit(field))
    } else {
        Ok(())
    }
}

#[doc = "Sweep results and indices of the two frontiers for one workload."]
#[derive(Clone, Debug, PartialEq)]
pub struct Sweep {
    #[doc = "Inputs for this batch."]
    pub workload: Workload,
    #[doc = "Measured Baseline A and Baseline B SIMD input rows, in that order."]
    pub anchors: [Anchor; 2],
    #[doc = "Canonical fabric order, then increasing requested clock."]
    pub points: Vec<Point>,
    #[doc = "Throughput and EDP frontier."]
    pub pareto_2d: Vec<usize>,
    #[doc = "Throughput, EDP and area frontier."]
    pub pareto_3d: Vec<usize>,
}

#[doc = "Evaluate one requested clock in Hz on one link fabric."]
pub fn evaluate_point(
    workload: &Workload,
    fabric: Fabric,
    frequency_hz: f64,
    config: Config,
) -> Result<Point, RooflineError> {
    let anchors = workload.anchors()?;
    model::Curve::new(workload, fabric, config, anchors)?.point(frequency_hz)
}

#[doc = "Sweep every fabric at each distinct clock and compare equal work only."]
pub fn evaluate_workload(
    workload: &Workload,
    frequencies_hz: &[f64],
    config: Config,
) -> Result<Sweep, RooflineError> {
    count(frequencies_hz.len(), MAX_FREQS, "frequencies")?;
    let mut clocks = frequencies_hz.to_vec();
    for &hz in &clocks {
        positive(hz, "clock Hz")?;
    }
    clocks.sort_by(f64::total_cmp);
    clocks.dedup();
    let anchors = workload.anchors()?;
    let mut points = Vec::with_capacity(Fabric::ALL.len() * clocks.len());
    for fabric in Fabric::ALL {
        let curve = model::Curve::new(workload, fabric, config, anchors)?;
        for &hz in &clocks {
            points.push(curve.point(hz)?);
        }
    }
    Ok(Sweep {
        workload: workload.clone(),
        anchors,
        pareto_2d: extract_pareto(&points, Objectives::ThroughputEdp)?,
        pareto_3d: extract_pareto(&points, Objectives::ThroughputEdpArea)?,
        points,
    })
}

#[doc = "Bound the cross product before evaluating any point. Workload names must be unique."]
pub fn run_suite(
    profiles: &[Workload],
    frequencies_hz: &[f64],
    config: Config,
) -> Result<Report, RooflineError> {
    count(profiles.len(), MAX_WORKLOADS, "workloads")?;
    count(frequencies_hz.len(), MAX_FREQS, "frequencies")?;
    count(
        profiles.len() * Fabric::ALL.len() * frequencies_hz.len(),
        MAX_POINTS,
        "points",
    )?;
    let mut sweeps = BTreeMap::new();
    for w in profiles {
        let sweep = evaluate_workload(w, frequencies_hz, config)?;
        if sweeps.insert(w.name.clone(), sweep).is_some() {
            return Err(RooflineError::Invalid("duplicate workload name"));
        }
    }
    Ok(Report { config, sweeps })
}
