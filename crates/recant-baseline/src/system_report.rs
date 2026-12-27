#![doc = "System decisions per logical operation at TT 0.70 V. The measured
500 MHz Baseline A input stays fixed across the three temperature scenarios.
The transferable part is its energy and cycles per proxy operation. Architecture
comparisons, including the RV32I proxy, are [I] UNCALIBRATED."]

mod render;
pub(crate) mod workloads;

use crate::system_envelope::{
    FrequencyEnvelope, SystemArchKind, SystemConfig, SystemEnvelope, SystemPoint, ThermalCorner,
    Thresholds,
};

pub use workloads::{MeasuredAnchor, WorkloadProfile, workloads};

/// The nominal grid includes the stage-2 pick and extends beyond the energy valley.
pub const FREQUENCIES_HZ: [f64; 5] = [1e5, 1e6, 1e7, 1e8, 1e9];

/// Objective evaluated independently at a given workload and corner.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Objective {
    /// Energy per logical operation.
    MinEnergyPerOp,
    /// Energy-delay product per logical operation.
    MinEdpPerOp,
}

impl Objective {
    /// Select by metric, then canonical architecture order, then lower clock.
    pub fn winner(self, curves: &[FrequencyEnvelope]) -> Option<SystemPoint> {
        let point = |curve: &FrequencyEnvelope| match self {
            Self::MinEnergyPerOp => curve.min_energy,
            Self::MinEdpPerOp => curve.min_edp,
        };
        let cost = |pt: &SystemPoint| match self {
            Self::MinEnergyPerOp => pt.energy_per_op_j,
            Self::MinEdpPerOp => pt.edp_per_op_js,
        };
        curves.iter().map(point).min_by(|a, b| {
            cost(a)
                .total_cmp(&cost(b))
                .then(a.arch.cmp(&b.arch))
                .then(a.freq_hz.total_cmp(&b.freq_hz))
        })
    }
}

/// Winners after continuously optimizing clock at one traffic and WPE setting.
#[derive(Clone, Debug, PartialEq)]
pub struct Decision {
    /// Actual bits per logical operation.
    pub link_bits_per_op: f64,
    /// Laser wall-plug efficiency.
    pub eta_wpe: f64,
    /// Winning architecture and point for energy.
    pub min_energy_per_op: SystemPoint,
    /// Winning architecture and point for EDP.
    pub min_edp_per_op: SystemPoint,
    /// All five frequency envelopes in canonical order.
    pub curves: Vec<FrequencyEnvelope>,
}

fn decision(cfg: SystemConfig, corner: ThermalCorner) -> Result<Decision, String> {
    let model = SystemEnvelope::new(cfg, corner)?;
    let curves = SystemArchKind::ALL
        .into_iter()
        .map(|arch| {
            model.solve(
                arch,
                FREQUENCIES_HZ[0],
                FREQUENCIES_HZ[FREQUENCIES_HZ.len() - 1],
            )
        })
        .collect::<Result<Vec<_>, _>>()?;
    Ok(Decision {
        link_bits_per_op: cfg.link_bits_per_op,
        eta_wpe: cfg.eta_wpe,
        min_energy_per_op: Objective::MinEnergyPerOp
            .winner(&curves)
            .ok_or("empty curves")?,
        min_edp_per_op: Objective::MinEdpPerOp
            .winner(&curves)
            .ok_or("empty curves")?,
        curves,
    })
}

/// One nominal frequency sample with its analytical thresholds.
#[derive(Clone, Debug, PartialEq)]
pub struct Sample {
    /// Thresholds computed independently of the sweep grid.
    pub thresholds: Thresholds,
    /// Five component ledgers at this clock, with CMOS held fixed.
    pub points: Vec<SystemPoint>,
}

/// Nominal decisions and independent sensitivity cases.
#[derive(Clone, Debug, PartialEq)]
pub struct CornerReport {
    /// The temperature projected for this comparison.
    pub corner: ThermalCorner,
    /// Headline winners at the workload's specified traffic and WPE.
    pub nominal: Decision,
    /// Frequency grid including the 10 MHz reference point.
    pub samples: Vec<Sample>,
    /// Full cross product of half, nominal and double traffic with 10%, 25% and 50% WPE.
    pub sensitivity: Vec<Decision>,
}

fn evaluate_corner(cfg: SystemConfig, corner: ThermalCorner) -> Result<CornerReport, String> {
    let model = SystemEnvelope::new(cfg, corner)?;
    let nominal = decision(cfg, corner)?;
    let mut samples = Vec::new();
    for freq in FREQUENCIES_HZ {
        let points = SystemArchKind::ALL
            .into_iter()
            .map(|arch| model.evaluate(arch, freq))
            .collect::<Result<_, _>>()?;
        samples.push(Sample {
            thresholds: model.thresholds(freq)?,
            points,
        });
    }
    let mut sensitivity = Vec::new();
    for scale in [0.5, 1.0, 2.0] {
        for eta_wpe in [0.10, 0.25, 0.50] {
            let varied = SystemConfig {
                link_bits_per_op: scale * cfg.link_bits_per_op,
                eta_wpe,
                ..cfg
            };
            sensitivity.push(if varied == cfg {
                nominal.clone()
            } else {
                decision(varied, corner)?
            });
        }
    }
    Ok(CornerReport {
        corner,
        nominal,
        samples,
        sensitivity,
    })
}

/// One workload evaluated at all standard temperatures.
#[derive(Clone, Debug, PartialEq)]
pub struct WorkloadReport {
    /// Input counts, assumptions and anchor.
    pub profile: WorkloadProfile,
    /// Thermal projections in increasing temperature order.
    pub corners: Vec<CornerReport>,
}

/// Reproducible system decision pack.
#[derive(Clone, Debug, PartialEq)]
pub struct SystemReport {
    /// Workload results in input order.
    pub workloads: Vec<WorkloadReport>,
}

/// Run a bounded list of profiles with configurable system assumptions.
pub fn evaluate_system_report(profiles: &[WorkloadProfile]) -> Result<SystemReport, String> {
    if !(1..=64).contains(&profiles.len()) {
        return Err("expected 1 to 64 workload profiles".into());
    }
    let mut workloads = Vec::new();
    for profile in profiles {
        let corners = ThermalCorner::ALL
            .into_iter()
            .map(|corner| evaluate_corner(profile.config, corner))
            .collect::<Result<_, _>>()?;
        workloads.push(WorkloadReport {
            profile: profile.clone(),
            corners,
        });
    }
    Ok(SystemReport { workloads })
}

/// Evaluate the five standard Recant profiles.
pub fn system_breakeven() -> Result<SystemReport, String> {
    evaluate_system_report(&workloads()?)
}
