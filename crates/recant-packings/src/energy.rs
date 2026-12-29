//! Reversible gate-count energy sweep (`8..=64` bits), break-even crossovers, and width-scaled MAC comparison.

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};

use crate::dyadic::format_reduced_fraction;
use crate::fixed::{FixedBench, checked_layout};
use crate::linear::Tile;
use crate::reversible::{GateCounts, WorkspaceCounts, copy_profile, gate_counts, workspace};

/// Single-bit CNOT proxy energy price in attojoules (WIN-S10 XOR2 reference).
pub const CNOT_AJ: u64 = 1070;

/// Bit widths emitted in the final JSON/CSV report.
pub const REPORT_BITS: [usize; 6] = [8, 16, 24, 32, 48, 64];

/// Inclusive lower bound of the integer width sweep.
pub const SWEEP_MIN_BITS: usize = 8;

/// Inclusive upper bound of the integer width sweep.
pub const SWEEP_MAX_BITS: usize = 64;

/// Energy model pricing basis and assumptions.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct PriceBasis {
    /// CNOT energy proxy in attojoules.
    #[serde(rename = "cnot_aJ")]
    pub cnot_aj: u64,
    /// Provenance of the CNOT proxy price.
    pub source: String,
    /// Reference-only ternary MAC note excluded from integer multiplier pricing.
    pub reference_only: String,
    /// Definition of CNOT and equal-gate sensitivity estimates.
    pub estimate: String,
    /// Definition of dimensionless product/bit-add break-even thresholds.
    pub threshold: String,
    /// Definition of first-win width sweep.
    pub widths: String,
    /// Explanation of the additive width-scaled MAC comparison fields.
    pub width_scaled_mac: String,
}

/// Construct the canonical `PRICE_BASIS` descriptor matching `scripts/packings/energy.py` plus width-scaled MAC notes.
#[must_use]
pub fn price_basis() -> PriceBasis {
    PriceBasis {
        cnot_aj: CNOT_AJ,
        source: "WIN-S10 single-bit XOR2 used as a CNOT proxy. No measured Toffoli price."
            .to_string(),
        reference_only: "WIN-S11 R4LAL_2S_MAC_ROW_HIER_V2 at 63.60 fJ/MAC uses 2-bit activations, ternary weights (active ±1) and a 4-bit accumulator, two active MACs per PE per cycle. Excluded from integer multiplier pricing."
            .to_string(),
        estimate: "CNOT component in fJ plus total_toffoli times the unknown Toffoli price. Equal-gate sensitivity assumes one CNOT price per Toffoli. Includes copies and reversal. Excludes routing, storage and clock energy."
            .to_string(),
        threshold: "A hypothetical uniform product price divided by the price of one forward bit addition. Strict inequalities exclude ties. Ratios 10 and 30 are dimensionless scenarios, independent of the gate estimates. Negative deltas save forward bit-add equivalents."
            .to_string(),
        widths: "First strict win in the integer sweep from 8 through 64 input bits. Both gate types must fall for a strict win independent of their relative price. Null means no win in this range. Gate counts are derived from the same schedule and checked against full replay at 8 and 16 bits."
            .to_string(),
        width_scaled_mac: "word_add_width_scaled_pj prices guarded left x right multipliers and guarded word additions at equal-gate CNOT_AJ (in pJ), alongside flat_mac_word_add_pj (unscaled b x b proxy) and width_scaled_mac_equivalent = rank * (left_bits * right_bits) / b^2. Both additive pJ proxies include forward and reverse multiplier/adder gates and exclude copy CNOTs (unlike cnot_fJ and equal_gate_fJ, which include copies and reversal)."
            .to_string(),
    }
}

/// First strict win widths (`8..=64`) against `schoolbook` and `Strassen` baselines.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct FirstWinBits {
    /// First width where `total_cnot` strictly beats `schoolbook`.
    pub schoolbook_total_cnot: Option<usize>,
    /// First width where `total_toffoli` strictly beats `schoolbook`.
    pub schoolbook_total_toffoli: Option<usize>,
    /// First width where `total_gates` strictly beats `schoolbook`.
    pub schoolbook_total_gates: Option<usize>,
    /// First width where both `total_cnot` and `total_toffoli` strictly beat `schoolbook`.
    pub schoolbook_both_gate_types: Option<usize>,
    /// First width where `total_cnot` strictly beats `Strassen`.
    #[serde(rename = "Strassen_total_cnot")]
    pub strassen_total_cnot: Option<usize>,
    /// First width where `total_toffoli` strictly beats `Strassen`.
    #[serde(rename = "Strassen_total_toffoli")]
    pub strassen_total_toffoli: Option<usize>,
    /// First width where `total_gates` strictly beats `Strassen`.
    #[serde(rename = "Strassen_total_gates")]
    pub strassen_total_gates: Option<usize>,
    /// First width where both `total_cnot` and `total_toffoli` strictly beat `Strassen`.
    #[serde(rename = "Strassen_both_gate_types")]
    pub strassen_both_gate_types: Option<usize>,
}

/// Per-width reversible gate, workspace, energy, width-scaled MAC, and crossover summary.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct EnergyEntry {
    /// Guarded left plane bit width.
    pub left_bits: usize,
    /// Guarded right plane bit width.
    pub right_bits: usize,
    /// Guarded accumulator plane bit width.
    pub accumulator_bits: usize,
    /// Gate counts.
    #[serde(flatten)]
    pub gates: GateCounts,
    /// Serial workspace counts.
    #[serde(flatten)]
    pub workspace: WorkspaceCounts,
    /// Forward bit-additions across `(U, V, W)` (`adder_cnot / 8`).
    pub forward_bit_adds: u64,
    /// Sum of CNOT and Toffoli gates (`total_cnot + total_toffoli`).
    pub total_gates: u64,
    /// Linear-plane CNOT energy proxy in femtojoules.
    #[serde(rename = "adder_cnot_fJ")]
    pub adder_cnot_fj: f64,
    /// Multiplier CNOT energy proxy in femtojoules.
    #[serde(rename = "multiplier_cnot_fJ")]
    pub multiplier_cnot_fj: f64,
    /// Total CNOT energy proxy in femtojoules.
    #[serde(rename = "cnot_fJ")]
    pub cnot_fj: f64,
    /// Equal-gate (CNOT + Toffoli at `CNOT_AJ`) energy proxy in femtojoules.
    #[serde(rename = "equal_gate_fJ")]
    pub equal_gate_fj: f64,
    /// Multiplier operand area growth ratio `(left_bits * right_bits) / b^2`.
    pub operand_area_ratio: f64,
    /// Effective `b x b`-equivalent MAC count `rank * operand_area_ratio`.
    pub width_scaled_mac_equivalent: f64,
    /// Unscaled flat `b x b` MAC + `b`-bit word-add equal-gate proxy in picojoules.
    pub flat_mac_word_add_pj: f64,
    /// Guarded width-scaled `left x right` multiplier + guarded word-add equal-gate energy in picojoules.
    pub word_add_width_scaled_pj: f64,
    /// Dimensionless break-even product/bit-add ratio vs `schoolbook`.
    pub bit_add_break_even_vs_schoolbook: String,
    /// Net bit-add equivalent delta vs `schoolbook` at product/bit-add ratio `10`.
    pub bit_add_delta_vs_schoolbook_at_10: i64,
    /// Net bit-add equivalent delta vs `schoolbook` at product/bit-add ratio `30`.
    pub bit_add_delta_vs_schoolbook_at_30: i64,
    /// Dimensionless break-even product/bit-add ratio vs `Strassen`.
    #[serde(rename = "bit_add_break_even_vs_Strassen")]
    pub bit_add_break_even_vs_strassen: String,
    /// Net bit-add equivalent delta vs `Strassen` at product/bit-add ratio `10`.
    #[serde(rename = "bit_add_delta_vs_Strassen_at_10")]
    pub bit_add_delta_vs_strassen_at_10: i64,
    /// Net bit-add equivalent delta vs `Strassen` at product/bit-add ratio `30`.
    #[serde(rename = "bit_add_delta_vs_Strassen_at_30")]
    pub bit_add_delta_vs_strassen_at_30: i64,
    /// Whether this scheme sits on the `(total_cnot, total_toffoli)` Pareto frontier at this width.
    pub pareto_gates: bool,
}

/// Exact rational break-even inequality comparing `(rank, linear)` against `(base_rank, base_linear)`.
#[must_use]
pub fn crossover(rank: usize, linear: u64, base_rank: usize, base_linear: u64) -> String {
    let saved = (base_rank as i128) - (rank as i128);
    let diff = (linear as i128) - (base_linear as i128);
    if saved == 0 {
        return if linear < base_linear {
            "always".to_string()
        } else {
            "never".to_string()
        };
    }
    let positive = (diff > 0 && saved > 0) || (diff < 0 && saved < 0);
    if saved > 0 {
        if positive {
            format!(">{}", format_reduced_fraction(diff, saved))
        } else {
            "always".to_string()
        }
    } else if positive {
        format!("<{}", format_reduced_fraction(diff, saved))
    } else {
        "never".to_string()
    }
}

/// Sweep input widths `8..=64` for `tile`, cross-checking exact gate and workspace parity against `fixed` replay.
pub fn sweep(
    tile: &Tile,
    fixed: &BTreeMap<usize, FixedBench>,
) -> Result<BTreeMap<usize, EnergyEntry>, String> {
    let profiles = [
        copy_profile(&tile.u),
        copy_profile(&tile.v),
        copy_profile(&tile.w),
    ];
    let forms = [
        tile.u.checked_expanded()?,
        tile.v.checked_expanded()?,
        tile.w.checked_expanded()?,
    ];
    let rank_u64 = tile.rank() as u64;
    let word_adds_u64: u64 = tile.planes().iter().map(|p| p.gates.len() as u64).sum();
    let mut costs = BTreeMap::new();

    for bits in SWEEP_MIN_BITS..=SWEEP_MAX_BITS {
        let widths = checked_layout(tile, bits, Some(&forms))?;
        let gates = gate_counts(tile, bits, widths, &profiles);
        let ws = workspace(tile, bits, widths);
        if let Some(f) = fixed.get(&bits)
            && (f.replay.gates != gates || f.replay.workspace != ws)
        {
            return Err("resource model disagrees with gate replay".to_string());
        }
        let total_gates = gates.total_cnot + gates.total_toffoli;
        let area_ratio = ((widths.left * widths.right) as f64) / ((bits * bits) as f64);
        let bits_u64 = bits as u64;
        let flat_mul_gates = 8 * rank_u64 * bits_u64 * (3 * bits_u64 + 1);
        let flat_add_gates = 12 * word_adds_u64 * bits_u64;
        let flat_mac_word_add_pj =
            ((flat_mul_gates + flat_add_gates) as f64) * (CNOT_AJ as f64) / 1e6;
        let guarded_mac_add_gates = gates.multiplier_cnot
            + gates.multiplier_toffoli
            + gates.adder_cnot
            + gates.adder_toffoli;
        let word_add_width_scaled_pj = (guarded_mac_add_gates as f64) * (CNOT_AJ as f64) / 1e6;

        costs.insert(
            bits,
            EnergyEntry {
                left_bits: widths.left,
                right_bits: widths.right,
                accumulator_bits: widths.accumulator,
                gates,
                workspace: ws,
                forward_bit_adds: gates.adder_cnot / 8,
                total_gates,
                adder_cnot_fj: (gates.adder_cnot as f64) * (CNOT_AJ as f64) / 1000.0,
                multiplier_cnot_fj: (gates.multiplier_cnot as f64) * (CNOT_AJ as f64) / 1000.0,
                cnot_fj: (gates.total_cnot as f64) * (CNOT_AJ as f64) / 1000.0,
                equal_gate_fj: (total_gates as f64) * (CNOT_AJ as f64) / 1000.0,
                operand_area_ratio: area_ratio,
                width_scaled_mac_equivalent: (tile.rank() as f64) * area_ratio,
                flat_mac_word_add_pj,
                word_add_width_scaled_pj,
                bit_add_break_even_vs_schoolbook: String::new(),
                bit_add_delta_vs_schoolbook_at_10: 0,
                bit_add_delta_vs_schoolbook_at_30: 0,
                bit_add_break_even_vs_strassen: String::new(),
                bit_add_delta_vs_strassen_at_10: 0,
                bit_add_delta_vs_strassen_at_30: 0,
                pareto_gates: false,
            },
        );
    }
    Ok(costs)
}

/// Populate `first_win_bits` and break-even fields vs `schoolbook` and `Strassen`, then trim to `REPORT_BITS`.
pub fn compare(
    ranks: &[(String, usize)],
    sweeps: &mut [BTreeMap<usize, EnergyEntry>],
) -> Result<Vec<FirstWinBits>, String> {
    let find_baseline = |name: &str| -> Result<(usize, BTreeMap<usize, EnergyEntry>), String> {
        let idx = ranks
            .iter()
            .position(|(s, _)| s == name)
            .ok_or_else(|| format!("missing baseline scheme {name}"))?;
        Ok((ranks[idx].1, sweeps[idx].clone()))
    };
    let (sb_rank, sb_ref) = find_baseline("schoolbook")?;
    let (st_rank, st_ref) = find_baseline("Strassen")?;

    let mut wins = Vec::with_capacity(ranks.len());
    for (idx, (_, rank)) in ranks.iter().enumerate() {
        let cur = &mut sweeps[idx];
        let first = |ref_map: &BTreeMap<usize, EnergyEntry>,
                     pred: fn(&EnergyEntry, &EnergyEntry) -> bool| {
            (SWEEP_MIN_BITS..=SWEEP_MAX_BITS).find(|b| pred(&cur[b], &ref_map[b]))
        };
        wins.push(FirstWinBits {
            schoolbook_total_cnot: first(&sb_ref, |a, b| a.gates.total_cnot < b.gates.total_cnot),
            schoolbook_total_toffoli: first(&sb_ref, |a, b| {
                a.gates.total_toffoli < b.gates.total_toffoli
            }),
            schoolbook_total_gates: first(&sb_ref, |a, b| a.total_gates < b.total_gates),
            schoolbook_both_gate_types: first(&sb_ref, |a, b| {
                a.gates.total_cnot < b.gates.total_cnot
                    && a.gates.total_toffoli < b.gates.total_toffoli
            }),
            strassen_total_cnot: first(&st_ref, |a, b| a.gates.total_cnot < b.gates.total_cnot),
            strassen_total_toffoli: first(&st_ref, |a, b| {
                a.gates.total_toffoli < b.gates.total_toffoli
            }),
            strassen_total_gates: first(&st_ref, |a, b| a.total_gates < b.total_gates),
            strassen_both_gate_types: first(&st_ref, |a, b| {
                a.gates.total_cnot < b.gates.total_cnot
                    && a.gates.total_toffoli < b.gates.total_toffoli
            }),
        });

        for &bits in &REPORT_BITS {
            let entry = cur.get_mut(&bits).expect("report bit in sweep");
            let adds = entry.forward_bit_adds;
            let sb_adds = sb_ref[&bits].forward_bit_adds;
            let st_adds = st_ref[&bits].forward_bit_adds;
            let r_i64 = *rank as i64;
            entry.bit_add_break_even_vs_schoolbook = crossover(*rank, adds, sb_rank, sb_adds);
            entry.bit_add_delta_vs_schoolbook_at_10 =
                (adds as i64) - (sb_adds as i64) + 10 * (r_i64 - sb_rank as i64);
            entry.bit_add_delta_vs_schoolbook_at_30 =
                (adds as i64) - (sb_adds as i64) + 30 * (r_i64 - sb_rank as i64);
            entry.bit_add_break_even_vs_strassen = crossover(*rank, adds, st_rank, st_adds);
            entry.bit_add_delta_vs_strassen_at_10 =
                (adds as i64) - (st_adds as i64) + 10 * (r_i64 - st_rank as i64);
            entry.bit_add_delta_vs_strassen_at_30 =
                (adds as i64) - (st_adds as i64) + 30 * (r_i64 - st_rank as i64);
        }

        cur.retain(|b, _| REPORT_BITS.contains(b));
    }
    Ok(wins)
}
