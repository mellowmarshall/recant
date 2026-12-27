use super::positive;
use crate::core::{Core, SIMD, SIMD_WORKLOADS};
use crate::provenance::Keys;
use crate::{report_b_energy, system_report};

/// Gated ASAP7 TT gate-level source row [S]. The projected issue stream is [I].
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Anchor {
    /// Baseline core with a measured row for this kernel.
    pub core: Core,
    /// Firmware workload used as a proxy.
    pub kernel: &'static str,
    /// Baseline B netlist and power keys. Baseline A predates this record.
    pub keys: Option<Keys>,
    /// Source clock in MHz.
    pub clock_mhz: f64,
    /// Total core pJ per retired instruction including clock and leakage.
    pub pj_per_instruction: f64,
    /// Clock periods per retired instruction.
    pub cpi: f64,
}

impl Anchor {
    pub(crate) fn load(kernel: &'static str) -> Result<Self, String> {
        if SIMD_WORKLOADS.contains(&kernel) {
            return simd(kernel);
        }
        Self::baseline_a(kernel)
    }

    pub(crate) fn baseline_a(kernel: &'static str) -> Result<Self, String> {
        let row = system_report::workloads::anchor(kernel, 1)?;
        Ok(Self {
            core: Core::PicoRV32,
            kernel,
            keys: None,
            clock_mhz: row.clock_hz / 1e6,
            pj_per_instruction: row.energy_per_op_j() * 1e12 / row.retired as f64,
            cpi: row.cycles_per_op() / row.retired as f64,
        })
    }

    pub(super) fn validate(&self) -> Result<(), String> {
        positive(self.clock_mhz, "CMOS MHz")?;
        positive(self.pj_per_instruction, "CMOS pJ/instruction")?;
        positive(self.cpi, "CMOS CPI")?;
        Ok(())
    }
}

fn simd(kernel: &'static str) -> Result<Anchor, String> {
    let table = include_str!("../../data/baseline_b.tsv");
    let field = |prefix: &str| {
        table
            .lines()
            .find_map(|line| line.strip_prefix(prefix))
            .ok_or_else(|| format!("missing Baseline B {prefix}"))
    };
    let (netlist, power) = field("# keys: netlist ")?
        .split_once(", power ")
        .ok_or("invalid Baseline B keys")?;
    let key = |s: &str| u64::from_str_radix(s, 16).map_err(|e| e.to_string());
    let keys = Keys {
        netlist: key(netlist)?,
        power: key(power.split_whitespace().next().ok_or("missing power key")?)?,
    };
    let header = report_b_energy::COLUMNS.join("\t");
    let mut rows = table
        .lines()
        .skip_while(|line| *line != header)
        .skip(1)
        .map(|line| line.split('\t').collect::<Vec<_>>())
        .filter(|f| f.starts_with(&[kernel, report_b_energy::label(SIMD)]));
    let f = rows.next().ok_or("missing Baseline B SIMD row")?;
    if f.len() != report_b_energy::COLUMNS.len() || rows.next().is_some() {
        return Err(format!("invalid Baseline B row for {kernel}"));
    }
    let count = |s: &str| {
        s.parse::<u64>()
            .ok()
            .filter(|v| *v > 0)
            .map(|v| v as f64)
            .ok_or_else(|| format!("invalid Baseline B count for {kernel}"))
    };
    let retired = count(f[3])?;
    let energy_nj = f[4].parse::<f64>().map_err(|e| e.to_string())?;
    Ok(Anchor {
        core: Core::Cv32e40p,
        kernel,
        keys: Some(keys),
        clock_mhz: count(field("clock_hz\t")?)? / 1e6,
        pj_per_instruction: energy_nj * 1e3 / retired,
        cpi: count(f[2])? / retired,
    })
}
