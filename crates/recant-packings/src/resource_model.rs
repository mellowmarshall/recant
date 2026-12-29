//! Analytical reversible gate counts and serial-schedule workspace bounds.

use serde::{Deserialize, Serialize};

use crate::fixed::Layout;
use crate::linear::{Linear, Tile};

/// Reversible gate counts across linear additions, copies, and signed partial-product multipliers.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct GateCounts {
    /// CNOT gates spent in linear-plane Cuccaro adders (forward + reverse).
    pub adder_cnot: u64,
    /// Toffoli gates spent in linear-plane Cuccaro adders (forward + reverse).
    pub adder_toffoli: u64,
    /// CNOT gates spent copying operands, shifted inputs, and outputs.
    pub copy_cnot: u64,
    /// CNOT gates spent inside signed partial-product multipliers (forward + reverse).
    pub multiplier_cnot: u64,
    /// Toffoli gates spent inside signed partial-product multipliers (forward + reverse).
    pub multiplier_toffoli: u64,
    /// Total CNOT gates (`adder_cnot + copy_cnot + multiplier_cnot`).
    pub total_cnot: u64,
    /// Total Toffoli gates (`adder_toffoli + multiplier_toffoli`).
    pub total_toffoli: u64,
}

/// Serial-schedule reversible ancilla and total workspace bit counts.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct WorkspaceCounts {
    /// Peak ancilla bits required by the serial schedule.
    pub ancilla_bits: u64,
    /// Total workspace bits (`ancilla_bits` + reserved input/output registers).
    pub workspace_bits: u64,
}

/// Combined gate and workspace report from bit-sliced reversible replay.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct ReplayCounts {
    /// Gate breakdown.
    #[serde(flatten)]
    pub gates: GateCounts,
    /// Ancilla and total workspace bit counts.
    #[serde(flatten)]
    pub workspace: WorkspaceCounts,
}

/// Summarized gate and shift copy profile of one linear plane.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct CopyProfile {
    /// Number of two-input gates in the plane.
    pub adds: u64,
    /// Total operand word-copy multiplicities (`1` for left tap, `2` for right tap when non-zero).
    pub words: u64,
    /// Total low-bit copy CNOTs omitted due to left shifts.
    pub omitted: u64,
}

pub(crate) fn bit_length_i128(v: i128) -> usize {
    let a = v.unsigned_abs();
    if a == 0 {
        0
    } else {
        (128 - a.leading_zeros()) as usize
    }
}

/// Analytical serial-schedule peak ancilla and total workspace bit counts.
#[must_use]
pub fn workspace(tile: &Tile, bits: usize, widths: Layout) -> WorkspaceCounts {
    let left = widths.left as u64;
    let right = widths.right as u64;
    let acc = widths.accumulator as u64;
    let product = left + right;
    let mut retained = 0u64;
    let mut peak = 0u64;
    for (plane, width) in [(&tile.u, left), (&tile.v, right)] {
        if !plane.gates.is_empty() {
            retained += (plane.gates.len() as u64) * width;
            peak = peak.max(retained + width + 1);
        }
    }
    retained += (tile.rank() as u64) * product;
    let padding: u64 = [&tile.u, &tile.v]
        .iter()
        .map(|plane| u64::from(plane.outputs.iter().any(|t| t.scale > 1)))
        .sum();
    peak = peak.max(retained + product + 1 + padding);
    if !tile.w.gates.is_empty() {
        peak = peak.max(retained + (tile.w.gates.len() as u64 + 1) * acc + 1);
    }
    let n_log2 = (usize::BITS - tile.n.leading_zeros() - 1) as u64;
    let io = ((tile.n * tile.n) as u64) * (4 * (bits as u64) + n_log2);
    WorkspaceCounts {
        ancilla_bits: peak,
        workspace_bits: peak + io,
    }
}

/// Precompute the word-copy and shift-omission profile of a linear plane.
#[must_use]
pub fn copy_profile(plane: &Linear) -> CopyProfile {
    let mut words = 0u64;
    let mut omitted = 0u64;
    for &(a, b) in &plane.gates {
        for (tap, repeat) in [(a, 1u64), (b, 2u64)] {
            if tap.scale != 0 {
                words += repeat;
                omitted += repeat * ((bit_length_i128(tap.scale) - 1) as u64);
            }
        }
    }
    CopyProfile {
        adds: plane.gates.len() as u64,
        words,
        omitted,
    }
}

/// Analytical gate counts matching full forward+reverse bit-sliced Cuccaro replay.
#[must_use]
pub fn gate_counts(
    tile: &Tile,
    bits: usize,
    widths: Layout,
    profiles: &[CopyProfile; 3],
) -> GateCounts {
    let left = widths.left as u64;
    let right = widths.right as u64;
    let acc = widths.accumulator as u64;
    let mut linear_adds = 0u64;
    let mut copies = 0u64;
    for (profile, width) in profiles.iter().zip([left, right, acc]) {
        linear_adds += profile.adds * width;
        copies += profile.words * width - profile.omitted;
    }
    let n_log2 = (usize::BITS - tile.n.leading_zeros() - 1) as u64;
    copies = 2 * copies + ((tile.n * tile.n) as u64) * (2 * (bits as u64) + n_log2);
    let partial = (tile.rank() as u64) * right * (2 * left + right + 1) / 2;
    let adder_cnot = 8 * linear_adds;
    let adder_toffoli = 4 * linear_adds;
    let multiplier_cnot = 8 * partial;
    let multiplier_toffoli = 8 * partial;
    GateCounts {
        adder_cnot,
        adder_toffoli,
        copy_cnot: copies,
        multiplier_cnot,
        multiplier_toffoli,
        total_cnot: 8 * (linear_adds + partial) + copies,
        total_toffoli: 4 * linear_adds + 8 * partial,
    }
}
