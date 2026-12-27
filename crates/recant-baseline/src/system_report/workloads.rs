use crate::energy_tsv::COLUMNS;
use crate::suite::{crypto, dsp};
use crate::system_envelope::SystemConfig;
use recant_spice::tank_schema::{ADDER_SE, MUL_HIGH_SE};
use recant_workloads::{qgemm, rev_transformer};

/// Measured PicoRV32 gate-level input. A workload projection using it
/// remains uncalibrated even at the source clock.
#[derive(Clone, Debug, PartialEq)]
pub struct MeasuredAnchor {
    pub(super) kernel: &'static str,
    pub(super) cycles: u64,
    pub(crate) retired: u64,
    pub(super) energy_j: f64,
    pub(crate) clock_hz: f64,
    pub(super) logical_ops: u64,
}

impl MeasuredAnchor {
    /// Name of the measured Baseline A workload.
    pub fn kernel(&self) -> &'static str {
        self.kernel
    }

    /// Convert the measured batch to one operation of the stated proxy.
    pub fn energy_per_op_j(&self) -> f64 {
        self.energy_j / self.logical_ops as f64
    }

    /// Measured cycles divided by the corresponding proxy work.
    pub fn cycles_per_op(&self) -> f64 {
        self.cycles as f64 / self.logical_ops as f64
    }
}

/// A projected workload and its independently measured source row.
#[derive(Clone, Debug, PartialEq)]
pub struct WorkloadProfile {
    /// Stable name for the report.
    pub name: String,
    /// Unit, count source and scope.
    pub basis: String,
    /// Anchor used to set the initial reference prices.
    pub anchor: MeasuredAnchor,
    /// Configurable scenario. Changes never relabel the source row.
    pub config: SystemConfig,
}

pub(crate) fn anchor(kernel: &'static str, logical_ops: u64) -> Result<MeasuredAnchor, String> {
    let table = include_str!("../../../recant-energy/data/baseline_a.tsv");
    let mut rows = table.lines().filter(|s| !s.starts_with('#'));
    let clock = rows
        .find_map(|s| s.strip_prefix("clock_hz\t"))
        .ok_or("missing clock")?;
    let integer = |s: &str| {
        s.parse::<u64>()
            .ok()
            .filter(|x| *x > 0)
            .ok_or_else(|| format!("invalid count for {kernel}"))
    };
    let clock_hz = integer(clock)? as f64;
    if rows.next() != Some(COLUMNS.join("\t").as_str()) || logical_ops == 0 {
        return Err("invalid Baseline A header or operation count".into());
    }
    let mut matches = rows.filter(|s| s.split('\t').next() == Some(kernel));
    let fields: Vec<_> = matches
        .next()
        .ok_or("missing Baseline A row")?
        .split('\t')
        .collect();
    if fields.len() != COLUMNS.len() || matches.next().is_some() || fields[1] != "measured" {
        return Err(format!("expected one measured Baseline A row for {kernel}"));
    }
    let energy_j = fields[4].parse::<f64>().map_err(|e| e.to_string())? * 1e-9;
    if !energy_j.is_finite() || energy_j <= 0.0 {
        return Err("invalid Baseline A energy".into());
    }
    Ok(MeasuredAnchor {
        kernel,
        cycles: integer(fields[2])?,
        retired: integer(fields[3])?,
        energy_j,
        clock_hz,
        logical_ops,
    })
}

/// R-MIR cost::CLASSES counts. Fanouts are reads within a step. One
/// counted data, memory or control step issues per cycle in this proxy.
fn locked_cycles(program: &str) -> Result<u64, String> {
    let key = format!("{program}.rc main ");
    let mut rows = include_str!("../../../../energy.lock")
        .lines()
        .filter_map(|line| line.rsplit('/').next()?.strip_prefix(&key));
    let counts = rows
        .next()
        .ok_or_else(|| format!("missing {key}"))?
        .split_whitespace()
        .map(str::parse::<u64>)
        .collect::<Result<Vec<_>, _>>()
        .map_err(|e| e.to_string())?;
    let [data, 0, _, 0, memory, control, 0] = counts[..] else {
        return Err(format!("unexpected step classes for {key}"));
    };
    if rows.next().is_some() {
        return Err(format!("ambiguous {key}"));
    }
    data.checked_add(memory)
        .and_then(|n| n.checked_add(control))
        .ok_or_else(|| "step count overflow".into())
}

fn profile(
    name: &str,
    basis: &str,
    anchor: MeasuredAnchor,
    ops: u64,
    cycles: u64,
    link_bits: u64,
    alpha: f64,
) -> WorkloadProfile {
    let config = SystemConfig {
        batch_ops: ops,
        batch_cycles: cycles,
        batch_steps: cycles as f64,
        link_bits_per_op: link_bits as f64 / ops as f64,
        alpha,
        e_cmos_j_per_op: anchor.energy_per_op_j(),
        cmos_cycles_per_op: anchor.cycles_per_op(),
        f_cmos_hz: anchor.clock_hz,
        ..SystemConfig::default()
    };
    WorkloadProfile {
        name: name.into(),
        basis: basis.into(),
        anchor,
        config,
    }
}

/// Schedule each MAC as a product and accumulate using crossover's serial
/// datapath. The TCN computes and uncomputes the logits around one copy.
fn mac_profile(
    name: &str,
    basis: &str,
    macs: u64,
    passes: u64,
    bits: u64,
    alpha: f64,
) -> Result<WorkloadProfile, String> {
    let tile_macs = 4 * 4 * qgemm::TILE.1 as u64;
    let issued = macs * passes;
    let copy = passes - 1;
    let cycles = issued * (crate::crossover::PRODUCT_CYCLES as u64 + 1) + copy;
    let mut row = profile(
        name,
        basis,
        anchor("qgemm", tile_macs)?,
        macs,
        cycles,
        bits,
        alpha,
    );
    row.config.batch_steps =
        issued as f64 * ((MUL_HIGH_SE + ADDER_SE) as f64 / ADDER_SE as f64) + copy as f64;
    Ok(row)
}

/// Five matched operation units. Traffic assumes one boundary transfer per
/// batch. Optical fractions are illustrative offload assumptions.
/// Every CMOS price is a proxy based on the named measured firmware run.
pub fn workloads() -> Result<Vec<WorkloadProfile>, String> {
    let fft_ops = dsp::LEN / 2 * dsp::LEN.ilog2() as usize;
    let fir_ops: usize = (1..=dsp::LEN).map(|n| n.min(dsp::FIR_TAPS.len())).sum();
    let quarter_rounds = crypto::SUNSCREEN.len().div_ceil(64) * 10 * 8;
    let fft = profile(
        "fft8_q15",
        "Butterfly, energy.lock fft8_q15 main, 8 complex Q15 outputs",
        anchor("fft", fft_ops as u64)?,
        12,
        locked_cycles("fft8_q15")?,
        8 * 32,
        0.75,
    );
    let fir = profile(
        "fir",
        "Tap MAC, energy.lock fir main, four input words",
        anchor("fir", fir_ops as u64)?,
        4,
        locked_cycles("fir")?,
        4 * 32,
        0.5,
    );
    let arx = profile(
        "arx_feistel",
        "Round, energy.lock with_feistel main, two state words, quarter-round proxy",
        anchor("chacha20", quarter_rounds as u64)?,
        4,
        locked_cycles("with_feistel")?,
        64,
        0.0,
    );

    let causal_macs = |inputs: u64, taps: u64, dilation: u64| {
        (0..taps)
            .map(|tap| (8 - tap * dilation) * inputs * 4)
            .sum::<u64>()
    };
    let tcn_macs = causal_macs(2, 3, 1) + causal_macs(4, 2, 2) + causal_macs(4, 2, 4) + 4 * 5;
    let tcn = mac_profile(
        "baby_jev_tcn",
        "MAC, recant-onnx baby_jev_spec causal taps and head, 8 frames, compute/copy/uncompute",
        tcn_macs,
        2,
        8 * 2 * 8,
        0.6,
    )?;

    let block = rev_transformer::Config {
        seq_len: 2,
        d_model: 4,
        num_heads: 2,
        ffn_dim: 3,
        num_layers: 1,
    };
    let memory = block.activation_memory().map_err(|e| format!("{e:?}"))?;
    let n = block.seq_len * block.d_model;
    let macs = n * (4 * block.d_model + 2 * block.seq_len + 2 * block.ffn_dim);
    let transformer = mac_profile(
        "rev_transformer_block",
        "MAC, recant-workloads SMALL single block, Q/K/V/output, scores, context and two FFN projections",
        macs as u64,
        1,
        memory.boundary_bytes as u64 * 8,
        0.8,
    )?;
    Ok(vec![fft, fir, arx, tcn, transformer])
}
