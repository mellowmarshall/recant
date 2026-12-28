#![doc = "Pinned GlobalFoundries GF180MCU PDK support and R4LAL-Q2 four-phase static reversible CMOS verification (issue #2699)."]

mod cmos_deck;
mod deck;
mod identity;
mod metrics;
mod parse;
mod pdk;
mod report;
mod ring;
mod spec;
mod tank;
mod waveforms;

use std::fmt;
use std::time::Duration;

use crate::ngspice;
use crate::schedule_signoff::runner::SpiceTools;

pub use cmos_deck::{build_cmos_deck, cmos_title};
pub use deck::{build_r4lal_deck, r4lal_title};
pub use identity::{cmos_run_id, expected_check_count, r4lal_run_id};
pub use metrics::{CmosMetrics, R4lalMetrics};
pub use parse::{parse_cmos_log, parse_r4lal_log};
pub use pdk::{
    DESIGN_NGSPICE_SHA256, DeviceSyntax, GF180_PINNED_COMMIT, GF180_SOURCE_REPO, Gf180Pdk,
    PDK_REL_DIR, SM141064_NGSPICE_SHA256, SMBB000149_NGSPICE_SHA256, sha256_hex,
};
pub use report::{
    CmosCase, Gf180SignoffSuite, Gf180SignoffVerdict, HARDWARE_READINESS_CAVEATS, R4lalCase,
    evaluate_suite, suite_to_json, suite_to_markdown,
};
pub use ring::{
    NodePair, RingNetlist, Word3, emit_cmos_control, emit_r4lal_ring, expected_word,
    stage_control_bit, swap_a, swap_b, unpack_word,
};
pub use spec::{CmosControlSpec, Corner, DriveKind, R4lalSpec, R4lalTopology};
pub use tank::{PhaseTank, TankSpec, pulse_edge_s, synthesize_tanks};

#[doc = "Measurement provenance for live GF180MCU BSIM4 simulations."]
pub const SPICE_PROVENANCE: &str = "[S] SPICE-SIMULATED (GF180MCU BSIM4, ngspice 45.2)";
#[doc = "Provenance label when a suite was generated offline without executing ngspice."]
pub const OFFLINE_PROVENANCE: &str = "[D] DECK-ONLY (GF180MCU BSIM4 target, not executed)";
#[doc = "Stable JSON report schema identifier."]
pub const SCHEMA: &str = "recant.spice.gf180_r4lal.v1";
#[doc = "Explicit hardware maturity classification pending layout PEX and VNA coil measurements."]
pub const READINESS_STATUS: &str = "EXPERIMENTAL_PRE_LAYOUT";
#[doc = "Maximum parallel ring multiplicity allowed in a single deck."]
pub const MAX_RINGS: usize = 512;
#[doc = "Maximum transient cycles allowed in a coupled-tank deck (bounded within 180 s wall limit and 256 MiB admission)."]
pub const MAX_CYCLES: usize = 48;
#[doc = "Maximum transient cycles allowed in an ideal flat-top PWL deck (bounded within MAX_DECK_BYTES)."]
pub const MAX_IDEAL_CYCLES: usize = 48;
#[doc = "Maximum estimated fixed-step transient intervals (t_stop / step) before adaptive solver subdivision."]
pub const MAX_TRAN_SAMPLES: usize = 30_000;
#[doc = "Maximum generated batch deck size in bytes."]
pub const MAX_DECK_BYTES: usize = 512 * 1024;
#[doc = "Maximum total cases allowed in one suite invocation."]
pub const MAX_SWEEP_CASES: usize = 16;

const GF180_RUN_BYTES: u64 = 256 << 20;
const GF180_WALL_LIMIT: Duration = Duration::from_secs(180);

#[doc = "Error returned by GF180MCU PDK validation, deck generation, or live ngspice execution."]
#[derive(Clone, Debug, PartialEq)]
pub enum Gf180Error {
    #[doc = "A required pinned GF180MCU model file is absent from the tools directory."]
    PdkMissing(&'static str),
    #[doc = "A GF180MCU model file did not match its pinned SHA-256 digest."]
    PdkChecksumMismatch {
        #[doc = "Model filename that failed verification."]
        file: &'static str,
        #[doc = "Pinned expected lowercase SHA-256 digest."]
        expected: &'static str,
        #[doc = "Observed lowercase SHA-256 digest."]
        actual: String,
    },
    #[doc = "Out-of-domain electrical, topological, or suite parameter."]
    InvalidParameter(&'static str),
    #[doc = "Generated batch deck exceeds MAX_DECK_BYTES."]
    DeckTooLarge,
    #[doc = "ngspice could not be located or exited with an error."]
    Simulation(String),
    #[doc = "The batch transcript does not match the requested circuit or ngspice release."]
    InvalidLog,
    #[doc = "A required measurement key was absent from the ngspice transcript."]
    MissingMeasurement(&'static str),
    #[doc = "A measurement value was non-finite or violated simulation stop invariants."]
    InvalidMeasurement(&'static str),
}

impl fmt::Display for Gf180Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::PdkMissing(file) => write!(f, "missing pinned GF180MCU file {file}"),
            Self::PdkChecksumMismatch {
                file,
                expected,
                actual,
            } => write!(
                f,
                "GF180MCU checksum mismatch on {file}: expected {expected}, got {actual}"
            ),
            Self::InvalidParameter(k) => write!(f, "invalid GF180MCU parameter: {k}"),
            Self::DeckTooLarge => write!(f, "GF180MCU deck exceeds {MAX_DECK_BYTES} bytes"),
            Self::Simulation(msg) => write!(f, "ngspice simulation failed ({msg})"),
            Self::InvalidLog => f.write_str("invalid ngspice 45.2 GF180MCU log"),
            Self::MissingMeasurement(k) => write!(f, "missing GF180MCU measurement {k}"),
            Self::InvalidMeasurement(k) => write!(f, "invalid GF180MCU measurement {k}"),
        }
    }
}

impl std::error::Error for Gf180Error {}

pub(super) fn tools() -> Result<SpiceTools, Gf180Error> {
    crate::schedule_signoff::locate_ngspice().map_err(|e| Gf180Error::Simulation(e.to_string()))
}

pub(super) fn simulate_r4lal(
    spec: &R4lalSpec,
    deck: &str,
    tools: &SpiceTools,
) -> Result<R4lalMetrics, Gf180Error> {
    let log = ngspice::sized(GF180_RUN_BYTES, || {
        ngspice::with_wall_limit(GF180_WALL_LIMIT, || {
            ngspice::run(&tools.ngspice, &tools.lib_dir, deck)
        })
    })
    .map_err(|e| Gf180Error::Simulation(e.to_string()))?;
    parse_r4lal_log(spec, &log)
}

pub(super) fn simulate_cmos(
    spec: &CmosControlSpec,
    deck: &str,
    tools: &SpiceTools,
) -> Result<CmosMetrics, Gf180Error> {
    let log = ngspice::sized(GF180_RUN_BYTES, || {
        ngspice::with_wall_limit(GF180_WALL_LIMIT, || {
            ngspice::run(&tools.ngspice, &tools.lib_dir, deck)
        })
    })
    .map_err(|e| Gf180Error::Simulation(e.to_string()))?;
    parse_cmos_log(spec, &log)
}

#[doc = "Validate, verify pinned PDK bytes into a private snapshot, build, and execute a single GF180MCU R4LAL deck."]
pub fn run_r4lal_ngspice(spec: &R4lalSpec) -> Result<R4lalMetrics, Gf180Error> {
    spec.validate()?;
    let pdk = Gf180Pdk::locate()?;
    let snap = pdk.verify_and_snapshot()?;
    let deck = build_r4lal_deck(spec, snap.pdk())?;
    simulate_r4lal(spec, &deck, &tools()?)
}

#[doc = "Validate, verify pinned PDK bytes into a private snapshot, build, and execute a single matched GF180MCU static CMOS control deck."]
pub fn run_cmos_ngspice(spec: &CmosControlSpec) -> Result<CmosMetrics, Gf180Error> {
    spec.validate()?;
    let pdk = Gf180Pdk::locate()?;
    let snap = pdk.verify_and_snapshot()?;
    let deck = build_cmos_deck(spec, snap.pdk())?;
    simulate_cmos(spec, &deck, &tools()?)
}
