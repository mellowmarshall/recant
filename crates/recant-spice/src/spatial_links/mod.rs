#![doc = "Edition 2028 spatial interconnect transients and nominal one-bit link budgets."]

mod deck;
mod model;
mod parse;
mod report;

use std::fmt;

use crate::ngspice;
use crate::schedule_signoff::runner::{SIGNOFF_WALL_LIMIT, SpiceTools};

pub use crate::schedule_signoff::ANALYTICAL_PROVENANCE;
pub use deck::build_deck;
pub use model::{LinkFabric, LinkSpec};
pub use parse::{LinkTransientMetrics, parse_log};
pub use report::{
    LinkCase, LinkSignoffVerdict, LinkSuite, evaluate_suite, suite_to_json, suite_to_markdown,
};

#[doc = "Release and source of the measured waveforms. The device assumptions remain uncalibrated."]
pub const SPICE_PROVENANCE: &str = "[S] SPICE-SIMULATED (ngspice 45.2 transient)";
#[doc = "Stable report schema."]
pub const SCHEMA: &str = "recant.spice.spatial_links.v1";
#[doc = "Maximum pi sections per conductor."]
pub const MAX_SEGMENTS: usize = 16;
#[doc = "Maximum transient periods, including warm-up."]
pub const MAX_CYCLES: usize = 64;
#[doc = "Maximum generated batch input size."]
pub const MAX_DECK_BYTES: usize = 32 * 1024;
#[doc = "Maximum number of successive simulations in one suite."]
pub const MAX_SWEEP_CASES: usize = 32;

#[doc = "A rejected signoff input or an incomplete simulation."]
#[derive(Clone, Debug, PartialEq)]
pub enum LinkSignoffError {
    #[doc = "Out-of-domain electrical parameter or sweep."]
    InvalidParameter(&'static str),
    #[doc = "Batch deck exceeds the byte limit."]
    DeckTooLarge,
    #[doc = "The simulator could not be located or did not finish cleanly."]
    Simulation(String),
    #[doc = "The batch transcript does not match the requested circuit or release."]
    InvalidLog,
    #[doc = "An expected result was absent."]
    MissingMeasurement(&'static str),
    #[doc = "A measurement was ambiguous or physically impossible."]
    InvalidMeasurement(&'static str),
    #[doc = "The spatial energy model rejected the workload."]
    Budget(String),
}

impl fmt::Display for LinkSignoffError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::InvalidParameter(k) => write!(f, "invalid link parameter {k}"),
            Self::DeckTooLarge => write!(f, "link deck exceeds {MAX_DECK_BYTES} bytes"),
            Self::Simulation(msg) => write!(f, "ngspice simulation failed ({msg})"),
            Self::InvalidLog => f.write_str("invalid ngspice 45.2 transient log"),
            Self::MissingMeasurement(k) => write!(f, "missing measurement {k}"),
            Self::InvalidMeasurement(k) => write!(f, "invalid measurement {k}"),
            Self::Budget(msg) => write!(f, "link budget unavailable ({msg})"),
        }
    }
}

impl std::error::Error for LinkSignoffError {}

fn tools() -> Result<SpiceTools, LinkSignoffError> {
    crate::schedule_signoff::locate_ngspice()
        .map_err(|e| LinkSignoffError::Simulation(e.to_string()))
}

const SPATIAL_LINKS_RUN_BYTES: u64 = 128 << 20;

fn simulate(
    spec: &LinkSpec,
    deck: &str,
    tools: &SpiceTools,
) -> Result<LinkTransientMetrics, LinkSignoffError> {
    let log = ngspice::sized(SPATIAL_LINKS_RUN_BYTES, || {
        ngspice::with_wall_limit(SIGNOFF_WALL_LIMIT, || {
            ngspice::run(&tools.ngspice, &tools.lib_dir, deck)
        })
    })
    .map_err(|e| LinkSignoffError::Simulation(e.to_string()))?;
    parse_log(spec, &log)
}

#[doc = "Build and run a single validated deck with the schedule signoff tool locator and limits."]
pub fn run_ngspice(spec: &LinkSpec) -> Result<LinkTransientMetrics, LinkSignoffError> {
    simulate(spec, &build_deck(spec)?, &tools()?)
}
