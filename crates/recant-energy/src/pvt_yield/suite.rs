use crate::BASELINE_A_TSV;
use crate::measured::Table;
use crate::system_envelope::SystemConfig;

use super::{YieldConfig, YieldReport, analyze_yield};

/// One matched logical operation and its batch costs.
#[derive(Clone, Debug, PartialEq)]
pub struct Workload {
    /// Report label.
    pub name: String,
    /// Batch and CMOS reference in matching operation units.
    pub system: SystemConfig,
}

/// One data, memory or control step issues per cycle. Fanouts are reads
/// within an issued step. Refuse changes in the expected class shape.
fn locked_cycles(program: &str) -> Result<u64, String> {
    let prefix = format!("{program}.rc main ");
    let mut matches = include_str!("../../../../energy.lock")
        .lines()
        .filter_map(|line| line.rsplit('/').next()?.strip_prefix(&prefix));
    let fields = matches
        .next()
        .ok_or_else(|| format!("missing {program} counts"))?;
    let counts = fields
        .split_whitespace()
        .map(str::parse::<u64>)
        .collect::<Result<Vec<_>, _>>()
        .map_err(|e| e.to_string())?;
    let [data, 0, _, 0, memory, control, 0] = counts[..] else {
        return Err(format!("unexpected {program} step classes"));
    };
    if matches.next().is_some() {
        return Err(format!("duplicate {program} counts"));
    }
    data.checked_add(memory)
        .and_then(|n| n.checked_add(control))
        .ok_or_else(|| "cycle overflow".into())
}

/// Match the system report's serial high-word product and accumulate.
/// A multiplier occupies 25 ticks of an eight-phase clock and costs
/// 6680 stage equivalents. An adder costs 504. The second pass uncomputes
/// the TCN after one copy of its output.
fn mac_batch(ops: u64, passes: u64) -> SystemConfig {
    let issued = ops * passes;
    let copy = passes - 1;
    SystemConfig {
        batch_ops: ops,
        batch_cycles: issued * (25_u64.div_ceil(8) + 1) + copy,
        batch_steps: issued as f64 * ((6680.0 + 504.0) / 504.0) + copy as f64,
        ..SystemConfig::default()
    }
}

/// Match the baseline system report's butterflies, taps, quarter-round
/// proxy and two MAC schedules. The measured energy and cycles come from
/// Baseline A, divided by the proxy operation count of that firmware batch.
/// Link traffic covers one batch boundary. Offload fractions are illustrative.
pub fn canonical_workloads() -> Result<Vec<Workload>, String> {
    let table = Table::parse(BASELINE_A_TSV, "workload")?;
    let batch = |program, batch_ops| -> Result<SystemConfig, String> {
        let batch_cycles = locked_cycles(program)?;
        Ok(SystemConfig {
            batch_ops,
            batch_cycles,
            batch_steps: batch_cycles as f64,
            ..SystemConfig::default()
        })
    };
    let mut suite = Vec::new();
    for (name, mut system, kernel, units, bits, alpha) in [
        (
            "fft8_q15",
            batch("fft8_q15", 12)?,
            "fft",
            192.0,
            256.0,
            0.75,
        ),
        ("fir", batch("fir", 4)?, "fir", 904.0, 128.0, 0.5),
        (
            "arx_feistel",
            batch("with_feistel", 4)?,
            "chacha20",
            160.0,
            64.0,
            0.0,
        ),
        (
            "baby_jev_tcn",
            mac_batch(604, 2),
            "qgemm",
            256.0,
            128.0,
            0.6,
        ),
        (
            "rev_transformer",
            mac_batch(208, 1),
            "qgemm",
            256.0,
            128.0,
            0.8,
        ),
    ] {
        let row = table.one(&[("workload", kernel), ("figure", "measured")])?;
        system.e_cmos_j_per_op = row.num("energy_nj")? * 1e-9 / units;
        system.cmos_cycles_per_op = row.num("cycles")? / units;
        system.f_cmos_hz = table.named_num("clock_hz")?;
        system.link_bits_per_op = bits / system.batch_ops as f64;
        system.alpha = alpha;
        system.validate()?;
        suite.push(Workload {
            name: name.into(),
            system,
        });
    }
    Ok(suite)
}

/// Run a common deterministic sampling plan over all canonical workloads.
pub fn pvt_yield_suite(config: YieldConfig) -> Result<Vec<YieldReport>, String> {
    canonical_workloads()?
        .into_iter()
        .map(|workload| analyze_yield(workload, config))
        .collect()
}
