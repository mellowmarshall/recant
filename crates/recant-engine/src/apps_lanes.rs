//! App 3's elementwise stages on the array (#48): max pooling, average
//! pooling and the residual skip `Add`, each stage's outputs as runs of
//! up to 16 [`lanes`] (one output per PE, output `j` on lane `j % 16` of
//! run `j / 16`). Every run must equal its golden on every real output
//! and its full backward run must give back its initial state
//! (registers, latches, port FIFOs) with the forward activity; anything
//! else is refused.

use recant_workloads::qconv::QTensor;

use crate::apps_vib::reverses;
use crate::config::Topology;
use crate::kernels::lanes::{self, Lane};
use crate::kernels::{Run, pool};

/// One run of an elementwise stage.
#[derive(Clone, Debug)]
pub struct LaneTile {
    /// Its part (the ledger's kernel name).
    pub part: &'static str,
    /// Its stage (0 for `qcnn`, whose parts name the stage).
    pub stage: usize,
    /// Its first output.
    pub at: usize,
    /// The array's results, one per lane.
    pub out: Vec<i32>,
    /// The golden's.
    pub want: Vec<i32>,
    /// The forward run.
    pub run: Run,
}

/// Run `lanes` (lane `j` computes output `j`) in runs of 16 against
/// `want` (module docs).
pub fn tiles(
    (part, stage): (&'static str, usize),
    lanes: &[Lane],
    want: &[i32],
) -> Result<Vec<LaneTile>, String> {
    if lanes.len() != want.len() || lanes.is_empty() {
        return Err(format!(
            "{part}: {} lanes, {} outputs",
            lanes.len(),
            want.len()
        ));
    }
    let per = Topology::DEFAULT.pes();
    let mut out = Vec::new();
    for (k, chunk) in lanes.chunks(per).enumerate() {
        let at = k * per;
        let (got, run) = lanes::run(chunk).map_err(|e| format!("{part} run {at}: {e:?}"))?;
        let w = &want[at..at + chunk.len()];
        if got != w || !reverses(&run) {
            return Err(format!("{part} run {at}: not bit-exact or not reversible"));
        }
        out.push(LaneTile {
            part,
            stage,
            at,
            out: got,
            want: w.to_vec(),
            run,
        });
    }
    Ok(out)
}

/// The 2 × 2, stride-2 max pooling of the NHWC tensor `x` on the array
/// (`recant_workloads::qconv::max_pool_2x2`'s windows and output order),
/// checked against `want`: the runs and the array's pooled tensor.
pub fn max_pool_2x2(
    part: &'static str,
    x: &QTensor,
    want: &QTensor,
) -> Result<(Vec<LaneTile>, QTensor), String> {
    let [b, h, w, c] = x.shape;
    let mut lanes = Vec::with_capacity(want.data.len());
    for n in 0..b {
        for y in 0..h / 2 {
            for x0 in 0..w / 2 {
                for ch in 0..c {
                    let taps: Vec<i32> = [(0, 0), (0, 1), (1, 0), (1, 1)]
                        .iter()
                        .map(|&(dy, dx)| i32::from(x.at(n, 2 * y + dy, 2 * x0 + dx, ch)))
                        .collect();
                    lanes.push(pool::max_lane(&taps).map_err(|e| format!("{part}: {e:?}"))?);
                }
            }
        }
    }
    let gold: Vec<i32> = want.data.iter().map(|&v| i32::from(v)).collect();
    let runs = tiles((part, 0), &lanes, &gold)?;
    let data = runs.iter().flat_map(|t| t.out.iter().map(|&v| v as i8));
    let y = QTensor::new(want.shape, data.collect(), x.zero_point);
    Ok((runs, y))
}
