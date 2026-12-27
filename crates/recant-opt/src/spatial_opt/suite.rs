#![doc = "Canonical [I] UNCALIBRATED stage and burst models, in report order."]

use super::buffer::{Actor, Channel, size_buffers};
use super::{
    DataflowEdge, LinkCosts, Objective, SpatialDomain, SpatialLink, SpatialReport, SpatialRow,
    StageNode, TransferCost, optimize,
};

/// Illustrative per-word energy and batch delay. The four clocks differ,
/// so synchronous wire is unavailable across regions in this suite.
pub fn link_costs() -> LinkCosts {
    let price = |pj_per_word, latency_ps| TransferCost {
        pj_per_word,
        latency_ps,
    };
    LinkCosts {
        links: [
            price(0.125, 1.0),
            price(0.25, 5.0),
            price(0.5, 1.0),
            price(0.25, 2.0),
        ],
        eoe: price(1.25, 2.0),
    }
}

const PERIODS: [u32; 4] = [6, 4, 2, 1];

#[derive(Clone, Copy)]
enum Op {
    Linear,
    Arx,
    Control,
}

use Op::*;

struct Workload {
    name: &'static str,
    words: u32,
    stages: Vec<StageNode>,
    bursts: Vec<u32>,
    edges: Vec<DataflowEdge>,
}

/// Each operation count scales per-operation energy and serial delay.
/// Burst widths describe independent streaming opportunities, with a
/// logical FIFO on every dependency even inside a fused region.
fn pipeline(name: &'static str, words: u32, ops: &[(&str, Op, u32, u32)]) -> Workload {
    let mut stages = Vec::new();
    let mut bursts = Vec::new();
    for (id, &(label, op, count, burst)) in ops.iter().enumerate() {
        let (eligible, energy) = match op {
            Linear => (SpatialDomain::ALL.as_slice(), [3.0, 4.0, 5.0, 0.5]),
            Arx => (SpatialDomain::ELECTRICAL.as_slice(), [5.0, 3.0, 4.0, 0.0]),
            Control => (SpatialDomain::ELECTRICAL.as_slice(), [1.5, 2.5, 3.0, 0.0]),
        };
        stages.push(StageNode {
            id,
            name: label.into(),
            eligible_domains: eligible.to_vec(),
            stage_energy_pj: energy.map(|e| e * f64::from(count)),
            stage_latency_ps: PERIODS.map(|t| f64::from(t) * f64::from(count)),
            words_out: words,
        });
        bursts.push(burst);
    }
    let edges = (1..stages.len())
        .map(|dst| dependency(dst - 1, dst, words))
        .collect();
    Workload {
        name,
        words,
        stages,
        bursts,
        edges,
    }
}

fn dependency(src_stage: usize, dst_stage: usize, words_per_batch: u32) -> DataflowEdge {
    use SpatialLink::*;
    DataflowEdge {
        src_stage,
        dst_stage,
        words_per_batch,
        allowed_links: vec![HybridBond, SerDes, OpticalWdm],
    }
}

/// Representative operation groups from the three radix-two FFT layers,
/// four taps, four Feistel rounds, the permutation/ARX pipeline, eight
/// frames of causal convolution and one two-token transformer block.
/// Quantization, nonlinearities and control remain electrical.
fn cases() -> Vec<Workload> {
    let mut transformer = pipeline(
        "rev_transformer",
        8,
        &[
            ("RMS norm", Control, 8, 2),
            ("QKV", Linear, 96, 4),
            ("attention", Control, 32, 2),
            ("projection", Linear, 32, 4),
            ("coupling", Arx, 8, 1),
            ("FFN input", Linear, 24, 4),
            ("ReLU", Control, 6, 2),
            ("FFN output", Linear, 24, 4),
        ],
    );
    transformer.edges.push(dependency(0, 4, transformer.words));
    vec![
        pipeline(
            "fft8_q15",
            8,
            &[
                ("butterflies 1", Linear, 4, 4),
                ("round 1", Control, 8, 2),
                ("butterflies 2", Linear, 4, 4),
                ("round 2", Control, 8, 2),
                ("butterflies 3", Linear, 4, 4),
                ("round 3", Control, 8, 2),
            ],
        ),
        pipeline(
            "fir",
            4,
            &[
                ("tap 0", Linear, 1, 2),
                ("tap 1", Linear, 1, 1),
                ("tap 2", Linear, 1, 1),
                ("tap 3", Linear, 1, 1),
            ],
        ),
        pipeline(
            "arx_feistel",
            2,
            &[
                ("round 0", Arx, 18, 1),
                ("round 1", Arx, 18, 1),
                ("round 2", Arx, 18, 1),
                ("round 3", Arx, 18, 1),
            ],
        ),
        pipeline(
            "linear_arx",
            4,
            &[
                ("permutation", Linear, 1, 2),
                ("substitution", Linear, 1, 2),
                ("ARX mix", Arx, 12, 1),
                ("output permutation", Linear, 1, 2),
            ],
        ),
        pipeline(
            "baby_jev_tcn",
            8,
            &[
                ("causal 1", Linear, 168, 4),
                ("activation 1", Control, 32, 1),
                ("causal 2", Linear, 224, 4),
                ("activation 2", Control, 32, 2),
                ("causal 4", Linear, 192, 4),
                ("activation 4", Control, 32, 1),
                ("head", Linear, 20, 2),
            ],
        ),
        transformer,
    ]
}

/// Optimize each workload twice, then schedule its logical channels at
/// the selected domain periods. Any infeasible case aborts the report.
pub fn run_suite() -> Result<SpatialReport, &'static str> {
    let mut rows = Vec::new();
    for w in cases() {
        for objective in [Objective::MinEnergy, Objective::MinEdp] {
            let partition = optimize(&w.stages, &w.edges, &link_costs(), objective)?;
            let actors: Vec<_> = partition
                .domains
                .iter()
                .enumerate()
                .map(|(id, &d)| {
                    let burst = w.bursts[id];
                    Actor {
                        id,
                        produce: burst,
                        consume: burst,
                        period: PERIODS[d as usize],
                        firings: w.words / burst,
                    }
                })
                .collect();
            let channels: Vec<_> = w
                .edges
                .iter()
                .map(|e| Channel {
                    src_stage: e.src_stage,
                    dst_stage: e.dst_stage,
                    initial_words: 0,
                })
                .collect();
            rows.push(SpatialRow {
                workload: w.name.into(),
                objective,
                partition,
                buffers: size_buffers(&actors, &channels)?,
                names: w.stages.iter().map(|s| s.name.clone()).collect(),
                actors,
                channels,
            });
        }
    }
    Ok(SpatialReport { rows })
}
