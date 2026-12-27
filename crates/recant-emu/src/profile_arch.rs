//! `[I] UNCALIBRATED` analytical per-opcode-class weights. These relative
//! units compare where each model spends work within a run. They carry
//! no physical units or claim of measured performance across targets.

use crate::profile::OpcodeClass;
use crate::profile_stack::{StackCounts, StackPath, StackProfile};

/// `[I] UNCALIBRATED` analytical target used for dynamic attribution.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ArchKind {
    /// PISA-T instruction count, one unit for every completed instruction.
    PisaT,
    /// 2LAL/S2LAL. Low gate costs, expensive memory and retention, and
    /// a large Landauer penalty for destroying a word.
    Adiabatic2Lal,
    /// Eight-phase resonant clock. Pipelined arithmetic amortizes clock
    /// delivery, while memory and control require phase alignment.
    Rtwo8Phase,
    /// Clements MZI mesh. Passive crossings are free, switching is active,
    /// and memory and I/O require electrical conversion.
    OpticalMzi,
}

impl ArchKind {
    /// Architectures in canonical report order.
    pub const ALL: [Self; 4] = [
        Self::PisaT,
        Self::Adiabatic2Lal,
        Self::Rtwo8Phase,
        Self::OpticalMzi,
    ];

    /// Stable machine-readable name.
    pub const fn name(self) -> &'static str {
        match self {
            Self::PisaT => "pisa_t",
            Self::Adiabatic2Lal => "adiabatic_2lal",
            Self::Rtwo8Phase => "rtwo_8phase",
            Self::OpticalMzi => "optical_mzi",
        }
    }

    /// `[I] UNCALIBRATED` relative units in [`OpcodeClass::ALL`] order:
    /// arithmetic, bitwise, swap, branch, memory, call, park/wake,
    /// burn, I/O, other. Integer weights make folded exports exact.
    pub const fn weights(self) -> [u32; 10] {
        match self {
            Self::PisaT => [1; 10],
            Self::Adiabatic2Lal => [3, 2, 1, 4, 16, 5, 12, 128, 24, 1],
            Self::Rtwo8Phase => [2, 1, 1, 8, 16, 8, 8, 128, 24, 1],
            Self::OpticalMzi => [8, 4, 0, 6, 32, 6, 12, 128, 40, 1],
        }
    }

    pub(crate) fn contributions(self, counts: &[u64; 10]) -> [u128; 10] {
        let weights = self.weights();
        std::array::from_fn(|i| u128::from(counts[i]) * u128::from(weights[i]))
    }

    /// Exact relative cost of an opcode histogram in [`OpcodeClass::ALL`] order.
    pub fn cost(self, counts: &[u64; 10]) -> u128 {
        self.contributions(counts).iter().sum()
    }
}

impl StackCounts {
    /// Cost exclusive of callees under the selected model.
    pub fn self_cost(&self, arch: ArchKind) -> f64 {
        arch.cost(&self.self_opcodes) as f64
    }

    /// Cost of this frame and its complete subtree under the selected model.
    pub fn inclusive_cost(&self, arch: ArchKind) -> f64 {
        arch.cost(&self.inclusive_opcodes) as f64
    }
}

/// Dynamic cost of one path under one model.
#[derive(Clone, Debug, PartialEq)]
pub struct StackCost<'a> {
    /// Path in the source profile.
    pub path: &'a StackPath,
    /// Cost exclusive of callees.
    pub self_cost: f64,
    /// Cost including callees.
    pub inclusive_cost: f64,
}

/// `[I] UNCALIBRATED` architecture breakdown of one execution.
#[derive(Clone, Debug, PartialEq)]
pub struct ArchCostSummary<'a> {
    /// Model used for the summary.
    pub arch: ArchKind,
    /// Sum of all self costs, also the root inclusive cost.
    pub total_cost: f64,
    /// Contribution of each class in [`OpcodeClass::ALL`] order.
    pub opcode_costs: [f64; 10],
    /// Largest contributor, first in canonical order on ties, absent for zero cost.
    pub dominant_class: Option<OpcodeClass>,
    /// Share of total cost due to the dominant class, zero for zero cost.
    pub dominant_share_pct: f64,
    /// Descending self cost, then lexicographic path.
    pub hotspots: Vec<StackCost<'a>>,
}

pub(crate) fn dominant(costs: &[u128; 10]) -> (Option<OpcodeClass>, f64) {
    let total: u128 = costs.iter().sum();
    if total == 0 {
        return (None, 0.0);
    }
    let top = OpcodeClass::ALL
        .into_iter()
        .rev()
        .max_by_key(|&c| costs[c as usize])
        .unwrap();
    (Some(top), 100.0 * costs[top as usize] as f64 / total as f64)
}

impl StackProfile {
    /// Attribute one execution to a target without re-running the machine.
    pub fn arch_cost(&self, arch: ArchKind) -> ArchCostSummary<'_> {
        let costs = arch.contributions(&self.root().inclusive_opcodes);
        let (dominant_class, dominant_share_pct) = dominant(&costs);
        let mut hotspots: Vec<_> = self
            .paths
            .iter()
            .map(|(path, row)| StackCost {
                path,
                self_cost: row.self_cost(arch),
                inclusive_cost: row.inclusive_cost(arch),
            })
            .collect();
        hotspots.sort_by(|a, b| b.self_cost.total_cmp(&a.self_cost));
        ArchCostSummary {
            arch,
            total_cost: costs.iter().sum::<u128>() as f64,
            opcode_costs: costs.map(|cost| cost as f64),
            dominant_class,
            dominant_share_pct,
            hotspots,
        }
    }
}
