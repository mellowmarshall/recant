//! The array kernel of each stage of an imported ONNX model (#48, #49):
//! a layer's exact requantization ([`requant_ort::solve`]); a `MaxPool`
//! as one signed maximum per PE ([`pool::max_lane`]); an `AveragePool`
//! or `GlobalAveragePool` as one window sum and one exact tuple per
//! table key ([`pool::avg_lane`], [`requant_ort::solve_steps`]); a
//! residual `Add` as one exact fixed-point tuple ([`qadd::solve`],
//! proved on all 65,536 int8 pairs). Each pool or `Add` stage runs as
//! [`crate::apps_lanes`] runs of 16 outputs.
//!
//! **What stays on the controller** ([`PeStage::Controller`], with its
//! reason, not priced [I]): a pool window past the lanes' tap registers,
//! an `Add` with no exact tuple, and an `AveragePool` key whose output is
//! not a monotone function of the int8 window sum. That last one is ORT's
//! `f32` window sum at an inexact scale (`recant_onnx::pool`): its 2-tap
//! table can give two outputs for one sum a + b, depending on the taps.
//! No PE tuple over the sum follows it, and none over any linear form
//! α a + β b either: on the line a + b = s such a map is monotone in a,
//! and ORT's sum is symmetric in (a, b), so a monotone map would be
//! constant on the line, which ORT's is not. The PE would have to round
//! each tap's `f32` product at its own binade.

use std::collections::BTreeMap;
use std::fmt::Write;

use recant_onnx::graph::Stage;
use recant_onnx::pool::{AvgPool, Key};
use recant_onnx::requant::{QMAX, QMIN};

use crate::apps_lanes::{self, LaneTile};
use crate::kernels::lanes::{Lane, TAPS};
use crate::kernels::qadd::{self, AddTuple};
use crate::kernels::requant_ort::{self, OrtRequant};
use crate::kernels::{KernelError, pool};

/// The array kernel of one stage (module docs).
#[derive(Clone, Debug, PartialEq)]
pub enum PeStage {
    /// A layer: GEMM tiles with this requantization.
    Layer(OrtRequant),
    /// A `MaxPool`: one maximum per PE.
    MaxPool,
    /// An average pool: one tuple per key of `AvgPool::keys`, over the
    /// window sum K = Σ (x − zx).
    AvgPool(Vec<OrtRequant>),
    /// A residual `Add`: one tuple.
    Add(AddTuple),
    /// A stage the array does not run, and why.
    Controller(String),
}

/// The output of an `AveragePool` key at the int8 window sum, when it
/// is a function of the sum (an exact-sum key, or a table of 1 or 2 taps
/// that maps each sum to one output); else the reason.
fn by_sum(i: usize, p: &AvgPool, key: Key, block: &[i32]) -> Result<Vec<i32>, String> {
    let m = key.0 as i32;
    if !p.lut(key, i).map_err(|e| e.to_string())? {
        return Ok((QMIN * m..=QMAX * m).map(|s| p.value(key, s)).collect());
    }
    // each sum's distinct outputs, with the first table entry of each
    let mut by: BTreeMap<i32, Vec<(i32, usize)>> = BTreeMap::new();
    for (e, &y) in block.iter().enumerate() {
        let s = match m {
            1 => e as i32 + QMIN,
            _ => (e / 256) as i32 + (e % 256) as i32 + 2 * QMIN,
        };
        let v = by.entry(s).or_default();
        if v.iter().all(|x| x.0 != y) {
            v.push((y, e));
        }
    }
    let split: Vec<(&i32, &Vec<(i32, usize)>)> = by.iter().filter(|x| x.1.len() > 1).collect();
    let Some(&(s, v)) = split.first() else {
        return Ok(by.values().map(|v| v[0].0).collect());
    };
    let pair = |e: usize| ((e / 256) as i32 + QMIN, (e % 256) as i32 + QMIN);
    Err(format!(
        "key {key:?}: ORT's f32 window sum at input scale {} is not a function of the int8 window sum ({} of {} sums give two outputs, first a + b = {s}: {:?} → {}, {:?} → {}); it is symmetric in the taps, so no monotone map of a·α + b·β, which would be constant on each line a + b = s, is exact",
        p.x.scale,
        split.len(),
        by.len(),
        pair(v[0].1),
        v[0].0,
        pair(v[1].1),
        v[1].0
    ))
}

/// The tuples of an average pool, one per key, or why it stays on the
/// controller.
fn avg(i: usize, p: &AvgPool) -> Result<Vec<OrtRequant>, String> {
    let (keys, _) = p.keys();
    let blocks = p.blocks(i).map_err(|e| e.to_string())?;
    let zy = p.y.zero.clamp(QMIN, QMAX);
    keys.iter()
        .zip(&blocks)
        .map(|(&key, block)| {
            if key.0 > TAPS.len() {
                return Err(format!("key {key:?}: more than {} taps", TAPS.len()));
            }
            let m = key.0 as i32;
            let g = by_sum(i, p, key, block)?;
            let k0 = m * (QMIN - p.x.zero);
            let f = |k: i32| g[(k - k0) as usize];
            let range = (k0, m * (QMAX - p.x.zero));
            requant_ort::solve_steps(&f, range, (zy, QMIN, !p.global))
                .map_err(|e| format!("key {key:?}: {e}"))
        })
        .collect()
}

/// The array kernel of stage `i`: a layer's refusal is an error (as
/// before #48); a pool's or an `Add`'s puts it on the controller.
pub fn solve(i: usize, s: &Stage) -> Result<PeStage, String> {
    let controller = |why: String| Ok(PeStage::Controller(why));
    match s {
        Stage::Layer(l) => requant_ort::solve(l, i)
            .map(PeStage::Layer)
            .map_err(|e| format!("stage {i}: {e}")),
        Stage::MaxPool(w) => {
            let most = (0..w.outputs()).map(|j| w.pool_taps(j).len()).max();
            match most.unwrap_or(0) <= pool::MAX_TAPS {
                true => Ok(PeStage::MaxPool),
                false => controller(format!("windows past {} taps", pool::MAX_TAPS)),
            }
        }
        Stage::AvgPool(p) => avg(i, p).map(PeStage::AvgPool).or_else(controller),
        Stage::Add(a) => match qadd::solve(a) {
            Ok(t) => Ok(PeStage::Add(t)),
            Err(e) => controller(e.to_string()),
        },
    }
}

/// The runs of pool or `Add` stage `i` (kernel `k`) on the values so far,
/// against its golden output `y` (no runs for a layer or a controller
/// stage).
pub fn lane_tiles(
    i: usize,
    s: &Stage,
    k: &PeStage,
    vals: &[Vec<i32>],
    y: &[i32],
) -> Result<Vec<LaneTile>, String> {
    let x = vals.last().map_or(&[][..], Vec::as_slice);
    let window = |taps: Vec<usize>| -> Vec<i32> { taps.into_iter().map(|t| x[t]).collect() };
    let lanes: Result<Vec<Lane>, KernelError> = match (s, k) {
        (Stage::MaxPool(w), PeStage::MaxPool) => (0..w.outputs())
            .map(|j| pool::max_lane(&window(w.pool_taps(j))))
            .collect(),
        (Stage::AvgPool(p), PeStage::AvgPool(ts)) => {
            let (_, at) = p.keys();
            (0..p.window.outputs())
                .map(|j| pool::avg_lane(&window(p.taps(j).0), p.x.zero, &ts[at[j]]))
                .collect()
        }
        (Stage::Add(a), PeStage::Add(t)) => {
            let [(u, _), (v, _)] = a.inputs;
            (0..a.n).map(|e| t.lane(vals[u][e], vals[v][e])).collect()
        }
        _ => return Ok(Vec::new()),
    };
    let lanes = lanes.map_err(|e| format!("stage {i}: {e:?}"))?;
    apps_lanes::tiles((part(s), i), &lanes, y).map_err(|e| format!("stage {i}: {e}"))
}

/// The ledger part of a stage.
pub fn part(s: &Stage) -> &'static str {
    match s {
        Stage::Layer(l) if l.conv.is_some() => "Conv",
        Stage::Layer(_) => "Gemm",
        Stage::MaxPool(_) => "MaxPool",
        Stage::AvgPool(_) => "AvgPool",
        Stage::Add(_) => "Add",
    }
}

/// The markdown table of the model's pool and `Add` stages: each one's
/// array kernel and runs, or why it stays on the controller.
pub fn table(stages: &[Stage], pe: &[PeStage], lanes: &[LaneTile]) -> String {
    if pe.iter().all(|k| matches!(k, PeStage::Layer(_))) {
        return String::new();
    }
    let mut s =
        String::from("\n| Stage | Op | Outputs | Runs | On the array |\n|---|---|---|---|---|\n");
    for (i, (st, k)) in stages.iter().zip(pe).enumerate() {
        let what = match k {
            PeStage::Layer(_) => continue,
            PeStage::MaxPool => "signed max: a biased `SLTUX` and `CSWAP` per tap".to_string(),
            PeStage::AvgPool(ts) => {
                let t: Vec<String> = ts
                    .iter()
                    .map(|t| {
                        format!(
                            "K {}..={}: ℓ {} m {} r {}",
                            t.range.0, t.range.1, t.shl, t.m, t.r
                        )
                    })
                    .collect();
                format!("window sum, then {}", t.join("; "))
            }
            PeStage::Add(t) => format!(
                "ℓ {} m_a {} m_b {} c {} r {} (all 65,536 pairs)",
                t.shl, t.ma, t.mb, t.c, t.r
            ),
            PeStage::Controller(why) => format!("no: controller-side, not priced [I]: {why}"),
        };
        let runs = lanes.iter().filter(|t| t.stage == i).count();
        let _ = writeln!(
            s,
            "| {i} | {} | {} | {runs} | {what} |",
            part(st),
            st_outputs(st)
        );
    }
    s
}

fn st_outputs(s: &Stage) -> usize {
    match s {
        Stage::Layer(l) => l.n,
        Stage::MaxPool(w) => w.outputs(),
        Stage::AvgPool(p) => p.window.outputs(),
        Stage::Add(a) => a.n,
    }
}
