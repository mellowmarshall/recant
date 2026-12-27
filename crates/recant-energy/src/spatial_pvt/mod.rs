#![doc = "Edition 2028 spatial PVT signoff for one 32-bit transfer between two electrical islands.
All link, margin, yield and cryogenic projections are [I] UNCALIBRATED."]

mod model;
mod monte_carlo;
mod report;

pub use crate::dvfs::ProcessCorner;
pub use crate::pvt_yield::PROJECTION;
use crate::spatial_yield::fabric::Fabric as SpatialFabric;
pub use monte_carlo::{Driver, PvtMonteCarloSummary, Statistics, run_monte_carlo};
pub use report::{SCHEMA, render_json, render_markdown};
use std::collections::BTreeMap;
use std::fmt;

#[doc = "Maximum number of Sobol draws per scenario."]
pub const MAX_SAMPLES: usize = 4_096;
#[doc = "Maximum number of explicit corners per scenario."]
pub const MAX_CORNERS: usize = 64;
#[doc = "Maximum number of named scenarios per report."]
pub const MAX_SCENARIOS: usize = 32;

#[doc = "Spatial link implementation."]
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Fabric {
    #[doc = "Parallel metal."]
    Wire,
    #[doc = "Vertical copper bond and redistribution wiring."]
    HybridBond,
    #[doc = "Electrical serial lane."]
    SerDes,
    #[doc = "Eight optical wavelengths with two electrical boundaries."]
    Wdm,
}

impl Fabric {
    #[doc = "Canonical link order."]
    pub const ALL: [Self; 4] = [Self::Wire, Self::HybridBond, Self::SerDes, Self::Wdm];

    fn spatial(self) -> SpatialFabric {
        match self {
            Self::Wire => SpatialFabric::SyncWire,
            Self::HybridBond => SpatialFabric::HybridBond,
            Self::SerDes => SpatialFabric::SerDes,
            Self::Wdm => SpatialFabric::OpticalWdm,
        }
    }

    #[doc = "Spatial MIR report key."]
    pub fn key(self) -> &'static str {
        self.spatial().key()
    }
}

#[doc = "A named process corner with supply and junction temperature."]
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct PvtPoint {
    #[doc = "Process at -3, 0 or +3 standard deviations."]
    pub process: ProcessCorner,
    #[doc = "Supply relative to 0.70 V, from 0.80 through 1.20."]
    pub vdd_scale: f64,
    #[doc = "Junction temperature in K, from 4 through 420."]
    pub temp_k: f64,
}

impl Default for PvtPoint {
    fn default() -> Self {
        Self {
            process: ProcessCorner::Tt,
            vdd_scale: 1.0,
            temp_k: 300.0,
        }
    }
}

impl PvtPoint {
    fn process_z(self) -> f64 {
        match self.process {
            ProcessCorner::Ss => -3.0,
            ProcessCorner::Tt => 0.0,
            ProcessCorner::Ff => 3.0,
        }
    }

    fn validate(self) -> Result<(), PvtError> {
        if !(0.80..=1.20).contains(&self.vdd_scale) {
            return Err(PvtError::Invalid("vdd_scale"));
        }
        if !(4.0..=420.0).contains(&self.temp_k) {
            return Err(PvtError::Invalid("temp_k"));
        }
        Ok(())
    }
}

#[doc = "Standard deviations of independent bounded uniform variations. Zero fixes an axis."]
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Variation {
    #[doc = "Process displacement in process sigma units."]
    pub process_sigma: f64,
    #[doc = "Additive displacement in supply scale."]
    pub vdd_sigma: f64,
    #[doc = "Temperature displacement in K."]
    pub temp_sigma: f64,
    #[doc = "Fractional variation of electrical RC."]
    pub rc_sigma: f64,
}

#[doc = "Inclusive upper limits and minimum acceptable sample yield."]
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Margins {
    #[doc = "Maximum net energy in fJ per bit."]
    pub energy_fj_per_bit: f64,
    #[doc = "Maximum word delay in ps."]
    pub delay_ps: f64,
    #[doc = "Maximum leakage per bit lane in mW."]
    pub leakage_mw: f64,
    #[doc = "Maximum junction temperature in K."]
    pub temp_k: f64,
    #[doc = "Minimum fraction of draws that satisfy all four limits."]
    pub min_yield: f64,
}

#[doc = "One fabric, explicit budgets and a Sobol sweep about a nominal point."]
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct PvtConfig {
    #[doc = "Physical route."]
    pub fabric: Fabric,
    #[doc = "Center of the variation box."]
    pub nominal: PvtPoint,
    #[doc = "Hard constraints. A corner within 5% of any limit triggers a warning."]
    pub margins: Margins,
    #[doc = "Independent variation widths."]
    pub variation: Variation,
    #[doc = "Number of draws from 1 through MAX_SAMPLES."]
    pub samples: usize,
}

impl PvtConfig {
    #[doc = "Illustrative [I] UNCALIBRATED limits for a 1 mm route and a 256-draw sweep."]
    pub fn for_fabric(fabric: Fabric) -> Self {
        let (energy_fj_per_bit, delay_ps) = match fabric {
            Fabric::Wire => (0.115, 22.0),
            Fabric::HybridBond => (0.115, 17.0),
            Fabric::SerDes => (540.0, 560.0),
            Fabric::Wdm => (128.0, 255.0),
        };
        Self {
            fabric,
            nominal: PvtPoint::default(),
            margins: Margins {
                energy_fj_per_bit,
                delay_ps,
                leakage_mw: 6e-6,
                temp_k: 398.0,
                min_yield: 0.95,
            },
            variation: Variation {
                process_sigma: 1.0,
                vdd_sigma: 0.03,
                temp_sigma: 12.0,
                rc_sigma: 0.04,
            },
            samples: 256,
        }
    }

    fn validate(self) -> Result<(), PvtError> {
        if !(1..=MAX_SAMPLES).contains(&self.samples) {
            return Err(PvtError::Samples(self.samples));
        }
        self.nominal.validate()?;
        self.variation.validate(self.nominal)?;
        let m = self.margins;
        for (key, value) in [
            ("energy budget", m.energy_fj_per_bit),
            ("delay budget", m.delay_ps),
            ("leakage budget", m.leakage_mw),
        ] {
            if !value.is_finite() || value <= 0.0 {
                return Err(PvtError::Invalid(key));
            }
        }
        if !(4.0..=420.0).contains(&m.temp_k) || !(0.0 < m.min_yield && m.min_yield <= 1.0) {
            return Err(PvtError::Invalid("temperature or yield limit"));
        }
        Ok(())
    }
}

#[doc = "Outcome in increasing order of severity. Warnings meet all hard limits."]
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum PvtSignoffVerdict {
    #[doc = "Clear of the warning band."]
    Pass,
    #[doc = "Limited headroom or some failures within the yield allowance."]
    Warn,
    #[doc = "At least one hard constraint was violated."]
    Fail,
}

#[doc = "Physical ledger for a single point."]
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct PvtCornerResult {
    #[doc = "Named corner."]
    pub point: PvtPoint,
    #[doc = "Electrical CV² before recovery, in fJ per bit."]
    pub switching_fj_per_bit: f64,
    #[doc = "Fraction recovered after ramp and tank losses."]
    pub eta_recovery: f64,
    #[doc = "WDM pump and ring tuning in fJ per bit."]
    pub optical_fj_per_bit: f64,
    #[doc = "Net electrical, optical and leakage energy in fJ per bit."]
    pub energy_fj_per_bit: f64,
    #[doc = "Word latency in ps, including serialization and conversion."]
    pub delay_ps: f64,
    #[doc = "Off-state leakage of both rails in mW per bit lane."]
    pub leakage_mw: f64,
    #[doc = "Metal resistance relative to nominal TT at 298.15 K."]
    pub metal_r_scale: f64,
    #[doc = "Temperature limit minus junction temperature in K."]
    pub thermal_margin_k: f64,
    #[doc = "Outcome against the configured margins."]
    pub verdict: PvtSignoffVerdict,
}

#[doc = "Extrema are zero-based indices into corners. The first point wins each tie."]
#[derive(Clone, Debug, PartialEq)]
pub struct CornerSweep {
    #[doc = "All evaluated points in input order."]
    pub corners: Vec<PvtCornerResult>,
    #[doc = "Highest net energy."]
    pub worst_energy: usize,
    #[doc = "Longest word delay."]
    pub worst_delay: usize,
    #[doc = "Highest leakage."]
    pub worst_leakage: usize,
    #[doc = "Lowest recovery."]
    pub worst_recovery: usize,
    #[doc = "Smallest thermal margin."]
    pub worst_thermal: usize,
    #[doc = "Range of word delays in ps."]
    pub delay_skew_ps: f64,
    #[doc = "Most severe corner outcome."]
    pub verdict: PvtSignoffVerdict,
}

impl CornerSweep {
    #[doc = "Number of grid points that meet all hard limits, including warnings."]
    pub fn passed(&self) -> usize {
        self.corners
            .iter()
            .filter(|r| r.verdict != PvtSignoffVerdict::Fail)
            .count()
    }
}

#[doc = "One named spatial PVT experiment."]
#[derive(Clone, Debug, PartialEq)]
pub struct Scenario {
    #[doc = "All sweep inputs except the explicit corner list."]
    pub config: PvtConfig,
    #[doc = "Deterministic corner grid."]
    pub grid: CornerSweep,
    #[doc = "Independent variation about the nominal point."]
    pub monte_carlo: PvtMonteCarloSummary,
}

#[doc = "Unique scenario names in deterministic order."]
pub type Report = BTreeMap<String, Scenario>;

#[doc = "A failed input or output check. No partial signoff is returned."]
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum PvtError {
    #[doc = "Invalid or out-of-domain physical quantity."]
    Invalid(&'static str),
    #[doc = "Invalid draw count."]
    Samples(usize),
    #[doc = "Invalid corner count."]
    Corners(usize),
    #[doc = "Invalid scenario count."]
    Scenarios(usize),
    #[doc = "Empty, duplicate or excessively long name."]
    Name,
    #[doc = "Spatial reference pricing failed."]
    Reference(String),
    #[doc = "Inconsistent or non-finite report data."]
    Inconsistent,
}

impl fmt::Display for PvtError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Invalid(key) => write!(f, "invalid PVT {key}"),
            Self::Samples(n) => write!(f, "{n} samples outside 1..={MAX_SAMPLES}"),
            Self::Corners(n) => write!(f, "{n} corners outside 1..={MAX_CORNERS}"),
            Self::Scenarios(n) => write!(f, "{n} scenarios outside 1..={MAX_SCENARIOS}"),
            Self::Name => f.write_str("expected unique nonempty names up to 128 bytes"),
            Self::Reference(e) => write!(f, "spatial reference failed: {e}"),
            Self::Inconsistent => f.write_str("inconsistent spatial PVT report"),
        }
    }
}

impl std::error::Error for PvtError {}

#[doc = "Evaluate one discrete process, supply and temperature point."]
pub fn evaluate_corner(config: &PvtConfig, point: PvtPoint) -> Result<PvtCornerResult, PvtError> {
    config.validate()?;
    point.validate()?;
    Ok(model::Link::new(config)?.evaluate(point, point.process_z(), 1.0))
}

#[doc = "Evaluate all explicit points, including failures, and identify limiting corners."]
pub fn evaluate_corners(config: &PvtConfig, points: &[PvtPoint]) -> Result<CornerSweep, PvtError> {
    config.validate()?;
    if !(1..=MAX_CORNERS).contains(&points.len()) {
        return Err(PvtError::Corners(points.len()));
    }
    let link = model::Link::new(config)?;
    let mut corners = Vec::with_capacity(points.len());
    for &point in points {
        point.validate()?;
        corners.push(link.evaluate(point, point.process_z(), 1.0));
    }
    Ok(CornerSweep::new(corners))
}

fn check_name(name: &str) -> Result<(), PvtError> {
    if name.len() > 128 || name.trim().is_empty() {
        Err(PvtError::Name)
    } else {
        Ok(())
    }
}

#[doc = "Run the same discrete grid and a separate nominal sweep for each named configuration."]
pub fn run_suite(configs: &[(&str, PvtConfig)], points: &[PvtPoint]) -> Result<Report, PvtError> {
    if !(1..=MAX_SCENARIOS).contains(&configs.len()) {
        return Err(PvtError::Scenarios(configs.len()));
    }
    let mut report = Report::new();
    for &(name, config) in configs {
        check_name(name)?;
        if report.contains_key(name) {
            return Err(PvtError::Name);
        }
        let grid = evaluate_corners(&config, points)?;
        let monte_carlo = run_monte_carlo(&config)?;
        report.insert(
            name.to_owned(),
            Scenario {
                config,
                grid,
                monte_carlo,
            },
        );
    }
    Ok(report)
}

#[doc = "Four fabrics, the 27 canonical corners per fabric and 256 Sobol draws per fabric."]
pub fn canonical_suite() -> Result<Report, PvtError> {
    let mut points = Vec::new();
    for process in [ProcessCorner::Ss, ProcessCorner::Tt, ProcessCorner::Ff] {
        for vdd_scale in [0.90, 1.00, 1.10] {
            for temp_k in [77.0, 300.0, 358.0] {
                points.push(PvtPoint {
                    process,
                    vdd_scale,
                    temp_k,
                });
            }
        }
    }
    run_suite(
        &Fabric::ALL.map(|f| (f.key(), PvtConfig::for_fabric(f))),
        &points,
    )
}
