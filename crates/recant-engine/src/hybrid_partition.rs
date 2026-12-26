//! Stage-by-stage placement of a reversible four-mode pipeline.
//!
//! A stage prices one forward invocation. Digital prices include the array's
//! own I/O and come from actual runs. The linear transforms use the same
//! normalized integer kernels and programmed meshes as the photonic benchmarks.
//! Optical links omit transceiver power and delay here because the caller
//! prices these explicitly at electronic boundaries. No inter-stage overlap.

mod dp;
mod render;

use std::collections::BTreeMap;
use std::fmt;

use recant_sim::optical_budget::{
    MAX_SYMBOL_RATE_HZ, ModulatorTech, OpticalBudgetConfig, evaluate_optical_budget,
};

use crate::apps_vib::reverses;
use crate::kernels::lanes::{self, Lane, TAPS};
use crate::kernels::pool::max_lane;
use crate::kernels::requant::OUT;
use crate::kernels::{KernelError, Run};
use crate::op::Op;
use crate::optical_map::{map_adiabatic_run, report_prices};
use crate::photonic_bench::Kernel;
use crate::prices::Prices;
use crate::sched::bennett;

/// Schema shared by both partition reports.
pub const HYBRID_PARTITION_SCHEMA_VERSION: &str = "1.0.0";
/// Model boundary for all placement costs.
pub const PROVENANCE: &str = "[S] Digital stage2-10MHz simulated ledger [SIM on I] with inferred PE costs. [I] UNCALIBRATED photonic, EOE and chip-crossing estimates. No silicon measurements.";
/// Maximum pipeline length, bounding retained assignment histories.
pub const MAX_STAGES: usize = 256;

/// Target of a stage invocation.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum Domain {
    /// Exact digital array.
    Adiabatic2Lal,
    /// Thermo-optic silicon mesh.
    PhotonicSi,
    /// Electro-optic lithium niobate mesh.
    PhotonicLn,
}

impl Domain {
    const ALL: [Self; 3] = [Self::Adiabatic2Lal, Self::PhotonicSi, Self::PhotonicLn];
}

/// Priced stage catalogue. Only the first four have optical realizations.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum StageKind {
    /// Two normalized radix-two sum/difference butterflies without twiddles.
    ButterflyFft,
    /// Four-point normalized Walsh-Hadamard transform.
    WalshHadamard,
    /// Reverse two mode index bits.
    BitPermutation,
    /// Linear substitution on two index bits.
    LinearSbox,
    /// A reversible four-word add, rotate and XOR quarter round.
    ArxMix,
    /// Four signed int8 maxima against zero with inputs retained.
    QuantizedRelu,
    /// Four controlled word selections with inputs retained.
    ControlBranch,
}

impl StageKind {
    fn kernel(self) -> Option<Kernel> {
        match self {
            Self::ButterflyFft => Some(Kernel::Haar),
            Self::WalshHadamard => Some(Kernel::Walsh),
            Self::BitPermutation => Some(Kernel::BitPermutation),
            Self::LinearSbox => Some(Kernel::SboxLinear),
            Self::ArxMix | Self::QuantizedRelu | Self::ControlBranch => None,
        }
    }

    fn digital(self) -> Result<Run, PartitionError> {
        if let Some(kernel) = self.kernel() {
            return kernel.execute().map_err(PartitionError::Pricing);
        }
        let run = match self {
            Self::ArxMix => {
                let case = crate::cases::one("chacha20-qr")?
                    .filter(|c| c.matches_golden)
                    .ok_or_else(|| PartitionError::Pricing("ARX reference mismatch".into()))?;
                case.run
            }
            Self::QuantizedRelu => {
                let lanes = [-7, 2, 0, 127]
                    .map(|v| max_lane(&[v, 0]))
                    .into_iter()
                    .collect::<Result<Vec<_>, _>>()?;
                checked_lanes(&lanes, [0, 2, 0, 127])?
            }
            Self::ControlBranch => {
                let [c, a, b, ..] = TAPS;
                let lanes = [0, 1, 0, 1].map(|flag| Lane {
                    taps: vec![flag, 4, 9],
                    ops: bennett(&[Op::Cswap { c, a, b }], &[Op::Xor { d: OUT, s: a }]),
                    registers: vec![],
                });
                checked_lanes(&lanes, [4, 9, 4, 9])?
            }
            _ => return Err(PartitionError::Pricing("missing digital kernel".into())),
        };
        if !reverses(&run) {
            return Err(PartitionError::Pricing("array reversal failed".into()));
        }
        Ok(run)
    }

    fn prices(self, prices: &Prices, rate: f64) -> Result<StagePrices, PartitionError> {
        let mapping = map_adiabatic_run(&self.digital()?, prices);
        let digital = StageCost {
            energy_j: 0.5 * mapping.clocked_energy_j_lo + 0.5 * mapping.clocked_energy_j_hi,
            latency_s: mapping.cycle_latency_s,
            fidelity: 1.0,
        };
        let mut row = StagePrices {
            digital,
            si: None,
            ln: None,
        };
        if let Some(kernel) = self.kernel() {
            let mesh = kernel.mesh().map_err(PartitionError::Pricing)?;
            let optical = |tech| {
                let mut link =
                    OpticalBudgetConfig::preset(tech, mesh.num_modes(), mesh.stages().len(), rate);
                link.transceiver_energy_per_mode_j = 0.0;
                link.eo_oe_latency_s = 0.0;
                let budget = evaluate_optical_budget(&link)
                    .map_err(|e| PartitionError::Pricing(e.to_string()))?;
                Ok::<_, PartitionError>(StageCost {
                    energy_j: budget.p_total_w / rate,
                    latency_s: budget.latency_s,
                    fidelity: budget.unitary_fidelity,
                })
            };
            row.si = Some(optical(ModulatorTech::ThermoOpticSi)?);
            row.ln = Some(optical(ModulatorTech::ElectroOpticLiNbO3)?);
        }
        Ok(row)
    }
}

fn checked_lanes(lanes: &[Lane], expected: [i32; 4]) -> Result<Run, PartitionError> {
    let (actual, run) = lanes::run(lanes)?;
    if actual != expected {
        return Err(PartitionError::Pricing("lane reference mismatch".into()));
    }
    Ok(run)
}

/// One stage in execution order.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct StageSpec {
    /// Human-readable identifier, independent of pricing.
    pub name: String,
    /// Operation to execute.
    pub kind: StageKind,
}

/// Fixed [I] UNCALIBRATED per-vector boundary prices. The default is an
/// ideal free interface. Si ↔ LiNbO₃ uses the direct chip crossing only.
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct EoeOverhead {
    /// Modulator/DAC energy in joules.
    pub e_to_o_energy_j: f64,
    /// Modulator/DAC delay in seconds.
    pub e_to_o_latency_s: f64,
    /// Detector/ADC energy in joules.
    pub o_to_e_energy_j: f64,
    /// Detector/ADC delay in seconds.
    pub o_to_e_latency_s: f64,
    /// Inter-chip optical handoff energy in joules.
    pub chip_crossing_energy_j: f64,
    /// Inter-chip optical handoff delay in seconds.
    pub chip_crossing_latency_s: f64,
}

/// Optimize one end-to-end figure.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PartitionObjective {
    /// Least total energy.
    MinEnergy,
    /// Least serial latency.
    MinLatency,
    /// Least product of total energy and total latency.
    MinEdp,
}

/// One invocation of an ordered pipeline and its inclusive constraints.
/// The catalogue uses [`StageSpec`]. Already scheduled pipelines can use
/// [`StagePrices`] directly without inventing catalogue operations.
#[derive(Clone, Debug, PartialEq)]
pub struct PipelineSpec<T = StageSpec> {
    /// Between one and MAX_STAGES operations.
    pub stages: Vec<T>,
    /// Optical symbol rate in hertz.
    pub f_sym_hz: f64,
    /// Boundary costs per vector.
    pub overhead: EoeOverhead,
    /// Input arrives electronically.
    pub host_entry: bool,
    /// Output must return electronically.
    pub host_exit: bool,
    /// Primary optimization criterion.
    pub objective: PartitionObjective,
    /// Optional upper bound in seconds including host conversions.
    pub max_latency_s: Option<f64>,
    /// Optional lower bound on the product of all stage fidelities.
    pub min_cumulative_fidelity: Option<f64>,
}

impl<T> PipelineSpec<T> {
    fn validate(&self) -> Result<(), PartitionError> {
        let b = self.overhead;
        let charges = [
            b.e_to_o_energy_j,
            b.e_to_o_latency_s,
            b.o_to_e_energy_j,
            b.o_to_e_latency_s,
            b.chip_crossing_energy_j,
            b.chip_crossing_latency_s,
        ];
        if !(1..=MAX_STAGES).contains(&self.stages.len())
            || !(1.0..=MAX_SYMBOL_RATE_HZ).contains(&self.f_sym_hz)
            || !charges.iter().all(|x| x.is_finite() && *x >= 0.0)
            || self
                .max_latency_s
                .is_some_and(|x| !x.is_finite() || x < 0.0)
            || self
                .min_cumulative_fidelity
                .is_some_and(|x| !(0.0..=1.0).contains(&x))
        {
            return Err(PartitionError::InvalidInput);
        }
        Ok(())
    }
}

/// Computation alone, excluding domain transitions.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct StageCost {
    /// Energy per invocation in joules.
    pub energy_j: f64,
    /// Latency in seconds.
    pub latency_s: f64,
    /// Multiplicative stage fidelity.
    pub fidelity: f64,
}

/// Prices used for one stage. Missing prices denote infeasible mappings.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct StagePrices {
    /// Clocked ledger midpoint and cycle time.
    pub digital: StageCost,
    /// One silicon mesh traversal.
    pub si: Option<StageCost>,
    /// One lithium niobate mesh traversal.
    pub ln: Option<StageCost>,
}

impl StagePrices {
    /// Lookup by target.
    pub fn cost(self, domain: Domain) -> Option<StageCost> {
        match domain {
            Domain::Adiabatic2Lal => Some(self.digital),
            Domain::PhotonicSi => self.si,
            Domain::PhotonicLn => self.ln,
        }
    }
}

/// End-to-end accounting, including all requested boundaries.
#[derive(Clone, Debug, PartialEq)]
pub struct Partition {
    /// One domain per stage in execution order.
    pub assignment: Vec<Domain>,
    /// Count each electronic-to-optical or optical-to-electronic conversion once.
    pub eoe_crossings: usize,
    /// Direct optical chip changes, counted separately.
    pub chip_crossings: usize,
    /// Computation and conversion energy in joules.
    pub total_energy_j: f64,
    /// Serial latency in seconds.
    pub total_latency_s: f64,
    /// Total energy times total latency.
    pub edp_js: f64,
    /// Product of stage fidelities.
    pub cumulative_fidelity: f64,
    /// Fraction of digital baseline energy saved, negative for higher cost.
    pub energy_savings_vs_2lal: f64,
    /// Baselines remain visible even when they violate the requested bounds.
    pub meets_constraints: bool,
}

/// Optimal placement and uniform baselines for the same workload.
#[derive(Clone, Debug, PartialEq)]
pub struct HybridPartitionReport {
    /// Full input assumptions.
    pub spec: PipelineSpec,
    /// Actual calibration label of the stage-2 pick.
    pub stage2_label: String,
    /// Stage costs in pipeline order.
    pub prices: Vec<StagePrices>,
    /// All digital, independent of hard bounds.
    pub all_2lal: Partition,
    /// All silicon if every stage is linear.
    pub all_photonic_si: Option<Partition>,
    /// All lithium niobate if every stage is linear.
    pub all_photonic_ln: Option<Partition>,
    /// Globally optimal feasible placement.
    pub optimal_hybrid: Partition,
}

/// Failures never return a partial or approximate solution.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PartitionError {
    /// Unsupported inputs or non-finite charges.
    InvalidInput,
    /// Array execution or device model error.
    Pricing(String),
    /// No assignment satisfies all constraints.
    Infeasible,
    /// Floating-point accounting exceeded its range.
    NumericOverflow,
    /// The exact Pareto frontier exceeds the retained-state limit.
    FrontierTooLarge,
}

impl fmt::Display for PartitionError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "hybrid partition failed ({self:?})")
    }
}

impl std::error::Error for PartitionError {}

impl From<KernelError> for PartitionError {
    fn from(err: KernelError) -> Self {
        Self::Pricing(format!("{err:?}"))
    }
}

/// Execute and price each distinct kernel once, then optimize the ordered pipeline.
pub fn solve_optimal_partition(
    spec: &PipelineSpec,
) -> Result<HybridPartitionReport, PartitionError> {
    spec.validate()?;
    let ledger = report_prices().map_err(PartitionError::Pricing)?;
    let mut catalog = BTreeMap::new();
    let mut prices = Vec::with_capacity(spec.stages.len());
    for stage in &spec.stages {
        if let std::collections::btree_map::Entry::Vacant(entry) = catalog.entry(stage.kind) {
            entry.insert(stage.kind.prices(&ledger, spec.f_sym_hz)?);
        }
        prices.push(catalog[&stage.kind]);
    }
    dp::solve(spec, prices, ledger.label())
}
