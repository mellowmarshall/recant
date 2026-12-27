//! Deterministic workload, fabric and FIFO sweeps plus thermal stress.

use super::{Activity, Floorplan, Signoff, Verdict, signoff, workloads};
use crate::{spatial_bridge::onnx_suite::run_onnx_suite, spatial_fabric::SpatialLinkKind};
use recant_mir::spatial::LinkKind;

/// FIFO credit policy applied independently to every channel.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Depth {
    /// One word.
    One,
    /// Two words.
    Two,
    /// Four words.
    Four,
    /// Entire burst on each individual FIFO.
    Full,
}

impl Depth {
    /// Iteration order for every comparison.
    pub const ALL: [Self; 4] = [Self::One, Self::Two, Self::Four, Self::Full];

    /// Report label.
    pub fn key(self) -> &'static str {
        match self {
            Self::One => "1",
            Self::Two => "2",
            Self::Four => "4",
            Self::Full => "full",
        }
    }

    pub(super) fn capacity(self, burst: usize) -> usize {
        match self {
            Self::One => 1,
            Self::Two => 2,
            Self::Four => 4,
            Self::Full => burst,
        }
    }
}

/// One verified timed run and its physical signoff.
#[derive(Clone, Debug, PartialEq)]
pub struct Row {
    /// Stable case identifier.
    pub workload: &'static str,
    /// Actual timed link technology.
    pub fabric: SpatialLinkKind,
    /// Configured FIFO policy.
    pub depth: Depth,
    /// Forward counters, duty factors and throughput.
    pub activity: Activity,
    /// Words in the exact post-commit reversal refusal, zero without commitment.
    pub committed_words: u64,
    /// Coupled thermal results.
    pub signoff: Signoff,
}

/// Full nominal sweep and an additional high-ambient overdrive evaluation.
#[derive(Clone, Debug, PartialEq)]
pub struct Suite {
    /// Nominal cases in contiguous groups ending with the full burst.
    pub rows: Vec<Row>,
    /// Index of the nominal trace used for the stress probe.
    pub probe_index: usize,
    /// Thermal stress parameters.
    pub stress: Floorplan,
    /// Solver failure with no fabricated operating point.
    pub probe: Signoff,
}

/// Check the full logical and physical matrix before returning any rows.
pub fn run_suite() -> Result<Suite, String> {
    let onnx = run_onnx_suite().map_err(|e| e.to_string())?;
    let mut rows = Vec::new();
    enum Workload {
        Onnx(&'static str),
        Heterogeneous,
        Commit,
        Fft,
    }
    use Workload::*;
    for (name, workload) in [
        ("baby_jev_tcn", Onnx("Baby Jev TCN")),
        ("rev_transformer", Onnx("RevTransformer")),
        ("hetero_4island_mir", Heterogeneous),
        ("commit_horizon_mir", Commit),
        ("fft8_spatial_dsp", Fft),
    ] {
        for link in LinkKind::ALL {
            let fabric =
                SpatialLinkKind::parse_key(link.name()).ok_or("unknown link technology")?;
            for depth in Depth::ALL {
                let (activity, committed_words) = match workload {
                    Onnx(model) => {
                        let case = onnx
                            .iter()
                            .find(|c| {
                                c.name == model
                                    && c.program
                                        .topology
                                        .channels
                                        .first()
                                        .is_some_and(|ch| ch.link == link)
                            })
                            .ok_or("missing ONNX graph")?;
                        workloads::onnx(case, depth).map(|a| (a, 0))
                    }
                    Fft => workloads::fft(fabric, depth).map(|a| (a, 0)),
                    Heterogeneous => workloads::mir(link, depth, false),
                    Commit => workloads::mir(link, depth, true),
                }
                .map_err(|e| format!("{name} {fabric:?} {depth:?}: {e}"))?;
                let signoff = signoff(&activity, Floorplan::default())
                    .map_err(|e| format!("{name} {fabric:?} {depth:?}: {e}"))?;
                rows.push(Row {
                    workload: name,
                    fabric,
                    depth,
                    activity,
                    committed_words,
                    signoff,
                });
            }
        }
    }
    let probe_index = rows
        .iter()
        .position(|row| {
            row.workload == "hetero_4island_mir"
                && row.fabric == SpatialLinkKind::OpticalWdm
                && row.depth == Depth::Full
        })
        .ok_or("missing stress trace")?;
    let mut stress = Floorplan {
        fixed_w: 10.0,
        ..Default::default()
    };
    stress.config.ambient_c = 100.0;
    let probe = signoff(&rows[probe_index].activity, stress)?;
    if probe.verdict != Verdict::Runaway || probe.metrics.is_some() {
        return Err("thermal overdrive failed to trigger runaway".into());
    }
    Ok(Suite {
        rows,
        probe_index,
        stress,
        probe,
    })
}
