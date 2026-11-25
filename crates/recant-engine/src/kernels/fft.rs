//! The scaled forward Q15 FFT (`recant_workloads::fft::fft_q15`) for
//! N = 2, 4, …, 64 on the 4 × 4 array, bit-exact, in one static segment.
//!
//! **Placement.** The controller streams the input in bit-reversed order;
//! point i (bit-reversed position) lives in PE i / m, resident slot i mod m
//! (registers r1–r8, one (re, im) pair per slot), m = max(N / 16, 1). The
//! data stays in the array for all log2(N) stages. Each butterfly runs on
//! one compute PE: the home of a if it is an edge PE, else the home of b if
//! it is one, else the edge neighbour of a's home in its row (5 → 4,
//! 6 → 7, 9 → 8, 10 → 11). The compute PE receives the twiddle (wr, wi)
//! from its first edge port, takes remote operands over the mesh (an
//! intermediate PE passes a word through its RELAY register), computes,
//! sends the old a, b, wr and wi out of its port (so no garbage stays),
//! and writes the results back to the home slots (`SWAP` if local, over
//! the mesh if remote). After the last stage every point leaves through
//! the port of its home or of the home's edge neighbour.
//!
//! **Butterfly.** With t = b·w the exact complex product of integers, each
//! output component is `sat16(floor((a·2^15 ± t + 2^15) / 2^16))`, as the
//! golden butterfly, computed in 32 bits with no high multiply through
//! floor((a·2^15 ± t + 2^15) / 2^16) = floor((a + floor((±t + 2^15) /
//! 2^15)) / 2). u = ±t + 2^15 + 2^31 is non-negative, so q = (u >> 15) +
//! a + 2^16 = floor((±t + 2^15) / 2^15) + a + 2^17 is positive; h = q >> 1
//! is the result plus 2^16, clamped to [2^15, 2^16 + 2^15 − 1] with two
//! unsigned compares and two `CSWAP`s; the copy is y = h − 2^16. This is
//! exact while |t| < 2^31 − 2^15, which holds for every Q15 twiddle (each
//! component at most 32767 in magnitude) and every b. The product t is
//! computed, the four components are each computed, copied and
//! uncomputed, then t is uncomputed (Bennett).
//!
//! **Schedule.** Every operation is placed at the earliest slot where its
//! PE is free and, for a move, the link latch is free from the `SEND` to
//! the `RECV` (a latch holds one word). Butterflies on one compute PE use
//! its working registers in turn; a point is fetched only after its
//! previous stage wrote it back. The latency-padded butterfly block keeps
//! its `NOP`s open to moves that touch other registers.

use std::collections::BTreeMap;

use super::fft_route::{End, In, OutWord, Table, edge_of, path};
use super::{KernelError, Plan, Run, word16};
use crate::config::{Config, SegmentBuilder, Topology};
use crate::op::{Op, Reg};
use crate::sched::{bennett, pad};
use recant_workloads::fft::{Cq15, MAX_LEN, twiddle_q15};

/// The twiddle registers (wr, wi).
pub const W: [Reg; 2] = [Reg::r(13), Reg::r(14)];
/// The results: top (re, im), then bottom (re, im).
pub const OUT: [Reg; 4] = [Reg::r(22), Reg::r(23), Reg::r(24), Reg::r(25)];
/// The remote operand registers: a (re, im), then b (re, im).
const REMOTE: [[Reg; 2]; 2] = [[Reg::r(9), Reg::r(10)], [Reg::r(11), Reg::r(12)]];
const TR: Reg = Reg::r(15);
const TI: Reg = Reg::r(16);
const U: Reg = Reg::r(17);
const Q: Reg = Reg::r(18);
const H: Reg = Reg::r(19);
const F1: Reg = Reg::r(20);
const F2: Reg = Reg::r(21);
const LOC: Reg = Reg::r(26);
const HIC: Reg = Reg::r(27);
const BK: Reg = Reg::r(28);
const K16: Reg = Reg::r(29);

/// The largest length the mapping takes (four resident points per PE).
pub const MAX_POINTS: usize = 64;

/// The registers of resident slot `s` (0..4): (re, im).
pub fn slot(s: usize) -> [Reg; 2] {
    let r = 1 + 2 * s as u8;
    [Reg::r(r), Reg::r(r + 1)]
}

/// The values the butterfly needs besides its operands and twiddle:
/// (register, value, parked).
pub fn registers() -> [(Reg, u32, bool); 4] {
    [
        (LOC, 32768, false),
        (HIC, 98303, false),
        (BK, 0x8000_8000, true),
        (K16, 65536, true),
    ]
}

/// One output component `a ± t` into `y`: compute, copy, uncompute.
fn component(a: Reg, t: Reg, plus: bool, y: Reg) -> Vec<Op> {
    let mut ops = if plus {
        vec![Op::Xor { d: U, s: t }, Op::Add { d: U, s: BK }]
    } else {
        vec![Op::Xor { d: U, s: BK }, Op::Sub { d: U, s: t }]
    };
    ops.extend([
        Op::Srlx { d: Q, a: U, sh: 15 },
        Op::Add { d: Q, s: a },
        Op::Add { d: Q, s: K16 },
        Op::Srlx { d: H, a: Q, sh: 1 },
        Op::Sltux {
            d: F1,
            a: H,
            b: LOC,
        },
        Op::Cswap {
            c: F1,
            a: H,
            b: LOC,
        },
        Op::Sltux {
            d: F2,
            a: HIC,
            b: H,
        },
        Op::Cswap {
            c: F2,
            a: H,
            b: HIC,
        },
    ]);
    bennett(&ops, &[Op::Xor { d: y, s: H }, Op::Sub { d: y, s: K16 }])
}

/// The butterfly on one PE: a in `a`, b in `b`, the twiddle in [`W`], the
/// results into [`OUT`] (zero before); latency-padded, and long enough
/// that every register it writes is valid at its end.
pub fn butterfly(a: [Reg; 2], b: [Reg; 2]) -> Vec<Op> {
    let [wr, wi] = W;
    let product = [
        Op::Mac {
            d: TR,
            a: b[0],
            b: wr,
        },
        Op::Mac {
            d: TI,
            a: b[0],
            b: wi,
        },
        Op::Msub {
            d: TR,
            a: b[1],
            b: wi,
        },
        Op::Mac {
            d: TI,
            a: b[1],
            b: wr,
        },
    ];
    let mut comps = component(a[0], TR, true, OUT[0]);
    comps.extend(component(a[1], TI, true, OUT[1]));
    comps.extend(component(a[0], TR, false, OUT[2]));
    comps.extend(component(a[1], TI, false, OUT[3]));
    let mut ops = bennett(&product, &comps);
    // a reader of the product registers, so `pad` waits for the last MSUB
    ops.push(Op::Swap { a: TR, b: TI });
    let mut out = pad(&ops);
    out.pop();
    out
}

/// The mapping of a length-`n` transform, without the data.
struct Schedule {
    config: Config,
    ins: Vec<Vec<(usize, In)>>,
    outs: Vec<Vec<OutWord>>,
}

/// The working state of the mapping.
struct Mapper {
    t: Table,
    m: usize,
    /// Per point: the first slot at which its home holds it.
    ready: Vec<usize>,
    /// Per PE: the first slot at which its working registers are free.
    work_free: Vec<usize>,
    compute: Vec<bool>,
}

impl Mapper {
    fn home(&self, i: usize) -> (usize, [Reg; 2]) {
        (i / self.m, slot(i % self.m))
    }

    fn load(&mut self, i: usize) {
        let (h, regs) = self.home(i);
        let e = edge_of(self.t.topo, h);
        let p = path(self.t.topo, e, h);
        let port = self.t.port(e).1;
        for (k, &r) in regs.iter().enumerate() {
            let (first, last) = self.t.route(&p, End::Port, End::Reg(r), 0, 0);
            self.t.ins[port].push((first, In::Data(i, k)));
            self.ready[i] = self.ready[i].max(last + 1);
        }
    }

    fn unload(&mut self, i: usize) {
        let (h, regs) = self.home(i);
        let e = edge_of(self.t.topo, h);
        let p = path(self.t.topo, h, e);
        let port = self.t.port(e).1;
        for (k, &r) in regs.iter().enumerate() {
            let (_, last) = self.t.route(&p, End::Reg(r), End::Port, self.ready[i], 0);
            self.t.outs[port].push((last, Some((i, k))));
        }
    }

    fn butterfly(&mut self, ia: usize, ib: usize, w: (i16, i16)) {
        let topo = self.t.topo;
        let points = [ia, ib].map(|i| (i, self.home(i)));
        let edge = |pe| topo.first_port(pe).is_some();
        let (pa, pb) = (points[0].1.0, points[1].1.0);
        let c = if edge(pa) {
            pa
        } else if edge(pb) {
            pb
        } else {
            edge_of(topo, pa)
        };
        self.compute[c] = true;
        let port = self.t.port(c).1;
        let mut lb = self.work_free[c];
        for (k, v) in [w.0, w.1].into_iter().enumerate() {
            let (s, _) = self.t.route(&[c], End::Port, End::Reg(W[k]), lb, lb);
            self.t.ins[port].push((s, In::Twiddle(word16(v))));
            lb = s + 1;
        }
        let mut regs = [points[0].1.1, points[1].1.1];
        for (idx, &(i, (home, home_regs))) in points.iter().enumerate() {
            if home == c {
                lb = lb.max(self.ready[i]);
                continue;
            }
            let p = path(topo, home, c);
            for k in 0..2 {
                let to = End::Reg(REMOTE[idx][k]);
                let (_, r) = self.t.route(
                    &p,
                    End::Reg(home_regs[k]),
                    to,
                    self.ready[i],
                    self.work_free[c],
                );
                lb = lb.max(r + 1);
            }
            regs[idx] = REMOTE[idx];
        }
        let ops = butterfly(regs[0], regs[1]);
        let t = (lb..)
            .find(|&t| (0..ops.len()).all(|j| ops[j] == Op::Nop || self.t.free(c, t + j)))
            .expect("a free block");
        for (j, &op) in ops.iter().enumerate().filter(|(_, op)| **op != Op::Nop) {
            self.t.put(c, t + j, op);
        }
        let end = t + ops.len();
        let mut sent = [[0; 2]; 2];
        let mut last = end;
        for (idx, r) in [(0, regs[0]), (1, regs[1]), (2, W)] {
            for k in 0..2 {
                let (_, s) = self.t.route(&[c], End::Reg(r[k]), End::Port, end, end);
                self.t.outs[port].push((s, None));
                if idx < 2 {
                    sent[idx][k] = s;
                }
                last = last.max(s);
            }
        }
        for (idx, &(i, (home, home_regs))) in points.iter().enumerate() {
            let mut ready = 0;
            for k in 0..2 {
                let res = OUT[2 * idx + k];
                if home == c {
                    let s = self.t.first_free(c, sent[idx][k] + 1);
                    self.t.put(
                        c,
                        s,
                        Op::Swap {
                            a: res,
                            b: home_regs[k],
                        },
                    );
                    last = last.max(s);
                    ready = ready.max(s + 1);
                } else {
                    let p = path(topo, c, home);
                    let (first, r) =
                        self.t
                            .route(&p, End::Reg(res), End::Reg(home_regs[k]), end, 0);
                    last = last.max(first);
                    ready = ready.max(r + 1);
                }
            }
            self.ready[i] = ready;
        }
        self.work_free[c] = last + 1;
    }
}

fn bit_reverse(i: usize, n: usize) -> usize {
    i.reverse_bits() >> (usize::BITS - n.trailing_zeros())
}

fn schedule(n: usize) -> Result<Schedule, KernelError> {
    if !n.is_power_of_two() || !(2..=MAX_POINTS).contains(&n) {
        return Err(KernelError::Map(format!(
            "need a power-of-two length in 2..={MAX_POINTS}, got {n}"
        )));
    }
    let topo = Topology::DEFAULT;
    let mut mp = Mapper {
        t: Table {
            topo,
            seg: SegmentBuilder::new(topo.pes()),
            busy: vec![Vec::new(); topo.pes()],
            latches: BTreeMap::new(),
            relays: vec![Vec::new(); topo.pes()],
            ins: vec![Vec::new(); topo.ports()],
            outs: vec![Vec::new(); topo.ports()],
        },
        m: (n / 16).max(1),
        ready: vec![0; n],
        work_free: vec![0; topo.pes()],
        compute: vec![false; topo.pes()],
    };
    for i in 0..n {
        mp.load(i);
    }
    let mut len = 2;
    while len <= n {
        let half = len / 2;
        for start in (0..n).step_by(len) {
            for j in 0..half {
                let (c, s) = twiddle_q15(j * (MAX_LEN / len));
                mp.butterfly(start + j, start + j + half, (c, -s));
            }
        }
        len *= 2;
    }
    for i in 0..n {
        mp.unload(i);
    }
    let mut config = Config::new(topo);
    for pe in (0..topo.pes()).filter(|&pe| mp.compute[pe]) {
        for (r, v, parked) in registers() {
            let list = if parked {
                &mut config.consts
            } else {
                &mut config.live
            };
            list.push((pe, r, v));
        }
    }
    config.segments.push(mp.t.seg.finish(1));
    let (mut ins, mut outs) = (mp.t.ins, mp.t.outs);
    ins.iter_mut().for_each(|v| v.sort_by_key(|w| w.0));
    outs.iter_mut().for_each(|v| v.sort_by_key(|w| w.0));
    Ok(Schedule { config, ins, outs })
}

/// Map the transform of `x` (length 2, 4, …, 64).
pub fn plan(x: &[Cq15]) -> Result<Plan, KernelError> {
    let n = x.len();
    let s = schedule(n)?;
    let inputs = s
        .ins
        .iter()
        .enumerate()
        .filter(|(_, w)| !w.is_empty())
        .map(|(port, words)| {
            let words = words
                .iter()
                .map(|&(_, w)| match w {
                    In::Twiddle(v) => v,
                    In::Data(i, k) => {
                        let z = x[bit_reverse(i, n)];
                        word16(if k == 0 { z.re } else { z.im })
                    }
                })
                .collect();
            (port, words)
        })
        .collect();
    Ok(Plan {
        config: s.config,
        inputs,
    })
}

/// X[k]/N of a finished length-`n` run.
pub fn outputs(run: &Run, n: usize) -> Vec<Cq15> {
    let s = schedule(n).expect("a mapped length");
    let mut out = vec![Cq15::default(); n];
    for (port, words) in s.outs.iter().enumerate() {
        let got = run.engine.output(port);
        for (idx, &(_, w)) in words.iter().enumerate() {
            if let Some((i, k)) = w {
                let v = got[idx] as i32 as i16;
                if k == 0 {
                    out[i].re = v;
                } else {
                    out[i].im = v;
                }
            }
        }
    }
    out
}

/// Map, run, and return X/N with the run.
pub fn run(x: &[Cq15]) -> Result<(Vec<Cq15>, Run), KernelError> {
    let run = plan(x)?.execute()?;
    Ok((outputs(&run, x.len()), run))
}
