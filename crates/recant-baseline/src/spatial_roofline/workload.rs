use super::{RooflineError, positive};
use crate::spatial_crossover::{self, Anchor};
use crate::system_report;
use recant_workloads::qgemm;

#[doc = "Analytical batch. Fractional counts allow continuous intensity sweeps."]
#[derive(Clone, Debug, PartialEq)]
pub struct Workload {
    #[doc = "Unique label in a suite."]
    pub name: String,
    #[doc = "Reversible arithmetic operations in the batch."]
    pub reversible_ops: f64,
    #[doc = "Total 32-bit payload words across the shared fabric, counted once per hop."]
    pub transferred_words: f64,
    #[doc = "Requested parallel islands."]
    pub islands: u32,
    #[doc = "Operations issued per cycle on each resident island."]
    pub ipc: f64,
    #[doc = "Concurrent words that each island must be able to buffer."]
    pub burst_words: u32,
    #[doc = "Measured firmware kernel common to both cores."]
    pub kernel: &'static str,
}

impl Workload {
    #[doc = "Reversible operations per transferred word."]
    pub fn intensity(&self) -> Result<f64, RooflineError> {
        let ops = positive(self.reversible_ops, "reversible ops")?;
        let words = positive(self.transferred_words, "transferred words")?;
        positive(ops / words, "operational intensity")
    }

    pub(super) fn anchors(&self) -> Result<[Anchor; 2], RooflineError> {
        if self.name.trim().is_empty() || self.name.len() > 256 {
            return Err(RooflineError::Invalid("workload name"));
        }
        if self.islands < 2 || self.burst_words == 0 {
            return Err(RooflineError::Invalid("island count or burst"));
        }
        positive(self.ipc, "IPC")?;
        if !matches!(self.kernel, "fft" | "fir" | "qgemm") {
            return Err(RooflineError::Invalid("paired CMOS kernel"));
        }
        Ok([
            Anchor::baseline_a(self.kernel).map_err(RooflineError::Source)?,
            Anchor::load(self.kernel).map_err(RooflineError::Source)?,
        ])
    }
}

#[doc = "Canonical [I] profiles. Haar uses two lift updates per input pair.
FFT counts six adds and four products per butterfly. AEAD adds four blocks
of five-by-five limb MACs and one block transfer to the checked ARX trace.
Baby-JEV uses the eight-frame causal MAC count, six eight-word boundaries.
QConv uses a 4 by 4 GEMM tile with one partial-sum word per output.
The AUV projection covers the four-state prediction matrix products
and the state and covariance transfer to the update. Each MAC counts twice."]
pub fn workloads() -> Result<Vec<Workload>, RooflineError> {
    let traces = spatial_crossover::workloads().map_err(RooflineError::Source)?;
    let traffic = |name| {
        traces
            .iter()
            .find(|w| w.name == name)
            .map(|w| w.payload_bits() / 32.0)
            .ok_or(RooflineError::Invalid("spatial trace"))
    };
    let tcn = system_report::workloads()
        .map_err(RooflineError::Source)?
        .into_iter()
        .find(|w| w.name == "baby_jev_tcn")
        .ok_or(RooflineError::Invalid("TCN profile"))?;
    let profile = |name: &str, ops: usize, words, islands, burst_words, kernel| Workload {
        name: name.into(),
        reversible_ops: ops as f64,
        transferred_words: words,
        islands,
        ipc: 1.0,
        burst_words,
        kernel,
    };
    Ok(vec![
        profile("linear_stream", 5 * 2, traffic("haar_lift")?, 3, 2, "fir"),
        profile("fft_butterfly", 12 * 10, traffic("fft8_q15")?, 4, 8, "fft"),
        profile(
            "tcn_baby_jev",
            2 * tcn.config.batch_ops as usize,
            6.0 * 8.0,
            7,
            4,
            "qgemm",
        ),
        profile(
            "aead_pipeline",
            80 * 12 + 4 * 5 * 5 * 2,
            traffic("chacha20_arx")? + 16.0,
            5,
            16,
            "fir",
        ),
        profile(
            "qconv_tile",
            2 * 4 * 4 * qgemm::TILE.1,
            16.0,
            4,
            16,
            "qgemm",
        ),
        profile("auv_ekf", 2 * (4 * 4 + 2 * 4 * 4 * 4), 36.0, 2, 36, "qgemm"),
    ])
}
