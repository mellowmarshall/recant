//! Elementwise work on the array, one output per PE (#48): up to 16
//! [`Lane`]s on the 4 × 4 array, lane e on PE e (row-major). A lane is a
//! PE program over its own taps (the window of a pool, the two inputs of
//! a residual `Add`) whose result is a sign-extended int8 word in OUT.
//!
//! **Load.** Row i's taps enter at its west port and shift east: the
//! words of each tap index go in descending column order, so word s
//! reaches column j in iteration s + j (two slots: `RECV` from the west,
//! then `SEND` east, through OUT, which is 0 until the program writes
//! it); the PE it is for receives it into its tap register instead.
//! Only the row's real lanes take part, and a lane receives exactly its
//! own taps: a partial tile or a short window streams no padding.
//!
//! **Program.** Each PE then runs its lane's operations (latency-padded;
//! every temporary back to 0 by its Bennett uncompute); when they use a
//! multiplier, PE p starts p slots late, as [`super::gemm`]'s
//! requantizers do, so the multipliers take turns. Then the results
//! shift west to the west ports: row i's port returns its lanes' results
//! in column order after its taps went in. The taps stay in their
//! registers ([`KEPT`]): they are what makes the run reversible.

use super::requant::OUT;
use super::{KernelError, Plan, Run};
use crate::config::{Config, SegmentBuilder, Topology};
use crate::op::{Class, Dir, Op, Reg};
use crate::sched::pad;

/// The tap registers in tap order: none of them is a register of the
/// requantizers ([`super::requant_ort`]) or of [`super::pool`]'s maximum;
/// [`super::qadd`] reads taps 0 and 1 and keeps its own words in the rest.
pub const TAPS: [Reg; 10] = [
    Reg::r(2),
    Reg::r(3),
    Reg::r(13),
    Reg::r(14),
    Reg::r(6),
    Reg::r(7),
    Reg::r(15),
    Reg::r(16),
    Reg::r(27),
    Reg::r(28),
];

/// The registers a lane may leave set after its run besides its taps:
/// ACC (a pool's window sum) and R (a requantizer's unclamped result).
pub const KEPT: [Reg; 2] = [super::requant::ACC, super::requant::R];

/// One output's work on one PE.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Lane {
    /// The tap words, in [`TAPS`] order.
    pub taps: Vec<u32>,
    /// The operations, not latency-padded: taps in, OUT the result.
    pub ops: Vec<Op>,
    /// The constants (parked) and live initial values: (register, value,
    /// parked).
    pub registers: Vec<(Reg, u32, bool)>,
}

/// The real lanes of row `i` of a tile of `n` lanes.
fn row_lanes(i: usize, n: usize) -> usize {
    let cols = Topology::DEFAULT.cols;
    n.saturating_sub(i * cols).min(cols)
}

/// Map up to 16 lanes (module docs).
pub fn plan(lanes: &[Lane]) -> Result<Plan, KernelError> {
    let topo = Topology::DEFAULT;
    let bad = lanes
        .iter()
        .any(|l| l.taps.is_empty() || l.taps.len() > TAPS.len());
    if lanes.is_empty() || lanes.len() > topo.pes() || bad {
        return Err(KernelError::Map(format!(
            "need 1 to {} lanes of 1 to {} taps",
            topo.pes(),
            TAPS.len()
        )));
    }
    let mut cfg = Config::new(topo);
    let mut seg = SegmentBuilder::new(topo.pes());
    let mut inputs = Vec::new();
    for i in 0..topo.rows {
        let cols = row_lanes(i, lanes.len());
        let lane = |j: usize| &lanes[i * topo.cols + j];
        let most = (0..cols).map(|j| lane(j).taps.len()).max().unwrap_or(0);
        // (column, tap) of each word, in stream order
        let words: Vec<(usize, usize)> = (0..most)
            .flat_map(|t| (0..cols).rev().map(move |j| (j, t)))
            .filter(|&(j, t)| t < lane(j).taps.len())
            .collect();
        for (s, &(d, t)) in words.iter().enumerate() {
            for j in 0..=d {
                let (pe, it) = (topo.pe(i, j), 2 * (s + j));
                if j == d {
                    seg.place(
                        pe,
                        it,
                        Op::Recv {
                            d: TAPS[t],
                            dir: Dir::W,
                        },
                    );
                } else {
                    seg.place(
                        pe,
                        it,
                        Op::Recv {
                            d: OUT,
                            dir: Dir::W,
                        },
                    );
                    seg.place(
                        pe,
                        it + 1,
                        Op::Send {
                            dir: Dir::E,
                            s: OUT,
                        },
                    );
                }
            }
        }
        if cols > 0 {
            let port = topo.port(topo.pe(i, 0), Dir::W).expect("west edge");
            inputs.push((port, words.iter().map(|&(j, t)| lane(j).taps[t]).collect()));
        }
    }
    let start = seg.len();
    let send = Op::Send {
        dir: Dir::W,
        s: OUT,
    };
    let mul = |o: &Op| matches!(o.class(), Class::Mul | Class::MulHigh);
    let stagger = usize::from(lanes.iter().any(|l| l.ops.iter().any(mul)));
    let mut end = start;
    for (pe, l) in lanes.iter().enumerate() {
        // padded with the first result move, so OUT is valid when it goes
        let mut ops = pad(&[&l.ops[..], &[send]].concat());
        ops.pop();
        let at = start + stagger * pe;
        end = end.max(at + ops.len());
        seg.place_all(pe, at, &ops);
        for &(reg, v, parked) in &l.registers {
            match parked {
                true => cfg.consts.push((pe, reg, v)),
                false => cfg.live.push((pe, reg, v)),
            }
        }
    }
    for i in 0..topo.rows {
        let cols = row_lanes(i, lanes.len());
        for r in 0..cols {
            for j in 0..cols - r {
                seg.place(topo.pe(i, j), end + 2 * r, send);
                if j + 1 < cols - r {
                    let recv = Op::Recv {
                        d: OUT,
                        dir: Dir::E,
                    };
                    seg.place(topo.pe(i, j), end + 2 * r + 1, recv);
                }
            }
        }
    }
    cfg.segments = vec![seg.finish(1)];
    Ok(Plan {
        config: cfg,
        inputs,
    })
}

/// The `n` lanes' results (sign-extended int8) of a finished run.
pub fn outputs(run: &Run, n: usize) -> Vec<i32> {
    let topo = Topology::DEFAULT;
    let mut out = Vec::with_capacity(n);
    for i in 0..topo.rows {
        let cols = row_lanes(i, n);
        if cols > 0 {
            let port = topo.port(topo.pe(i, 0), Dir::W).expect("west edge");
            let words = run.engine.output(port);
            out.extend(words[words.len() - cols..].iter().map(|&w| w as i32));
        }
    }
    out
}

/// Map and run `lanes`; their results with the run.
pub fn run(lanes: &[Lane]) -> Result<(Vec<i32>, Run), KernelError> {
    let run = plan(lanes)?.execute()?;
    Ok((outputs(&run, lanes.len()), run))
}
