//! Real word streams at every cut. The FFT retains each layer's inputs
//! locally because rounded Q15 butterflies lose information. Other stages
//! are in-place permutations of the entire record.

use recant_workloads::fft::{Cq15, MAX_LEN, twiddle_q15};

use crate::config::{Config, SegmentBuilder, Topology};
use crate::kernels::{Plan, Run, chacha, fft, word16};
use crate::op::{
    Dir::{N, S},
    Op, Reg,
};
use crate::sched::{bennett, pad};

pub(crate) struct Stage {
    pub name: String,
    pub plan: Plan,
    pub optical: bool,
    /// In logical stream order. Each side has its own directed FIFO.
    pub ports: Vec<usize>,
}

pub(crate) struct Workload {
    pub name: &'static str,
    pub input: Vec<Vec<u32>>,
    pub stages: Vec<Stage>,
    pub reference: Vec<Vec<u32>>,
}

/// Electrical source and sink. Even the host boundaries are real GALS
/// launches. Each PE relays one stream between its north and south ports.
pub(crate) fn host(streams: &[Vec<u32>], source: bool) -> Stage {
    let topo = Topology {
        rows: 1,
        cols: streams.len(),
    };
    let mut config = Config::new(topo);
    let mut segment = SegmentBuilder::new(topo.pes());
    let mut inputs = Vec::new();
    let mut ports = Vec::new();
    let (from, to) = if source { (N, S) } else { (S, N) };
    for (pe, stream) in streams.iter().enumerate() {
        let r = Reg::r(1);
        let pair = [Op::Recv { d: r, dir: from }, Op::Send { s: r, dir: to }];
        segment.place_all(pe, 0, &pair.repeat(stream.len()));
        ports.push(topo.port(pe, S).unwrap());
        if source {
            inputs.push((pe, stream.clone()));
        }
    }
    config.segments.push(segment.finish(1));
    Stage {
        name: if source { "host input" } else { "host output" }.into(),
        plan: Plan { config, inputs },
        optical: false,
        ports,
    }
}

fn invert(mut run: Run) -> Result<(), String> {
    run.engine
        .run(run.engine.state().cycle, true)
        .map_err(|e| format!("{e:?}"))?;
    if run.engine.state() != &run.initial {
        return Err("monolithic inversion failed".into());
    }
    Ok(())
}

fn complex(z: Cq15) -> Vec<u32> {
    vec![word16(z.re), word16(z.im)]
}

/// Each of four PEs receives two complex operands, then emits the two
/// results over the same port numbers. Exchange both reals before either
/// imaginary component so depth-one FIFOs can drain across a permutation.
/// The inverse uses the opposite order at both ends of each cut.
fn fft_layer(len: usize) -> Stage {
    let topo = Topology { rows: 1, cols: 4 };
    let mut config = Config::new(topo);
    let mut segment = SegmentBuilder::new(topo.pes());
    let mut ports = vec![0; 8];
    let half = len / 2;
    for pe in 0..4 {
        let j = pe % half;
        let i = pe / half * len + j;
        ports[i] = topo.port(pe, N).unwrap();
        ports[i + half] = topo.port(pe, S).unwrap();
        let (re, im) = twiddle_q15(j * (MAX_LEN / len));
        for (r, w) in fft::W.into_iter().zip([re, -im]) {
            config.consts.push((pe, r, word16(w)));
        }
        for (r, w, parked) in fft::registers() {
            if parked {
                &mut config.consts
            } else {
                &mut config.live
            }
            .push((pe, r, w));
        }
        let [a, b] = [fft::slot(0), fft::slot(1)];
        let mut ops = Vec::new();
        for k in 0..2 {
            ops.push(Op::Recv { d: a[k], dir: N });
            ops.push(Op::Recv { d: b[k], dir: S });
        }
        ops.extend(fft::butterfly(a, b));
        for k in 0..2 {
            ops.push(Op::Send {
                s: fft::OUT[k],
                dir: N,
            });
            ops.push(Op::Send {
                s: fft::OUT[2 + k],
                dir: S,
            });
        }
        segment.place_all(pe, 0, &ops);
    }
    config.segments.push(segment.finish(1));
    Stage {
        name: format!("radix 2 length {len}"),
        plan: Plan {
            config,
            inputs: vec![],
        },
        optical: true,
        ports,
    }
}

pub(crate) fn fft8(x: [Cq15; 8]) -> Result<Workload, String> {
    let (out, run) = fft::run(&x).map_err(|e| format!("{e:?}"))?;
    invert(run)?;
    Ok(Workload {
        name: "fft8_q15",
        input: [0, 4, 2, 6, 1, 5, 3, 7].map(|i| complex(x[i])).into(),
        stages: [2, 4, 8].map(fft_layer).into(),
        reference: out.into_iter().map(complex).collect(),
    })
}

struct Block {
    name: String,
    optical: bool,
    ops: Vec<Op>,
}

fn words(
    name: &'static str,
    input: Vec<u32>,
    constants: &[(Reg, u32)],
    blocks: Vec<Block>,
) -> Result<Workload, String> {
    let plan = |body: &[Op]| {
        let mut config = Config::new(Topology { rows: 1, cols: 1 });
        config.consts = constants.iter().map(|&(r, v)| (0, r, v)).collect();
        let regs = (1..=input.len() as u8).map(Reg::r);
        let mut ops: Vec<_> = regs.clone().map(|d| Op::Recv { d, dir: N }).collect();
        ops.extend_from_slice(body);
        ops.extend(regs.map(|s| Op::Send { s, dir: N }));
        let mut segment = SegmentBuilder::new(1);
        segment.place_all(0, 0, &pad(&ops));
        config.segments.push(segment.finish(1));
        Plan {
            config,
            inputs: vec![],
        }
    };
    let body: Vec<_> = blocks.iter().flat_map(|b| b.ops.iter().copied()).collect();
    let mut uncut = plan(&body);
    uncut.inputs.push((0, input.clone()));
    let run = uncut.execute().map_err(|e| format!("{e:?}"))?;
    let reference = vec![run.engine.output(0).to_vec()];
    invert(run)?;
    let stages = blocks
        .into_iter()
        .map(|block| Stage {
            name: block.name,
            optical: block.optical,
            plan: plan(&block.ops),
            ports: vec![0],
        })
        .collect();
    Ok(Workload {
        name,
        input: vec![input],
        stages,
        reference,
    })
}

/// The four-tap fir.rc record preserves all samples alongside the sum.
pub(crate) fn fir() -> Result<Workload, String> {
    let weights = [1, 2, 3, 4].map(|w| (Reg::r(5 + w), u32::from(w)));
    let taps = weights
        .into_iter()
        .enumerate()
        .map(|(i, (b, _))| Block {
            name: format!("tap {i}"),
            optical: true,
            ops: vec![Op::Mac {
                d: Reg::r(1),
                a: Reg::r(2 + i as u8),
                b,
            }],
        })
        .collect();
    words("fir", vec![0, 1, 2, 3, 4], &weights, taps)
}

/// Four with_feistel.rc rounds. Compute the round function, XOR it into
/// the left word, uncompute all scratch registers, then swap halves.
pub(crate) fn feistel() -> Result<Workload, String> {
    let [l, r, t, odd, f, one, mul] = [1, 2, 3, 4, 5, 6, 7].map(Reg::r);
    let mut constants = vec![(one, 1), (mul, 0x9e37_79b9)];
    let mut rounds = Vec::new();
    for (i, key) in [0x0f1e_2d3c, 0x4b5a_6978, 0x8796_a5b4, 0xc3d2_e1f0]
        .into_iter()
        .enumerate()
    {
        let k = Reg::r(8 + i as u8);
        constants.push((k, key));
        let mut ops = bennett(
            &[
                Op::Xor { d: t, s: r },
                Op::Add { d: t, s: k },
                Op::Rotl { d: t, sh: 5 },
                Op::Andx {
                    d: odd,
                    a: t,
                    b: one,
                },
                Op::Mac { d: f, a: t, b: mul },
                Op::Mac { d: f, a: odd, b: k },
                Op::Add { d: f, s: t },
                Op::Add { d: f, s: t },
            ],
            &[Op::Xor { d: l, s: f }],
        );
        ops.push(Op::Swap { a: l, b: r });
        rounds.push(Block {
            name: format!("round {i}"),
            optical: false,
            ops,
        });
    }
    words(
        "arx_feistel",
        vec![0x0123_4567, 0x89ab_cdef],
        &constants,
        rounds,
    )
}

/// Two adjacent four-mode permutations amortize a conversion pair.
/// A single permutation after the nonlinear quarter round may not.
pub(crate) fn mixed() -> Result<Workload, String> {
    let permutation = |name: &str, a, b| Block {
        name: name.into(),
        optical: true,
        ops: vec![Op::Swap {
            a: Reg::r(a),
            b: Reg::r(b),
        }],
    };
    words(
        "linear_arx",
        vec![7, 3, 5, 11],
        &[],
        vec![
            permutation("bit permutation", 2, 3),
            permutation("linear substitution", 3, 4),
            Block {
                name: "ARX mix".into(),
                optical: false,
                ops: chacha::quarter_round_ops(),
            },
            permutation("output permutation", 2, 3),
        ],
    )
}
