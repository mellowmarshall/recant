//! App 3 on a real ONNX model (#48 slices 2 to 4, #951, #986): one
//! inference of the vibration monitor with a committed `quantize_static`
//! QDQ model
//! (`recant-onnx/data/`) as the classifier. [`OnnxModel::new`] imports it
//! with [`recant_onnx::import`] and solves every stage's array kernel
//! ([`crate::apps_vib_onnx_stages`]): each layer's exact PE
//! requantization ([`crate::kernels::requant_ort::solve`], proved on every
//! reachable accumulator, else refused), each pool's and residual `Add`'s
//! exact lane program, or the reason it stays on the controller.
//! [`OnnxModel::infer`] runs the report's Q15 FIR
//! ([`crate::apps_vib::fir_run`]), every layer as 4 × 4 GEMM tiles on
//! [`gemm::tile`] with the ORT requantizer, and every `MaxPool`,
//! `AveragePool`, `GlobalAveragePool` and residual `Add` the array runs as
//! runs of 16 outputs, one per PE ([`crate::apps_lanes`]):
//!
//! - a `Conv` is the im2col GEMM: A holds one row per output pixel (its
//!   in-input taps, the zero point `za` at each padded tap, which adds 0),
//!   W one row per output channel (its `[c_in, kernel..]` weights);
//! - a dense layer is one row of A (the flat input) against its `n` rows;
//! - rows and channels past a multiple of 4 are padding: A rows of `za`,
//!   W rows of `zw` with bias 0, their results dropped;
//! - a pool or an `Add` streams each output's own taps (its window, or
//!   its two inputs: the skip value is held by the controller between its
//!   readers) into one PE ([`NOT_PRICED`]); `Flatten` is a reading order.
//!
//! Every stage's output must equal [`recant_onnx::requant::stage`] and the
//! ONNX Runtime 1.32.0 record of that stage's output, every real tile and
//! lane output must equal both, and every run's
//! full backward run must give back its initial state (registers, latches,
//! port FIFOs) with the forward activity; anything else is refused.
//!
//! **Ledger.** The same as [`crate::apps_vib`]: the runs' forward
//! [`crate::ledger::Ledger::of`] totals per part ([`KERNELS`]) at every
//! stage-2 point and both modes, against both Baseline A sums, and the
//! continuous vs burst tank of [`crate::apps_tank`] at
//! [`crate::apps_vib::INFERENCE_HZ`] [I]. Every row carries its set's
//! label (CALIBRATED at 10 MHz, UNCALIBRATED at 1 MHz). Baseline A runs `recant_workloads::qcnn`, not this
//! model: the ratio compares two architectures [I].

use std::fmt::Write;

use recant_onnx::graph::{Net, QLayer, Stage};
use recant_onnx::requant::stage;
use recant_workloads::qgemm::QMatrix;

use crate::apps_lanes::LaneTile;
use crate::apps_tank::{self, TankProfile, pair};
use crate::apps_vib::{self, FIR_KERNEL, INFERENCE_HZ, VibRow, fir_run, reverses};
use crate::apps_vib_onnx_stages::{self as stages, PeStage};
use crate::cases::Case;
use crate::config::Topology;
use crate::kernels::requant_ort::OrtRequant;
use crate::kernels::{Run, gemm};
use crate::prices::Prices;

/// The parts of one inference: the FIR, then the model's stages by kind.
pub const KERNELS: [&str; 6] = [FIR_KERNEL, "Conv", "Gemm", "MaxPool", "AvgPool", "Add"];

/// The work of an inference outside the array, not priced [I].
pub const NOT_PRICED: &str = "the configuration load of each run (the FIR, every tile and every pool or Add run) not priced [I]; controller-side im2col (every Conv tile's A matrix) and the padding rows and channels of every tile not priced [I]; the skip value held off the array between its two readers and the Flatten (a reading order) not priced [I]; each stage the stage table marks controller-side, with its reason, not priced [I]; Tier-2 NVM boot load of the weights not priced [I]; the model-architecture comparison (this ONNX model on the array against Baseline A's `qcnn`) [I]";

/// An imported model with its stages' array kernels.
#[derive(Clone, Debug)]
pub struct OnnxModel {
    /// The matched chain.
    pub net: Net,
    /// Each stage's array kernel, or why it runs on the controller.
    pub pe: Vec<PeStage>,
    /// The int8 weight bytes loaded from Tier-2 NVM at boot (not priced [I]).
    pub weight_bytes: usize,
}

/// One GEMM tile of a layer and its run.
#[derive(Clone, Debug)]
pub struct OnnxTile {
    /// Its stage.
    pub stage: usize,
    /// Its part ([`KERNELS`]).
    pub part: &'static str,
    /// Its first row (output pixel) and first channel.
    pub at: (usize, usize),
    /// The array's 4 × 4 result, row-major.
    pub c: Vec<i8>,
    /// The golden (and ORT) values of its real entries, row-major.
    pub want: Vec<i32>,
    /// The forward run.
    pub run: Run,
}

/// One inference's runs, every one checked (module docs).
#[derive(Clone, Debug)]
pub struct OnnxInference {
    /// The FIR's forward run.
    pub fir: Run,
    /// The GEMM tiles in stage order.
    pub tiles: Vec<OnnxTile>,
    /// The pool and `Add` runs in stage order.
    pub lanes: Vec<LaneTile>,
    /// Each stage's output (equal to the array's where it runs there).
    pub outputs: Vec<Vec<i32>>,
}

/// One row of a committed ONNX Runtime record (`recant-onnx/data/*_ort.tsv`).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct OrtRecord {
    /// The row's true digit.
    pub label: Option<usize>,
    /// ORT's int8 tensors: the input's `QuantizeLinear`, then each stage's output.
    pub q: Vec<Vec<i32>>,
}

/// Every data row of the ORT record `tsv` (its `#` lines and header skipped).
pub fn ort_records(tsv: &str) -> Result<Vec<OrtRecord>, String> {
    let ints = |s: &str| -> Result<Vec<i32>, String> {
        s.split(',')
            .map(|v| v.parse().map_err(|_| format!("{v} is not an int")))
            .collect()
    };
    tsv.lines()
        .filter(|l| !l.starts_with('#'))
        .skip(1)
        .map(|l| {
            let c: Vec<&str> = l.split('\t').collect();
            if c.len() < 9 {
                return Err(format!("{} columns, not 9 or more: {l}", c.len()));
            }
            Ok(OrtRecord {
                label: c[2].parse().ok(),
                q: c[4..c.len() - 1]
                    .iter()
                    .map(|t| ints(t))
                    .collect::<Result<_, _>>()?,
            })
        })
        .collect()
}

/// A layer as a GEMM: its rows (output pixels), K, its channels, A
/// (row-major) and the channel biases. Output (row p, channel c) is the
/// layer's flat output c · rows + p.
struct Shape {
    rows: usize,
    k: usize,
    channels: usize,
    a: Vec<i8>,
    bias: Vec<i32>,
}

fn int8(v: i32, what: &str) -> Result<i8, String> {
    i8::try_from(v).map_err(|_| format!("{what} {v} is not int8"))
}

/// The layer's GEMM over input `x` (module docs).
fn shape(l: &QLayer, x: &[i32]) -> Result<Shape, String> {
    let za = int8(l.za, "input zero point")?;
    let (rows, channels) = match &l.conv {
        Some(w) => (w.output.iter().product(), w.c_out),
        None => (1, l.n),
    };
    if rows * channels != l.n || channels == 0 {
        return Err("the outputs are not pixels × channels".into());
    }
    let k = l.w.len() / channels;
    let mut a = vec![za; rows * k];
    for p in 0..rows {
        for (i, t) in l.taps(p) {
            a[p * k + t] = int8(x[i], "input")?;
        }
    }
    let bias: Vec<i32> = (0..channels).map(|c| l.bias[c * rows]).collect();
    if (0..l.n).any(|j| l.bias[j] != bias[j / rows]) {
        return Err("a channel's bias differs between pixels".into());
    }
    Ok(Shape {
        rows,
        k,
        channels,
        a,
        bias,
    })
}

/// The tiles of layer `l` (stage `si`, tuple `t`) on `x`; `want` is its
/// golden output, which equals ORT's.
fn tiles(
    si: usize,
    l: &QLayer,
    t: &OrtRequant,
    x: &[i32],
    want: &[i32],
) -> Result<Vec<OnnxTile>, String> {
    let topo = Topology::DEFAULT;
    let g = shape(l, x)?;
    let (za, zw) = (int8(l.za, "za")?, int8(l.zw, "zw")?);
    let w: Vec<i8> =
        l.w.iter()
            .map(|&v| int8(v, "weight"))
            .collect::<Result<_, _>>()?;
    let rq = gemm::Requantizer {
        ops: t.ops(),
        registers: t.registers(),
    };
    let rqs = vec![rq; topo.cols];
    let part = if l.conv.is_some() { "Conv" } else { "Gemm" };
    let mut out = Vec::new();
    for r0 in (0..g.rows).step_by(topo.rows) {
        let real_rows = (g.rows - r0).min(topo.rows);
        let mut ta = g.a[r0 * g.k..(r0 + real_rows) * g.k].to_vec();
        ta.resize(topo.rows * g.k, za);
        for c0 in (0..g.channels).step_by(topo.cols) {
            let real_cols = (g.channels - c0).min(topo.cols);
            let mut tw = w[c0 * g.k..(c0 + real_cols) * g.k].to_vec();
            tw.resize(topo.cols * g.k, zw);
            let mut bias = g.bias[c0..c0 + real_cols].to_vec();
            bias.resize(topo.cols, 0);
            let am = QMatrix {
                data: &ta,
                rows: topo.rows,
                cols: g.k,
                zero_point: za,
            };
            let wm = QMatrix {
                data: &tw,
                rows: topo.cols,
                cols: g.k,
                zero_point: zw,
            };
            let at = format!("stage {si} tile ({r0}, {c0})");
            let run = gemm::tile(&am, &wm, &bias, &rqs)
                .and_then(|p| p.execute())
                .map_err(|e| format!("{at}: {e:?}"))?;
            let c = gemm::outputs(&run);
            let (mut got, mut exp) = (Vec::new(), Vec::new());
            for i in 0..real_rows {
                for j in 0..real_cols {
                    got.push(i32::from(c[i * topo.cols + j]));
                    exp.push(want[(c0 + j) * g.rows + r0 + i]);
                }
            }
            if got != exp || !reverses(&run) {
                return Err(format!("{at}: not bit-exact or not reversible"));
            }
            out.push(OnnxTile {
                stage: si,
                part,
                at: (r0, c0),
                c,
                want: exp,
                run,
            });
        }
    }
    Ok(out)
}

impl OnnxModel {
    /// Import `bytes` and solve every stage (module docs).
    pub fn new(bytes: &[u8]) -> Result<OnnxModel, String> {
        let m = recant_onnx::import(bytes).map_err(|e| e.to_string())?;
        let pe = m
            .net
            .stages
            .iter()
            .enumerate()
            .map(|(i, s)| stages::solve(i, s))
            .collect::<Result<_, _>>()?;
        let weight_bytes = m
            .net
            .stages
            .iter()
            .map(|s| match s {
                Stage::Layer(l) => l.w.len(),
                Stage::MaxPool(_) | Stage::AvgPool(_) | Stage::Add(_) => 0,
            })
            .sum();
        Ok(OnnxModel {
            net: m.net,
            pe,
            weight_bytes,
        })
    }

    /// The FIR of `cases` and every tile and lane run of the model on the
    /// int8 input `xq`; `ort` is ONNX Runtime's record of each stage's
    /// output. Refused unless every run and stage is bit-exact with both
    /// and every run reverses (module docs).
    pub fn infer(
        &self,
        cases: &[Case],
        xq: &[i32],
        ort: &[Vec<i32>],
    ) -> Result<OnnxInference, String> {
        let fir = fir_run(cases)?;
        if ort.len() != self.net.stages.len() {
            return Err(format!(
                "{} ORT stages, not {}",
                ort.len(),
                self.net.stages.len()
            ));
        }
        let (mut vals, mut tiles, mut lanes) = (vec![xq.to_vec()], Vec::new(), Vec::new());
        let mut outputs = Vec::new();
        for (i, (s, rec)) in self.net.stages.iter().zip(ort).enumerate() {
            let y = stage(s, &vals);
            if &y != rec {
                return Err(format!("stage {i}: the golden differs from ORT's record"));
            }
            match (s, &self.pe[i]) {
                (Stage::Layer(l), PeStage::Layer(t)) => {
                    let x = vals.last().expect("vals starts with the input");
                    tiles.extend(self::tiles(i, l, t, x, &y)?);
                }
                (_, k) => lanes.extend(stages::lane_tiles(i, s, k, &vals, &y)?),
            }
            outputs.push(y.clone());
            vals.push(y);
        }
        Ok(OnnxInference {
            fir,
            tiles,
            lanes,
            outputs,
        })
    }
}

impl OnnxInference {
    /// Every run with its part, in the order they run (stage order).
    pub fn runs(&self) -> Vec<(&'static str, &Run)> {
        let mut r = vec![(FIR_KERNEL, &self.fir)];
        for i in 0..self.outputs.len() {
            r.extend(
                self.tiles
                    .iter()
                    .filter(|t| t.stage == i)
                    .map(|t| (t.part, &t.run)),
            );
            r.extend(
                self.lanes
                    .iter()
                    .filter(|t| t.stage == i)
                    .map(|t| (t.part, &t.run)),
            );
        }
        r
    }

    /// The array cycles of the inference.
    pub fn cycles(&self) -> u64 {
        self.runs()
            .iter()
            .map(|r| r.1.engine.counters().cycles)
            .sum()
    }
}

/// The inference rows: every pick of `prices`, every η, both modes.
pub fn rows(inf: &OnnxInference, prices: &[Prices]) -> Result<Vec<VibRow>, String> {
    apps_vib::rows_of(&inf.runs(), &KERNELS, prices)
}

/// The tank profiles: every pick of `prices`, both modes.
pub fn tank(inf: &OnnxInference, prices: &[Prices]) -> Result<Vec<TankProfile>, String> {
    apps_vib::tank_of(&inf.runs(), &KERNELS, prices)
}

/// The markdown section of model `name`: the requantization tuples, the
/// pool and `Add` stages, the ledger table per set, then the tank.
pub fn markdown(
    name: &str,
    m: &OnnxModel,
    inf: &OnnxInference,
    rows: &[VibRow],
    tank: &[TankProfile],
) -> String {
    let mut s = format!(
        "## App 3 on `{name}` (#48, #951)\n\nOne inference = the Q15 FIR + {} GEMM tiles + {} pool and Add runs of the ONNX model (each bit-exact with `recant_onnx` and ONNX Runtime 1.32.0, and reversible), priced by the ledger at every η of the set; Baseline A = `fir` + its own network (`qcnn` or `qcnn_im2col`). Ratio = the array's energy over Baseline A's. Not priced: {NOT_PRICED} ({} int8 weight bytes).\n\n| Stage | Accumulators | ℓ | m | r |\n|---|---|---|---|---|\n",
        inf.tiles.len(),
        inf.lanes.len(),
        m.weight_bytes
    );
    for (i, t) in m.pe.iter().enumerate() {
        if let PeStage::Layer(t) = t {
            let (lo, hi) = t.range;
            let _ = writeln!(s, "| {i} | {lo}..={hi} | {} | {} | {} |", t.shl, t.m, t.r);
        }
    }
    s.push_str(&stages::table(&m.net.stages, &m.pe, &inf.lanes));
    let mut set = String::new();
    for r in rows {
        if r.set != set {
            set.clone_from(&r.set);
            let _ = writeln!(
                s,
                "\n### {} ({})\n\n| Mode | η | {} | Inference (nJ) | Baseline A | Baseline A (nJ) | Ratio [I] |\n{}|",
                r.set,
                r.label,
                KERNELS.map(|k| format!("{k} (nJ)")).join(" | "),
                "|---".repeat(KERNELS.len() + 6)
            );
        }
        let parts: Vec<String> = r.parts.iter().map(|x| pair(x.1, 1e9, 3)).collect();
        for b in &r.baseline {
            let _ = writeln!(
                s,
                "| {} | {} | {} | {} | `{}` | {:.3} | {} |",
                r.mode.name(),
                r.eta,
                parts.join(" | "),
                pair(r.energy_j, 1e9, 3),
                b.workloads.join(" + "),
                b.energy_j * 1e9,
                pair(b.ratio, 1.0, 5)
            );
        }
    }
    let _ = writeln!(
        s,
        "\n### Continuous vs burst, one inference at {INFERENCE_HZ} Hz [I]\n\nAssumed: the FIR, every tile and every pool or Add run back to back on one tank, configuration load not priced [I]; the tank model of App 3 (`apps_tank`).\n"
    );
    apps_tank::table(&mut s, tank);
    s
}
