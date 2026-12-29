//! End-to-end packing benchmark runner and strict finite-float JSON serialization.

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};

pub use crate::csv_export::write_csv;
use crate::energy::{
    EnergyEntry, FirstWinBits, PriceBasis, REPORT_BITS, compare, price_basis, sweep,
};
use crate::fixed::{FixedBench, fixed_bench};
use crate::photonic::{
    MziMetrics, Receiver, SimulationRun, noise_metrics, quantize, samples, simulate,
};
use crate::proof::{TileMetrics, metrics, prove};
use crate::rank48::{FACTORS, PLINOPT_DATA};
use crate::search::{candidates, frontier_rank_f64, frontier_u64};
use crate::short_schedule::PLINOPT_SCHEDULE;

const MZI_CONFIGS: [(usize, f64); 4] = [(8, 1e-3), (8, 1e-2), (16, 1e-3), (16, 1e-2)];

/// Complete benchmark result for one candidate bilinear tile scheme.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct SchemeRow {
    /// Scheme label (e.g. `"schoolbook"`, `"short"`, `"shear x Winograd"`).
    pub scheme: String,
    /// Number of exact bilinear entries checked (`n^6`).
    pub entries_checked: usize,
    /// Exact maximum rational residual across all `n^6` entries (`"0"` on proof pass).
    pub max_rational_residual: String,
    /// Algebraic complexity and amplification metrics.
    #[serde(flatten)]
    pub tile_metrics: TileMetrics,
    /// Fixed-point guarded vs wrapping replay reports at `8` and `16` bits.
    pub fixed: BTreeMap<usize, FixedBench>,
    /// Energy and reversible gate-count summaries at `REPORT_BITS`.
    pub energy: BTreeMap<usize, EnergyEntry>,
    /// Optical MZI coherent-receiver noise metrics at `(8|16 bits, 1e-3|1e-2 sigma)`.
    pub mzi: Vec<MziMetrics>,
    /// First strict-win widths across `8..=64` bits vs `schoolbook` and `Strassen`.
    pub first_win_bits: FirstWinBits,
    /// True if on the `(rank, adds)` exact Pareto frontier.
    pub pareto_exact: bool,
    /// True if on the `(rank, -min_sampled_snr_db)` noisy Pareto frontier.
    pub pareto_with_noise: bool,
}

/// Top-level JSON report matching `scripts/packings/__main__.py` with additive width-scaled fields.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct PackingsReport {
    /// PRNG seed used for Monte Carlo trials.
    pub seed: u64,
    /// Number of Monte Carlo trials per configuration.
    pub trials: usize,
    /// Upstream PLinOpt coefficient data URL.
    pub rank48_source: String,
    /// Embedded PLinOpt rank-48 factor and schedule identifiers.
    pub rank48_factors: Vec<String>,
    /// License attribution notice for PLinOpt data.
    pub credit: String,
    /// Optical coherent balanced receiver parameters.
    pub receiver: Receiver,
    /// Optical noise model description.
    pub optical_model: String,
    /// Optical SNR reference convention.
    pub noise_reference: String,
    /// Reversible gate model description.
    pub gate_model: String,
    /// Reversible serial workspace model description.
    pub workspace_model: String,
    /// Fixed-point probe and trial model description.
    pub fixed_model: String,
    /// Energy model pricing basis.
    pub energy_model: PriceBasis,
    /// Linear schedule construction note.
    pub schedule: String,
    /// Candidate search space description.
    pub search: String,
    /// Pareto frontier axes definitions.
    pub pareto_axes: String,
    /// Per-tile-size (`4` and/or `8`) candidate benchmark rows.
    pub tiles: BTreeMap<usize, Vec<SchemeRow>>,
}

/// Run exact verification, fixed-point replay, reversible resource sweep, and MZI simulation for size `n`.
pub fn benchmark(
    n: usize,
    trials: usize,
    seed: u64,
    receiver: &Receiver,
) -> Result<Vec<SchemeRow>, String> {
    if trials < 1 {
        return Err("trials must be positive".to_string());
    }
    let source = samples(n, trials, seed);
    let targets: Vec<Vec<f64>> = source.iter().map(|(_, _, c)| c.clone()).collect();
    let inputs_8: Vec<(Vec<i128>, Vec<i128>)> = source
        .iter()
        .map(|(a, b, _)| (quantize(a, 8), quantize(b, 8)))
        .collect();
    let inputs_16: Vec<(Vec<i128>, Vec<i128>)> = source
        .iter()
        .map(|(a, b, _)| (quantize(a, 16), quantize(b, 16)))
        .collect();

    let scheme_tiles = candidates(n)?;
    let expected_entries = n.pow(6);

    let mut rows: Vec<SchemeRow> = Vec::with_capacity(scheme_tiles.len());
    let mut sweeps: Vec<BTreeMap<usize, EnergyEntry>> = Vec::with_capacity(scheme_tiles.len());
    let mut raw_mzi: Vec<Vec<SimulationRun>> = Vec::with_capacity(scheme_tiles.len());
    let mut ranks: Vec<(String, usize)> = Vec::with_capacity(scheme_tiles.len());

    for (name, tile) in &scheme_tiles {
        let (checked, residual) = prove(tile)?;
        if checked != expected_entries || !residual.is_zero() {
            return Err(format!(
                "{name} failed exact verification ({checked}, {residual})"
            ));
        }
        let mut fixed = BTreeMap::new();
        fixed.insert(8, fixed_bench(tile, 8, &inputs_8, &targets)?);
        fixed.insert(16, fixed_bench(tile, 16, &inputs_16, &targets)?);

        let energy_sweep = sweep(tile, &fixed)?;
        let mzi_runs: Vec<SimulationRun> = MZI_CONFIGS
            .iter()
            .map(|&(bits, sigma)| {
                let cases = if bits == 8 { &inputs_8 } else { &inputs_16 };
                simulate(
                    tile,
                    cases,
                    &targets,
                    bits,
                    sigma,
                    seed.wrapping_add(1),
                    receiver,
                )
            })
            .collect();

        let tm = metrics(tile)?;
        ranks.push((name.clone(), tm.rank));
        sweeps.push(energy_sweep);
        raw_mzi.push(mzi_runs);
        rows.push(SchemeRow {
            scheme: name.clone(),
            entries_checked: checked,
            max_rational_residual: residual.to_string(),
            tile_metrics: tm,
            fixed,
            energy: BTreeMap::new(),
            mzi: Vec::new(),
            first_win_bits: FirstWinBits::default(),
            pareto_exact: false,
            pareto_with_noise: false,
        });
    }

    let sb_idx = rows
        .iter()
        .position(|r| r.scheme == "schoolbook")
        .ok_or("missing schoolbook baseline")?;
    let sb_runs = &raw_mzi[sb_idx];
    for (row, runs) in rows.iter_mut().zip(&raw_mzi) {
        row.mzi = MZI_CONFIGS
            .iter()
            .enumerate()
            .map(|(k, &(bits, sigma))| noise_metrics(bits, sigma, &runs[k], &sb_runs[k]))
            .collect();
    }

    let first_wins = compare(&ranks, &mut sweeps)?;
    for ((row, energy), win) in rows.iter_mut().zip(sweeps).zip(first_wins) {
        row.energy = energy;
        row.first_win_bits = win;
    }

    apply_pareto(&mut rows);
    Ok(rows)
}

fn apply_pareto(rows: &mut [SchemeRow]) {
    let exact_costs: Vec<(u64, u64)> = rows
        .iter()
        .map(|r| (r.tile_metrics.rank as u64, r.tile_metrics.adds as u64))
        .collect();
    let noisy_costs: Vec<(usize, f64)> = rows
        .iter()
        .map(|r| {
            let worst = r
                .mzi
                .iter()
                .map(|m| m.min_snr_db)
                .fold(f64::INFINITY, f64::min);
            (r.tile_metrics.rank, -worst)
        })
        .collect();
    let exact_flags = frontier_u64(&exact_costs);
    let noisy_flags = frontier_rank_f64(&noisy_costs);
    for ((row, ex), ns) in rows.iter_mut().zip(exact_flags).zip(noisy_flags) {
        row.pareto_exact = ex;
        row.pareto_with_noise = ns;
    }
    for &bits in &REPORT_BITS {
        let gate_costs: Vec<(u64, u64)> = rows
            .iter()
            .map(|r| {
                let g = r.energy[&bits].gates;
                (g.total_cnot, g.total_toffoli)
            })
            .collect();
        let flags = frontier_u64(&gate_costs);
        for (row, keep) in rows.iter_mut().zip(flags) {
            if let Some(entry) = row.energy.get_mut(&bits) {
                entry.pareto_gates = keep;
            }
        }
    }
}

/// Build the full `PackingsReport` for the requested tile sizes (`&[4]`, `&[8]`, or `&[4, 8]`).
pub fn build_report(
    sizes: &[usize],
    trials: usize,
    seed: u64,
    receiver: Receiver,
) -> Result<PackingsReport, String> {
    if trials < 1 {
        return Err("trials must be positive".to_string());
    }
    let mut tiles = BTreeMap::new();
    for &n in sizes {
        tiles.insert(n, benchmark(n, trials, seed, &receiver)?);
    }
    let report = PackingsReport {
        seed,
        trials,
        rank48_source: PLINOPT_DATA.to_string(),
        rank48_factors: vec![
            FACTORS[0].to_string(),
            FACTORS[1].to_string(),
            PLINOPT_SCHEDULE.to_string(),
        ],
        credit: "PLinOpt by J-G. Dumas, B. Grenet, C. Pernet and A. Sedoglavic. CeCILL-B 1.0. See crates/recant-packings/NOTICE."
            .to_string(),
        receiver,
        optical_model: "Uniform [-1,1) inputs rounded once to signed Q1.(b-1) before exact linear encoding. Ideal DAC after encoding, one coherent balanced receiver per product, L1 full scale per arm. Independent Gaussian phase (rad) and relative field gain errors. Same positive quadrature leakage coefficient in both arms and all lanes, so leakage products can add coherently. Ideal ADC without quantization or clipping, exact linear decoding."
            .to_string(),
        noise_reference: "Frobenius signal and error powers relative to the unquantized product. Loss relative to same-size schoolbook at equal sigma and bits. Minima and paired maxima describe only sampled tiles."
            .to_string(),
        gate_model: "Guarded uniform widths per plane from interval bounds. Out-of-place additions copy the first operand and prepare then erase the shifted second. Recant Cuccaro MAJ/UMA per bit. Signed partial products use a controlled row, addition or sign subtraction, then row erasure. Copy the exact result and reverse all work."
            .to_string(),
        workspace_model: "Serial schedule. Peak ancillas retain all earlier linear results and products plus a carry and a temporary operand or partial row. Shifted multiplier controls share a zero per padded operand. Workspace includes reserved input and output registers."
            .to_string(),
        fixed_model: "Four full-scale probes plus trials at 8 and 16 bits. SNR uses trials only. Narrow pre-adds wrap at b bits, multiplication and accumulation at 2b. Arithmetic right shift after decoding."
            .to_string(),
        energy_model: price_basis(),
        schedule: "PLinOpt 201 uses 197 additions and four halvings implemented by binary point alignment. Other rank-48 maps use common pair elimination."
            .to_string(),
        search: "Recursive compositions plus steepest descent on paired inverse-transpose shears of sparse rank 48. Minimize squared Frobenius product, then unit-box bound and support. Coefficients limited to 0, ±1/2, ±1, ±2 in that orbit."
            .to_string(),
        pareto_axes: "Exact minimizes rank and word additions. Noise minimizes rank and maximizes the lowest sampled SNR across both precisions and noise levels. Gates minimizes total CNOT and Toffoli counts at each width."
            .to_string(),
        tiles,
    };
    validate_finite(&report)?;
    Ok(report)
}

fn check_finite(label: &str, v: f64) -> Result<(), String> {
    if v.is_finite() {
        Ok(())
    } else {
        Err(format!("non-finite float in {label}: {v}"))
    }
}

/// Reject any `NaN` or infinite `f64` inside `report` (`allow_nan=false` equivalent).
pub fn validate_finite(report: &PackingsReport) -> Result<(), String> {
    let r = &report.receiver;
    for (k, v) in [
        ("receiver.extinction_db", r.extinction_db),
        ("receiver.watts_per_arm", r.watts_per_arm),
        ("receiver.bandwidth_hz", r.bandwidth_hz),
        ("receiver.responsivity_a_w", r.responsivity_a_w),
        ("receiver.dark_a", r.dark_a),
        ("receiver.tia_a_per_sqrt_hz", r.tia_a_per_sqrt_hz),
        ("receiver.charge_c", r.charge_c),
    ] {
        check_finite(k, v)?;
    }
    for rows in report.tiles.values() {
        for row in rows {
            check_finite("frobenius_product", row.tile_metrics.frobenius_product)?;
            for f in row.fixed.values() {
                check_finite("fixed.guarded_snr_db", f.guarded_snr_db)?;
                check_finite("fixed.narrow_snr_db", f.narrow_snr_db)?;
                check_finite("fixed.narrow_enob_loss", f.narrow_enob_loss)?;
            }
            for e in row.energy.values() {
                for (k, v) in [
                    ("energy.adder_cnot_fJ", e.adder_cnot_fj),
                    ("energy.multiplier_cnot_fJ", e.multiplier_cnot_fj),
                    ("energy.cnot_fJ", e.cnot_fj),
                    ("energy.equal_gate_fJ", e.equal_gate_fj),
                    ("energy.operand_area_ratio", e.operand_area_ratio),
                    (
                        "energy.width_scaled_mac_equivalent",
                        e.width_scaled_mac_equivalent,
                    ),
                    ("energy.flat_mac_word_add_pj", e.flat_mac_word_add_pj),
                    (
                        "energy.word_add_width_scaled_pj",
                        e.word_add_width_scaled_pj,
                    ),
                ] {
                    check_finite(k, v)?;
                }
            }
            for m in &row.mzi {
                for (k, v) in [
                    ("mzi.sigma", m.sigma),
                    ("mzi.snr_db", m.snr_db),
                    ("mzi.min_snr_db", m.min_snr_db),
                    ("mzi.loss_db", m.loss_db),
                    ("mzi.enob_loss", m.enob_loss),
                    ("mzi.max_paired_loss_db", m.max_paired_loss_db),
                    ("mzi.max_paired_enob_loss", m.max_paired_enob_loss),
                ] {
                    check_finite(k, v)?;
                }
            }
        }
    }
    Ok(())
}

/// Serialize `report` as pretty JSON after strictly validating all floats are finite.
pub fn to_json_pretty(report: &PackingsReport) -> Result<String, String> {
    validate_finite(report)?;
    serde_json::to_string_pretty(report).map_err(|e| format!("JSON serialization failed: {e}"))
}
