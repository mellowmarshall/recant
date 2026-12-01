//! Baseline A (#22: the gated PicoRV32 at 500 MHz, ASAP7 TT) for the
//! report's kernels: its measured energy per run of the same work
//! (`cases_baseline`: the inputs are Baseline A's), and the CMOS side of
//! a boundary word.
//!
//! The rows: CRC-32 against `crc32` (`baseline_a.tsv`) and against the
//! table-driven `crc32_table` (`baseline_a_crc32_table.tsv`); ChaCha20
//! against `chacha20`; the Q15 FIR against `fir`; the Q15 FFT against
//! `fft`; the INT8 GEMM tile against `qgemm` (#26: the same tile,
//! [`recant_workloads::qgemm::GemmInput::tile`]). The lone quarter round
//! has no row: no Baseline A workload does its work. `qcnn` and
//! `qcnn_im2col` are a whole network, not a tile: [`crate::apps_vib`]
//! (App 3) compares them, each plus `fir`, with a whole inference (the
//! FIR and every qcnn tile).
//!
//! Baseline B (#49, `baseline_b.tsv`: the gated CV32E40P at 500 MHz,
//! ASAP7 RVT TT, full timed gate-level runs) is a sensitivity, not the
//! reference: [`rows_b_for`] gives its `B-simd` image's row (the CORE-V
//! SIMD kernels) for the GEMM tile, and [`baseline_b_core_area_cm2`] its
//! core area. The table is read where `recant-baseline` writes it, so
//! the figures cannot drift from the record.

use recant_energy::measured::Table;

/// One Baseline A run.
#[derive(Clone, Debug, PartialEq)]
pub struct Baseline {
    /// The workload's name in its table.
    pub workload: &'static str,
    /// Energy per run, joules.
    pub energy: f64,
    /// Cycles per run.
    pub cycles: f64,
    /// Its clock, Hz.
    pub hz: f64,
}

impl Baseline {
    /// Workload `name`'s row of the table `text` (`recant-baseline
    /// energy-tsv`'s format).
    pub fn row(text: &str, name: &'static str) -> Result<Baseline, String> {
        Baseline::row_of(text, name, &[])
    }

    /// Workload `name`'s row of `text` among the rows that also match
    /// `want` (Baseline B's `image`).
    fn row_of(text: &str, name: &'static str, want: &[(&str, &str)]) -> Result<Baseline, String> {
        let t = Table::parse(text, "workload")?;
        let mut key = vec![("workload", name)];
        key.extend_from_slice(want);
        let r = t.one(&key)?;
        Ok(Baseline {
            workload: name,
            energy: r.num("energy_nj")? * 1e-9,
            cycles: r.num("cycles")?,
            hz: t.named_num("clock_hz")?,
        })
    }

    /// Its run time, seconds.
    pub fn seconds(&self) -> f64 {
        self.cycles / self.hz
    }
}

/// The Baseline A rows the report kernel `case` is compared with (module
/// docs); empty for a kernel without one.
pub fn rows_for(case: &str) -> Result<Vec<Baseline>, String> {
    let a = recant_energy::BASELINE_A_TSV;
    Ok(match case {
        "CRC-32" => vec![
            Baseline::row(a, "crc32")?,
            Baseline::row(recant_energy::BASELINE_A_CRC32_TABLE_TSV, "crc32_table")?,
        ],
        "ChaCha20" => vec![Baseline::row(a, "chacha20")?],
        "Q15 FIR" => vec![Baseline::row(a, "fir")?],
        "Q15 FFT" => vec![Baseline::row(a, "fft")?],
        "INT8 GEMM tile" => vec![Baseline::row(a, "qgemm")?],
        _ => Vec::new(),
    })
}

/// `baseline_b.tsv` (#49), as `recant-baseline` committed it.
pub const BASELINE_B_TSV: &str = include_str!("../../recant-baseline/data/baseline_b.tsv");

/// Baseline B's image the apps compare with: the CORE-V SIMD kernels.
pub const BASELINE_B_IMAGE: &str = "B-simd";

/// The Baseline B rows ([`BASELINE_B_IMAGE`]) the report kernel `case` is
/// compared with as a sensitivity (module docs); empty for the others.
pub fn rows_b_for(case: &str) -> Result<Vec<Baseline>, String> {
    let row = |w| Baseline::row_of(BASELINE_B_TSV, w, &[("image", BASELINE_B_IMAGE)]);
    Ok(match case {
        "INT8 GEMM tile" => vec![row("qgemm")?],
        _ => Vec::new(),
    })
}

/// Baseline B's core area, cm²: its placed cell area over its
/// utilization (`baseline_b.tsv`'s `cell_area_um2`, `utilization_pct`).
pub fn baseline_b_core_area_cm2() -> Result<f64, String> {
    let t = Table::parse(BASELINE_B_TSV, "workload")?;
    let cells = t.named_num("cell_area_um2")?;
    let used = t.named_num("utilization_pct")? / 100.0;
    match cells > 0.0 && used > 0.0 {
        true => Ok(cells / used * 1e-8),
        false => Err("Baseline B: no positive core area".into()),
    }
}

/// The CMOS side of one boundary bit [I], a LOWER BOUND: one Baseline A
/// flop-cycle, its sequential energy (total less combinational) over
/// flops × cycles, the lowest of its measured workloads. It leaves out
/// the FIFO's depth, its control and the converter's sense latch.
pub fn cmos_bit_j() -> Result<f64, String> {
    let t = Table::parse(recant_energy::BASELINE_A_TSV, "workload")?;
    let flops = t.named_num("flops")?;
    let mut lo = f64::INFINITY;
    for r in t.select(&[("figure", "measured")])? {
        let seq = r.num("energy_nj")? - r.num("combinational_nj")?;
        lo = lo.min(seq * 1e-9 / (flops * r.num("cycles")?));
    }
    match lo.is_finite() {
        true => Ok(lo),
        false => Err("Baseline A has no measured row".into()),
    }
}
