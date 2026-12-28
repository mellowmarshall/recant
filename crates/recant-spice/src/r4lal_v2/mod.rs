#![doc = "R4LAL-v2 dual-node (GF180MCU 180 nm and ASAP7 7 nm GHz) autonomous single-battery pure-sine oscillator and native reversible ALU signoff harness (issue #2701)."]

mod cells;
mod cmos_cells;
mod deck;
mod launch;
mod maj_cell;
mod orbit;
mod parse;
mod presets;
mod raw_analyze;
mod raw_format;
mod report;
mod report_fmt;
mod spec;
mod stage;

use std::fmt;
use std::path::Path;
use std::time::Duration;

use crate::asap7;
use crate::ngspice;
use crate::schedule_signoff::runner::SpiceTools;

pub use cells::{CoreNetlist, SymbolKey, SymbolNode, emit_core, emit_pilot_ring};
pub use cmos_cells::{CmosRefSpec, build_cmos_ref_deck};
pub use deck::{BuiltV2Deck, StarPhaseTank, build_v2_deck, synthesize_star_tanks};
pub use orbit::{
    MajSymKind, advance_word, expected_q2_stage, expected_xor2_stage, fredkin_a, fredkin_b,
    inv_maj, is_maj_symbol_active, is_q2_or_xor2_active, pack2, pack3, prev_word, same_orbit,
    step_maj, step_q2, step_xor2, unpack2, unpack3,
};
pub use parse::{parse_cmos_ref_log, verify_ngspice_transcript};
pub use raw_analyze::analyze_v2_raw;
pub use raw_format::{RawTable, parse_raw_bytes, read_raw_file};
pub use report::{
    CmosRefMetrics, CmosRefResult, ComparisonMode, HARDWARE_READINESS_CAVEATS,
    MAX_SETTLED_QUADRATURE_ERR_DEG, R4lalV2Suite, R4lalV2Verdict, V2CaseResult, V2Metrics,
    evaluate_suite, find_matched_cmos_ref,
};
pub use report_fmt::{suite_to_json, suite_to_markdown};
pub use spec::{AluCell, ClockArchitecture, Corner, ProcessNode, V2Spec};
pub use stage::{Asap7ModelSummary, validate_asap7_converted_lib};

#[doc = "Measurement provenance for live dual-node ngspice 45.2 runs."]
pub const SPICE_PROVENANCE: &str =
    "[S] SPICE-SIMULATED (GF180MCU BSIM4 & ASAP7 7nm BSIM-CMG OSDI, ngspice 45.2)";
#[doc = "Provenance label when a suite was generated offline without executing ngspice."]
pub const OFFLINE_PROVENANCE: &str = "[D] DECK-ONLY (not executed)";
#[doc = "Stable JSON report schema identifier."]
pub const SCHEMA: &str = "recant.spice.r4lal_v2.v1";
#[doc = "Explicit hardware maturity classification pending layout PEX and VNA coil measurements."]
pub const READINESS_STATUS: &str = "EXPERIMENTAL_PRE_LAYOUT";
#[doc = "Maximum parallel copies allowed in one R4LAL-v2 deck."]
pub const MAX_COPIES: usize = 1_024;
#[doc = "Maximum transient cycles allowed in one bounded R4LAL-v2 run."]
pub const MAX_CYCLES: usize = 48;
#[doc = "Maximum fixed solver steps per cycle."]
pub const MAX_STEPS_PER_CYCLE: usize = 400;
#[doc = "Maximum estimated fixed-step transient samples (`cycles * steps_per_cycle`)."]
pub const MAX_TRAN_SAMPLES: usize = 30_000;
#[doc = "Maximum generated batch deck size in bytes."]
pub const MAX_DECK_BYTES: usize = 512 * 1024;
#[doc = "Maximum binary `.raw` transient payload accepted by the analyzer (64 MiB)."]
pub const MAX_RAW_BYTES: usize = 64 * 1024 * 1024;
#[doc = "Maximum total cases (V2 + CMOS controls) permitted in one suite."]
pub const MAX_SWEEP_CASES: usize = 24;

const R4LAL_V2_RUN_BYTES: u64 = 256 << 20;
const R4LAL_V2_WALL_LIMIT: Duration = Duration::from_secs(180);

#[doc = "Error returned by R4LAL-v2 validation, PDK staging, deck emission, or live ngspice execution."]
#[derive(Clone, Debug, PartialEq)]
pub enum R4lalV2Error {
    #[doc = "Out-of-domain electrical, topological, or suite parameter."]
    InvalidParameter(&'static str),
    #[doc = "PDK verification or OSDI model staging failed."]
    Pdk(String),
    #[doc = "Generated batch deck exceeds `MAX_DECK_BYTES`."]
    DeckTooLarge,
    #[doc = "ngspice failed to locate, start, or finish cleanly."]
    Simulation(String),
    #[doc = "The ngspice 45.2 transcript failed title, completion, or error checks."]
    InvalidLog,
    #[doc = "The binary `.raw` transient output failed format, size, or finiteness checks."]
    InvalidRaw(&'static str),
    #[doc = "A required waveform signal or scalar measurement was absent."]
    MissingMeasurement(&'static str),
    #[doc = "A measurement value violated finite bounds, stop time, or timing windows."]
    InvalidMeasurement(&'static str),
}

impl fmt::Display for R4lalV2Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::InvalidParameter(k) => write!(f, "invalid R4LAL-v2 parameter: {k}"),
            Self::Pdk(msg) => write!(f, "R4LAL-v2 PDK error: {msg}"),
            Self::DeckTooLarge => write!(f, "R4LAL-v2 deck exceeds {MAX_DECK_BYTES} bytes"),
            Self::Simulation(msg) => write!(f, "R4LAL-v2 ngspice failure: {msg}"),
            Self::InvalidLog => f.write_str("invalid ngspice 45.2 R4LAL-v2 transcript"),
            Self::InvalidRaw(msg) => write!(f, "invalid R4LAL-v2 raw waveform: {msg}"),
            Self::MissingMeasurement(k) => write!(f, "missing R4LAL-v2 signal/measurement: {k}"),
            Self::InvalidMeasurement(k) => write!(f, "invalid R4LAL-v2 measurement: {k}"),
        }
    }
}

impl std::error::Error for R4lalV2Error {}

fn tools() -> Result<SpiceTools, R4lalV2Error> {
    crate::schedule_signoff::locate_ngspice().map_err(|e| R4lalV2Error::Simulation(e.to_string()))
}

#[doc = "Build a deterministic offline R4LAL-v2 deck using symbolic model paths."]
pub fn build_symbolic_v2_deck(spec: &V2Spec) -> Result<BuiltV2Deck, R4lalV2Error> {
    let header = stage::symbolic_model_header(spec.node, spec.corner);
    let osdi = match spec.node {
        ProcessNode::Gf180mcu => None,
        ProcessNode::Asap7 => Some(Path::new("bsimcmg.osdi")),
    };
    build_v2_deck(spec, &header, osdi, Path::new("out.raw"))
}

#[doc = "Build a deterministic offline matched static CMOS reference deck using symbolic model paths."]
pub fn build_symbolic_cmos_deck(spec: &CmosRefSpec) -> Result<(String, usize), R4lalV2Error> {
    let header = stage::symbolic_model_header(spec.node, spec.corner);
    let osdi = match spec.node {
        ProcessNode::Gf180mcu => None,
        ProcessNode::Asap7 => Some(Path::new("bsimcmg.osdi")),
    };
    build_cmos_ref_deck(spec, &header, osdi)
}

#[doc = "Stage verified PDK models into an owner-only temporary workspace, execute ngspice 45.2, and analyze the binary `.raw` waveform."]
pub fn run_v2_ngspice(spec: &V2Spec) -> Result<V2Metrics, R4lalV2Error> {
    spec.validate()?;
    let tools_root = asap7::tools_dir();
    let ws = stage::StagedWorkspace::create(spec.node, spec.corner, &tools_root)?;
    let raw_path = ws.raw_path("trace");
    let built = build_v2_deck(spec, ws.model_header(), ws.osdi_path(), &raw_path)?;
    let spice = tools()?;
    let log = ngspice::sized(R4LAL_V2_RUN_BYTES, || {
        ngspice::with_wall_limit(R4LAL_V2_WALL_LIMIT, || {
            ngspice::run(&spice.ngspice, &spice.lib_dir, &built.text)
        })
    })
    .map_err(|e| R4lalV2Error::Simulation(e.to_string()))?;
    verify_ngspice_transcript(&spec.deck_title(), &log)?;
    let raw = read_raw_file(&raw_path)?;
    analyze_v2_raw(spec, &built, &raw)
}

#[doc = "Stage verified PDK models into an owner-only temporary workspace and execute one matched static CMOS control."]
pub fn run_cmos_ref_ngspice(spec: &CmosRefSpec) -> Result<CmosRefMetrics, R4lalV2Error> {
    spec.validate()?;
    let tools_root = asap7::tools_dir();
    let ws = stage::StagedWorkspace::create(spec.node, spec.corner, &tools_root)?;
    let (deck, fets) = build_cmos_ref_deck(spec, ws.model_header(), ws.osdi_path())?;
    let spice = tools()?;
    let log = ngspice::sized(R4LAL_V2_RUN_BYTES, || {
        ngspice::with_wall_limit(R4LAL_V2_WALL_LIMIT, || {
            ngspice::run(&spice.ngspice, &spice.lib_dir, &deck)
        })
    })
    .map_err(|e| R4lalV2Error::Simulation(e.to_string()))?;
    parse_cmos_ref_log(spec, fets, &log)
}

#[doc = "Canonical dual-node R4LAL-v2 presets spanning GF180MCU (1-2 MHz) and ASAP7 7 nm (1-2 GHz)."]
pub fn canonical_v2_specs() -> Vec<V2Spec> {
    vec![
        V2Spec::gf180_q2_auto_q80(),
        V2Spec::gf180_xor2_auto_q250(),
        V2Spec::gf180_maj_auto_q250(),
        V2Spec::asap7_q2_1ghz_q60(),
        V2Spec::asap7_xor2_1ghz_q60(),
        V2Spec::asap7_xor2_2ghz_q60(),
    ]
}

#[doc = "Canonical matched static CMOS controls paired 1-to-1 by node, cell, frequency, and wire load with `canonical_v2_specs()`."]
pub fn canonical_cmos_specs() -> Vec<CmosRefSpec> {
    vec![
        CmosRefSpec::gf180_1p2v(AluCell::Q2Fredkin),
        CmosRefSpec::gf180_1p2v_2mhz(AluCell::Xor2Cnot),
        CmosRefSpec::gf180_1p2v_2mhz(AluCell::CuccaroMaj),
        CmosRefSpec::asap7_1ghz(AluCell::Q2Fredkin),
        CmosRefSpec::asap7_1ghz(AluCell::Xor2Cnot),
        CmosRefSpec::asap7_2ghz(AluCell::Xor2Cnot),
    ]
}

#[doc = "Build an offline deck-only signoff suite validating all canonical presets without invoking ngspice."]
pub fn build_offline_canonical_suite() -> Result<R4lalV2Suite, R4lalV2Error> {
    let mut cases = Vec::new();
    for spec in canonical_v2_specs() {
        let _ = build_symbolic_v2_deck(&spec)?;
        cases.push(V2CaseResult {
            spec,
            metrics: None,
        });
    }
    let mut cmos_refs = Vec::new();
    for spec in canonical_cmos_specs() {
        let _ = build_symbolic_cmos_deck(&spec)?;
        cmos_refs.push(CmosRefResult {
            spec,
            metrics: None,
        });
    }
    evaluate_suite(cases, cmos_refs)
}

#[doc = "Execute the complete canonical dual-node R4LAL-v2 suite live on ngspice 45.2."]
pub fn run_live_canonical_suite() -> Result<R4lalV2Suite, R4lalV2Error> {
    let mut cmos_refs = Vec::new();
    for spec in canonical_cmos_specs() {
        let m = run_cmos_ref_ngspice(&spec)?;
        cmos_refs.push(CmosRefResult {
            spec,
            metrics: Some(m),
        });
    }
    let mut cases = Vec::new();
    for spec in canonical_v2_specs() {
        let m = run_v2_ngspice(&spec)?;
        cases.push(V2CaseResult {
            spec,
            metrics: Some(m),
        });
    }
    evaluate_suite(cases, cmos_refs)
}
