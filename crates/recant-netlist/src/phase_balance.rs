#![doc = "Bounded retiming with physical supply feedback and exact output verification."]

mod graph;
mod search;

use crate::adiabatic::{AdiabaticCellKind as Kind, AdiabaticNetlist};
use crate::equiv::verify_retiming;
use crate::physical_spec::{PhysicalTarget, PhysicalTargetSpec};
use crate::timing::analyze_adiabatic;
use std::cmp::Ordering;

/// Loading of one complete static schedule, in physical phase order.
#[derive(Clone, Debug, PartialEq)]
pub struct PhaseHistogram {
    /// Capacitance per phase, in farads.
    pub capacitance_f: Vec<f64>,
    /// Modulation depth from the extreme phase loads.
    pub modulation_depth: f64,
    /// Maximum divided by mean, zero for an unloaded clock.
    pub peak_to_mean: f64,
    /// Population standard deviation, farads.
    pub std_dev_f: f64,
    /// Estimated maximum RC delay difference, seconds.
    pub skew_s: f64,
    /// Last stage, in phase steps after input.
    pub latency: usize,
    /// Total alignment buffers.
    pub buffers: u64,
}

/// Evidence for the selected schedule.
#[derive(Clone, Debug, PartialEq)]
pub struct PhaseBalanceReport {
    /// Source kernel.
    pub name: String,
    /// Complete model and acceptance limits.
    pub spec: PhysicalTargetSpec,
    /// Unmodified pipeline.
    pub before: PhaseHistogram,
    /// Verified pipeline.
    pub after: PhaseHistogram,
    /// Percentage decrease in population variance, zero for zero initial variance.
    pub variance_reduction_pct: f64,
    /// Net increase in alignment buffers, zero if none were added.
    pub added_alignment_buffers: u64,
    /// Whether the selected schedule meets the skew budget.
    pub skew_passed: bool,
    /// Whether both pipelines passed adjacency and exact equivalence.
    pub functional_equivalence_verified: bool,
}

/// Separate integer counts keep trials independent of floating-point update order.
#[derive(Clone, Copy, Default, PartialEq, Eq)]
struct Loads {
    devices: [u64; 8],
    buffers: [u64; 8],
}

impl Loads {
    fn measure(net: &AdiabaticNetlist, phases: usize) -> Self {
        let mut loads = Self::default();
        for stage in &net.stages {
            let phase = stage.index % phases;
            for cell in &stage.cells {
                if cell.kind == Kind::Buffer {
                    loads.buffers[phase] += 1;
                } else {
                    loads.devices[phase] += cell.kind.transistor_count(net.family);
                }
            }
        }
        loads
    }

    fn assess(&self, spec: &PhysicalTargetSpec, latency: usize) -> Score {
        let mut cap = [0.0; 8];
        let active = &mut cap[..spec.phase_count];
        let mut min = f64::INFINITY;
        let mut max = 0.0_f64;
        for (i, c) in active.iter_mut().enumerate() {
            *c = self.devices[i] as f64 * spec.unit_gate_cap_f
                + self.buffers[i] as f64 * spec.buffer_cap_f;
            min = min.min(*c);
            max = max.max(*c);
        }
        let n = active.len() as f64;
        let mean = active.iter().sum::<f64>() / n;
        let variance = if min == max {
            0.0
        } else {
            active.iter().map(|c| (c - mean).powi(2)).sum::<f64>() / n
        };
        let m = if min == max {
            0.0
        } else {
            (max - min) / (max + min)
        };
        let skew = (max - min) * spec.drive_resistance_ohm;
        Score {
            feasible: max <= spec.max_phase_cap_f
                && skew <= spec.max_skew_s
                && m <= spec.max_phase_imbalance_ratio,
            m,
            variance,
            latency,
            skew,
            cap,
            buffers: self.buffers.iter().sum(),
            peak_to_mean: if mean == 0.0 { 0.0 } else { max / mean },
        }
    }
}

#[derive(Clone, Copy)]
struct Score {
    feasible: bool,
    m: f64,
    variance: f64,
    latency: usize,
    buffers: u64,
    skew: f64,
    cap: [f64; 8],
    peak_to_mean: f64,
}

impl Score {
    fn better(self, other: Self) -> bool {
        other
            .feasible
            .cmp(&self.feasible)
            .then(self.m.total_cmp(&other.m))
            .then(self.variance.total_cmp(&other.variance))
            .then(self.latency.cmp(&other.latency))
            .then(self.buffers.cmp(&other.buffers))
            == Ordering::Less
    }

    fn histogram(self, n: usize) -> PhaseHistogram {
        PhaseHistogram {
            capacitance_f: self.cap[..n].to_vec(),
            modulation_depth: self.m,
            peak_to_mean: self.peak_to_mean,
            std_dev_f: self.variance.sqrt(),
            skew_s: self.skew,
            latency: self.latency,
            buffers: self.buffers,
        }
    }
}

/// Retain the best feasible placement found within one extra clock period.
/// Trial placements use exact shared buffer counts. Rebuild only the winner,
/// remeasure it and verify both graphs before releasing a schedule. An error
/// means no verified result, not a proof of infeasibility.
pub fn schedule_phase_balanced(
    net: &AdiabaticNetlist,
    spec: &PhysicalTargetSpec,
) -> Result<(AdiabaticNetlist, PhaseBalanceReport), String> {
    spec.validate()?;
    if spec.target != PhysicalTarget::RtwoResonantMesh8Tap && spec.family() != Some(net.family) {
        return Err("target does not drive this cell library".into());
    }
    analyze_adiabatic(net).map_err(|e| e.to_string())?;
    let n = spec.phase_count;
    let base = Loads::measure(net, n);
    let before = base.assess(spec, net.terminal_stage());
    let (scheduled, predicted) = if before.variance == 0.0 && before.feasible && before.buffers == 0
    {
        (net.clone(), base)
    } else {
        search::choose(net, spec, base)?
    };
    verify_retiming(net, &scheduled).map_err(|e| e.to_string())?;
    let measured = Loads::measure(&scheduled, n);
    let after = measured.assess(spec, scheduled.terminal_stage());
    if measured != predicted || !after.feasible {
        return Err("no schedule met the verified phase load and skew limits".into());
    }
    Ok((scheduled, comparison_report(net, spec, before, after)))
}

fn comparison_report(
    net: &AdiabaticNetlist,
    spec: &PhysicalTargetSpec,
    before: Score,
    after: Score,
) -> PhaseBalanceReport {
    let n = spec.phase_count;
    PhaseBalanceReport {
        name: net.name.clone(),
        spec: *spec,
        before: before.histogram(n),
        after: after.histogram(n),
        variance_reduction_pct: if before.variance == 0.0 {
            0.0
        } else {
            100.0 * (1.0 - after.variance / before.variance)
        },
        added_alignment_buffers: after.buffers.saturating_sub(before.buffers),
        skew_passed: after.skew <= spec.max_skew_s,
        functional_equivalence_verified: true,
    }
}

impl PhaseBalanceReport {
    /// Bind the physical evidence to both graphs before using it for emission.
    pub(crate) fn check_pair(
        &self,
        base: &AdiabaticNetlist,
        balanced: &AdiabaticNetlist,
    ) -> Result<(), String> {
        let spec = &self.spec;
        spec.validate()?;
        if spec.target != PhysicalTarget::RtwoResonantMesh8Tap && spec.family() != Some(base.family)
        {
            return Err("target does not drive this cell library".into());
        }
        verify_retiming(base, balanced).map_err(|e| e.to_string())?;
        let score = |net: &AdiabaticNetlist| {
            Loads::measure(net, spec.phase_count).assess(spec, net.terminal_stage())
        };
        let after = score(balanced);
        if !after.feasible || *self != comparison_report(base, spec, score(base), after) {
            return Err("phase report disagrees with the pipelines or load limits".into());
        }
        Ok(())
    }
}
