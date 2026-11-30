//! App 3, `infra_vibration_anomaly` (#48, slice 1): the energy of one
//! inference of a structural vibration monitor. One inference runs
//! [`KERNELS`] on the array: the report's Q15 FIR ([`FIR_KERNEL`],
//! Baseline A's 16 taps and 64 samples) and every im2col GEMM tile of the
//! fixed INT8 classifier `recant_workloads::qcnn` on
//! [`crate::kernels::gemm`], output stationary on the 4 × 4 array:
//!
//! - conv1: 64 tiles, M 256 · K 9 · N 4 (4 output pixels × 4 channels each);
//! - conv2: 8 tiles, M 16 · K 36 · N 8 (4 pixels × 4 channels each);
//! - fc: 1 tile, M 1 · K 32 · N 4, A padded to 4 rows with its zero point;
//!
//! and both 2 × 2 max poolings on [`crate::kernels::pool`], one pooled
//! output per PE ([`crate::apps_lanes`]):
//!
//! - pool1: 16 runs of 16 outputs (8 × 8 pixels × 4 channels);
//! - pool2: 2 runs of 16 (2 × 2 pixels × 8 channels).
//!
//! Each layer's A is the im2col of the array's own pooled output of the
//! layer before it, im2col'd on the controller ([`NOT_PRICED`]); each
//! pooling reads the array's own output of its convolution. Every tile
//! and pooling run must equal `Cnn::trace` (forward) bit for bit, and its
//! full backward run must give back its initial state (registers,
//! latches, port FIFOs) with the forward activity; the FIR must equal
//! `recant_workloads::fir`, leave its registers and latches as configured
//! and run back the same way. [`Inference::run`] refuses any other result.
//!
//! **Ledger.** The inference's energy is the sum of the runs' (forward
//! only) [`Ledger::of`] totals at every stage-2 operating point and both
//! modes, against both Baseline A sums [`BASELINE_SUMS`] (`fir + qcnn`,
//! `fir + qcnn_im2col`: Baseline A runs the whole network on the core,
//! pooling and its multipliers' set-up included). Every row carries its
//! set's label ([`Prices::label`]): CALIBRATED at 10 MHz, UNCALIBRATED at
//! 1 MHz (#23's gate state at each pick).
//!
//! **Continuous vs burst.** The inference's tank at [`INFERENCE_HZ`] [I]
//! is [`apps_tank::profile`] on the runs' real tank traces, every tile
//! back to back ([`crate::apps_tank`]).

use std::fmt::Write;

use recant_energy::calibrate::Pair;
use recant_spice::tank_schema::PHASES;
use recant_workloads::qcnn::{
    self, CONV1_PARAMS, CONV1_QUANT, CONV2_PARAMS, CONV2_QUANT, Cnn, ConvPath, LOGIT_QUANT, Layer,
};
use recant_workloads::qconv::{Conv2dParams, QTensor, im2col};
use recant_workloads::qgemm::{OutputQuant, QMatrix};
use recant_workloads::quant::Activation;

use crate::apps_lanes::{self, LaneTile};
use crate::apps_orbital::mid_eta;
use crate::apps_tank::{self, STARTUP_TAUS, TankProfile, pair};
use crate::baseline::{self, Baseline};
use crate::cases::Case;
use crate::config::Topology;
use crate::kernels::{Run, gemm};
use crate::ledger::{Ledger, Mode, Shape};
use crate::prices::Prices;

/// The FIR of an inference, by [`Case::name`].
pub const FIR_KERNEL: &str = "Q15 FIR";

/// The parts of one inference: the FIR, then the classifier's layers and
/// poolings, in the order they run.
pub const KERNELS: [&str; 6] = [FIR_KERNEL, "conv1", "pool1", "conv2", "pool2", "fc"];

/// The inference rate, Hz [I]: one anomaly classification per second.
pub const INFERENCE_HZ: f64 = 1.0;

/// The Baseline A workloads summed against one inference.
pub const BASELINE_SUMS: [[&str; 2]; 2] = [["fir", "qcnn"], ["fir", "qcnn_im2col"]];

/// The work of an inference outside the array, not priced [I].
pub const NOT_PRICED: &str = "the configuration load of each run (the FIR, every tile and every pooling run) not priced [I]; controller-side im2col (every tile's A matrix, the fc tile's padding rows included) not priced [I]; the flatten (pool2's output read as the fc row, no arithmetic) not priced [I]; Tier-2 NVM boot load of the weights not priced [I]";

/// One GEMM tile of the classifier and its run.
#[derive(Clone, Debug)]
pub struct Tile {
    /// Its layer.
    pub layer: &'static str,
    /// Its first output row (pixel) and first channel.
    pub at: (usize, usize),
    /// The array's 4 × 4 result, row-major.
    pub c: Vec<i8>,
    /// `Cnn::trace`'s values for the tile's real rows, row-major.
    pub want: Vec<i8>,
    /// The forward run.
    pub run: Run,
}

/// One inference's runs, every one checked (module docs).
#[derive(Clone, Debug)]
pub struct Inference {
    /// The FIR's forward run.
    pub fir: Run,
    /// The classifier's tiles in layer order.
    pub tiles: Vec<Tile>,
    /// The pooling runs (pool1, then pool2).
    pub pools: Vec<LaneTile>,
    /// The array's logits.
    pub logits: Vec<i8>,
    /// The weight bytes loaded from Tier-2 NVM at boot (not priced [I]).
    pub weight_bytes: usize,
}

/// One Baseline A sum of an inference.
#[derive(Clone, Debug, PartialEq)]
pub struct VibBaseline {
    /// The Baseline A workloads summed.
    pub workloads: Vec<&'static str>,
    /// Their energy, J.
    pub energy_j: f64,
    /// The array's energy over Baseline A's (low..high).
    pub ratio: Pair,
}

/// One inference at one pick, η and mode.
#[derive(Clone, Debug, PartialEq)]
pub struct VibRow {
    /// The stage-2 set.
    pub set: String,
    /// Its label.
    pub label: String,
    /// The ledger mode.
    pub mode: Mode,
    /// The η.
    pub eta: f64,
    /// Each part's ledger total, J (low..high), in [`KERNELS`] order.
    pub parts: Vec<(&'static str, Pair)>,
    /// Their sum, J (low..high).
    pub energy_j: Pair,
    /// The array cycles of the inference's runs.
    pub cycles: u64,
    /// Both Baseline A sums, in [`BASELINE_SUMS`] order.
    pub baseline: Vec<VibBaseline>,
}

/// Whether the full backward run of `run` gives back its initial state
/// with the forward run's activity.
pub fn reverses(run: &Run) -> bool {
    let mut e = run.engine.clone();
    let n = e.counters().cycles;
    let k = e.run(n, true);
    k == Ok(n) && e.state() == &run.initial && e.counters().backward == e.counters().forward
}

/// One layer as GEMM tiles: its input (im2col'd with `params`, or one
/// flat row), weights, output quant and `Cnn::trace`'s output (rows × N).
struct Gemm<'a> {
    name: &'static str,
    a: &'a QTensor,
    params: Option<&'a Conv2dParams>,
    layer: &'a Layer,
    zout: i8,
    act: Activation,
    want: &'a [i8],
}

/// The tiles of `g` and the layer's output (rows × N), row-major.
fn layer(g: &Gemm) -> Result<(Vec<Tile>, Vec<i8>), String> {
    let t = Topology::DEFAULT;
    let [n, kh, kw, cin] = g.layer.filter.shape;
    let k = kh * kw * cin;
    let (a, rows) = match g.params {
        Some(p) => im2col(g.a, kh, kw, p),
        None => (g.a.data.clone(), 1),
    };
    if n % t.cols != 0 || a.len() != rows * k || g.want.len() != rows * n {
        return Err(format!("{}: not a whole number of tiles", g.name));
    }
    let (mut tiles, mut out) = (Vec::new(), vec![0i8; rows * n]);
    for r0 in (0..rows).step_by(t.rows) {
        let real = (rows - r0).min(t.rows);
        let mut ta = a[r0 * k..(r0 + real) * k].to_vec();
        ta.resize(t.rows * k, g.a.zero_point);
        for c0 in (0..n).step_by(t.cols) {
            let ch = c0..c0 + t.cols;
            let rq = match g.layer.requant.len() {
                1 => &g.layer.requant[..],
                _ => &g.layer.requant[ch.clone()],
            };
            let q = OutputQuant {
                requant: rq,
                zero_point: g.zout,
                act: g.act,
            };
            let am = QMatrix {
                data: &ta,
                rows: t.rows,
                cols: k,
                zero_point: g.a.zero_point,
            };
            let wm = QMatrix {
                data: &g.layer.filter.data[c0 * k..ch.end * k],
                rows: t.cols,
                cols: k,
                zero_point: 0,
            };
            let (c, run) = gemm::run(&am, &wm, &g.layer.bias[ch.clone()], &q)
                .map_err(|e| format!("{} tile ({r0}, {c0}): {e:?}", g.name))?;
            let mut want = Vec::new();
            for r in 0..real {
                let row = (r0 + r) * n;
                want.extend_from_slice(&g.want[row + c0..row + ch.end]);
                out[row + c0..row + ch.end].copy_from_slice(&c[r * t.cols..(r + 1) * t.cols]);
            }
            if c[..want.len()] != want[..] || !reverses(&run) {
                return Err(format!("{} tile ({r0}, {c0}): not bit-exact", g.name));
            }
            tiles.push(Tile {
                layer: g.name,
                at: (r0, c0),
                c,
                want,
                run,
            });
        }
    }
    Ok((tiles, out))
}

impl Inference {
    /// The FIR of `cases` and every tile of [`Cnn::fixed`] on its input
    /// (module docs); refuses a result that is not bit-exact or reversible.
    pub fn run(cases: &[Case]) -> Result<Inference, String> {
        let fir = fir_run(cases)?;
        let cnn = Cnn::fixed();
        let x = qcnn::input();
        let tr = cnn.trace(&x, ConvPath::Im2col);
        let conv = |a, name, p, l, zp, want| Gemm {
            name,
            a,
            params: Some(p),
            layer: l,
            zout: zp,
            act: Activation::relu(zp),
            want,
        };
        let (mut tiles, y1) = layer(&conv(
            &x,
            "conv1",
            &CONV1_PARAMS,
            &cnn.conv1,
            CONV1_QUANT.1,
            &tr.conv1.data,
        ))?;
        let y1 = QTensor::new(tr.conv1.shape, y1, CONV1_QUANT.1);
        let (mut pools, p1) = apps_lanes::max_pool_2x2("pool1", &y1, &tr.pool1)?;
        let (t2, y2) = layer(&conv(
            &p1,
            "conv2",
            &CONV2_PARAMS,
            &cnn.conv2,
            CONV2_QUANT.1,
            &tr.conv2.data,
        ))?;
        let y2 = QTensor::new(tr.conv2.shape, y2, CONV2_QUANT.1);
        let (pools2, p2) = apps_lanes::max_pool_2x2("pool2", &y2, &tr.pool2)?;
        pools.extend(pools2);
        let (t3, logits) = layer(&Gemm {
            name: "fc",
            a: &p2,
            params: None,
            layer: &cnn.fc,
            zout: LOGIT_QUANT.1,
            act: Activation::NONE,
            want: &tr.logits,
        })?;
        tiles.extend(t2.into_iter().chain(t3));
        let weight_bytes = [&cnn.conv1, &cnn.conv2, &cnn.fc]
            .iter()
            .map(|l| l.filter.data.len())
            .sum();
        Ok(Inference {
            fir,
            tiles,
            pools,
            logits,
            weight_bytes,
        })
    }

    /// Every run with its part, in [`KERNELS`] order (the order they run).
    pub fn runs(&self) -> Vec<(&'static str, &Run)> {
        let mut r = vec![(FIR_KERNEL, &self.fir)];
        for k in &KERNELS[1..] {
            r.extend(
                self.tiles
                    .iter()
                    .filter(|t| t.layer == *k)
                    .map(|t| (t.layer, &t.run)),
            );
            r.extend(
                self.pools
                    .iter()
                    .filter(|t| t.part == *k)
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

    /// Each part's ledger total at `p`, `eta`, `mode`, in [`KERNELS`] order.
    pub fn ledger(&self, p: &Prices, eta: f64, mode: Mode) -> Vec<(&'static str, Pair)> {
        price(&self.runs(), &KERNELS, p, eta, mode)
    }
}

/// The [`FIR_KERNEL`] case's run, refused unless it is bit-exact with its
/// golden, leaves its registers and latches as configured and reverses.
pub fn fir_run(cases: &[Case]) -> Result<Run, String> {
    let fir = cases
        .iter()
        .find(|c| c.name == FIR_KERNEL)
        .ok_or_else(|| format!("no {FIR_KERNEL} case"))?;
    let (end, start) = (fir.run.engine.state(), &fir.run.initial);
    let clean = end.regs == start.regs && end.latches == start.latches;
    if !(fir.matches_golden && clean && reverses(&fir.run)) {
        return Err(format!("{FIR_KERNEL}: not bit-exact or not reversible"));
    }
    Ok(fir.run.clone())
}

/// Each part's ledger total of `runs` at `p`, `eta`, `mode`: the sum of
/// its runs' forward [`Ledger::of`] totals, in `kernels` order.
pub fn price(
    runs: &[(&'static str, &Run)],
    kernels: &[&'static str],
    p: &Prices,
    eta: f64,
    mode: Mode,
) -> Vec<(&'static str, Pair)> {
    let mut parts: Vec<(&'static str, Pair)> = kernels.iter().map(|&k| (k, (0.0, 0.0))).collect();
    for &(name, run) in runs {
        let e = &run.engine;
        let l = Ledger::of(e.counters(), &Shape::of(e.array().config()), p, eta, mode);
        let (lo, hi) = l.total();
        if let Some(x) = parts.iter_mut().find(|x| x.0 == name) {
            x.1 = (x.1.0 + lo, x.1.1 + hi);
        }
    }
    parts
}

/// The parts' total, J (low..high).
pub fn sum(parts: &[(&'static str, Pair)]) -> Pair {
    parts
        .iter()
        .fold((0.0, 0.0), |a, x| (a.0 + x.1.0, a.1 + x.1.1))
}

/// Both Baseline A sums of an inference, in [`BASELINE_SUMS`] order.
pub fn baseline_sums() -> Result<Vec<(Vec<&'static str>, f64)>, String> {
    let fir = match baseline::rows_for(FIR_KERNEL)?.as_slice() {
        [b] if b.workload == BASELINE_SUMS[0][0] => b.energy,
        _ => return Err(format!("{FIR_KERNEL}: not one Baseline A `fir` row")),
    };
    BASELINE_SUMS
        .iter()
        .map(|&[f, w]| {
            let b = Baseline::row(recant_energy::BASELINE_A_TSV, w)?;
            Ok((vec![f, w], fir + b.energy))
        })
        .collect()
}

/// The inference rows: every pick of `prices`, every η, both modes.
pub fn rows(inf: &Inference, prices: &[Prices]) -> Result<Vec<VibRow>, String> {
    rows_of(&inf.runs(), &KERNELS, prices)
}

/// The rows of an inference's `runs` (parts in `kernels` order): every
/// pick of `prices`, every η, both modes, against both Baseline A sums.
pub fn rows_of(
    runs: &[(&'static str, &Run)],
    kernels: &[&'static str],
    prices: &[Prices],
) -> Result<Vec<VibRow>, String> {
    let sums = baseline_sums()?;
    let cycles = runs.iter().map(|r| r.1.engine.counters().cycles).sum();
    let mut out = Vec::new();
    for p in prices {
        for mode in Mode::ALL {
            for &eta in p.etas() {
                let parts = price(runs, kernels, p, eta, mode);
                let e = sum(&parts);
                let baseline = sums
                    .iter()
                    .map(|(w, a)| VibBaseline {
                        workloads: w.clone(),
                        energy_j: *a,
                        ratio: (e.0 / a, e.1 / a),
                    })
                    .collect();
                out.push(VibRow {
                    set: p.name.clone(),
                    label: p.label(),
                    mode,
                    eta,
                    parts,
                    energy_j: e,
                    cycles,
                    baseline,
                });
            }
        }
    }
    Ok(out)
}

/// The tank profiles: every pick of `prices`, both modes (module docs).
pub fn tank(inf: &Inference, prices: &[Prices]) -> Result<Vec<TankProfile>, String> {
    tank_of(&inf.runs(), &KERNELS, prices)
}

/// The tank profiles of an inference's `runs`, back to back at
/// [`INFERENCE_HZ`]: every pick of `prices`, both modes.
pub fn tank_of(
    runs: &[(&'static str, &Run)],
    kernels: &[&'static str],
    prices: &[Prices],
) -> Result<Vec<TankProfile>, String> {
    let cfgs: Vec<_> = runs.iter().map(|r| r.1.engine.array().config()).collect();
    let mut out = Vec::new();
    for p in prices {
        for mode in Mode::ALL {
            let eta = mid_eta(p);
            let e = sum(&price(runs, kernels, p, eta, mode));
            out.push(apps_tank::profile(&cfgs, p, mode, INFERENCE_HZ, eta, e)?);
        }
    }
    Ok(out)
}

/// App 3's markdown section: the ledger table per set, then the tank.
pub fn markdown(inf: &Inference, rows: &[VibRow], tank: &[TankProfile]) -> String {
    let mut s = format!(
        "## App 3: infra_vibration_anomaly (#48)\n\nOne inference = the Q15 FIR + {} qcnn GEMM tiles (conv1, conv2, fc) + {} max-pooling runs (pool1, pool2; one pooled output per PE, a biased `SLTUX` and `CSWAP` per tap, uncomputed), each bit-exact with `qcnn::Cnn::trace` and reversible, priced by the ledger at every η of the set; Baseline A = `fir` + the whole network (`qcnn` or `qcnn_im2col`). Ratio = the array's energy over Baseline A's. Not priced: {NOT_PRICED} ({} weight bytes).\n",
        inf.tiles.len(),
        inf.pools.len(),
        inf.weight_bytes
    );
    let mut set = String::new();
    for r in rows {
        if r.set != set {
            set.clone_from(&r.set);
            let _ = writeln!(
                s,
                "\n### {} ({})\n\n| Mode | η | {} | Inference (nJ) | Baseline A | Baseline A (nJ) | Ratio |\n{}|",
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
        "\n### Continuous vs burst, one inference at {INFERENCE_HZ} Hz [I]\n\nAssumed: the FIR, every tile and every pooling run back to back on one tank, configuration load not priced [I]. Tank: one #18 reference bank per rail, {PHASES} rails (`recant_spice::bank::Design::new`, equal Q), trimmed for the burst's mean data load and ballast; stored energy, motional loss per cycle and the slowest harmonic's envelope τ from its steady state. Continuous = idle cycles × the banks' loss per cycle, a LOWER BOUND; burst = stored (drained, none recovered) + the {STARTUP_TAUS}-τ ring-up [I] cycles × the loss per cycle, an UPPER BOUND. Both bounds are of the banks' own loss; the rails' resistive loss in idle and ring-up cycles, the idle ballast and the array's idle energy are not priced in either. Both add the burst's ballast enables.\n"
    );
    apps_tank::table(&mut s, tank);
    s
}
