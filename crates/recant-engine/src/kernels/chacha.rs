//! ChaCha20 (`recant_workloads::chacha20`): the quarter round on one PE,
//! and whole keystream blocks on 2 × 2 rings of PEs, one block per array
//! quadrant.
//!
//! PE i of a ring holds column i of the state (words i, 4+i, 8+i, 12+i) in
//! registers a, b, c, d. A column round is a quarter round on every PE. For
//! the diagonal round PE i needs b, c, d of columns i+1, i+2, i+3: the b
//! words move one PE back around the ring, the d words one PE forward and
//! the c words two PEs forward, over the mesh links; after the round they
//! move back. The quarter round is in place (`ADD`, `XOR`, `ROTL`: each
//! undoes exactly), so the rounds leave no garbage; the final addition
//! needs a copy of the initial state, which stays in the PE. The ring PE
//! without an edge port (the quadrant's inner corner) receives and sends
//! its words through a ring neighbour that has one (the relay).
//!
//! [`block_plan`] sends the keystream words out; `chacha_xor` (the
//! [`encrypt_plan`] of Baseline A's workload) XORs the data into them in
//! the PEs first.

use super::{KernelError, Plan, Run, chacha_xor};
use crate::config::{Config, SegmentBuilder, Topology};
use crate::op::{Dir, Op, Reg};
use crate::sched::pad;
use recant_workloads::chacha20;

/// The registers of a PE's column, words a, b, c, d.
pub(super) const WORDS: [Reg; 4] = [Reg::r(1), Reg::r(2), Reg::r(3), Reg::r(4)];
const COPY: [Reg; 4] = [Reg::r(5), Reg::r(6), Reg::r(7), Reg::r(8)];
/// The relay's register for the inner PE's words.
pub(super) const RELAY: Reg = Reg::r(9);

/// The quarter round on registers a, b, c, d (RFC 8439 §2.1).
pub fn quarter_round_ops() -> Vec<Op> {
    let [a, b, c, d] = WORDS;
    let mut ops = Vec::new();
    for (x, y, z, k) in [(a, b, d, 16), (c, d, b, 12), (a, b, d, 8), (c, d, b, 7)] {
        ops.extend([
            Op::Add { d: x, s: y },
            Op::Xor { d: z, s: x },
            Op::Rotl { d: z, sh: k },
        ]);
    }
    pad(&ops)
}

/// The quarter round on one edge PE: four words in, four out.
pub fn quarter_round_plan(words: [u32; 4]) -> Plan {
    let topo = Topology::DEFAULT;
    let (dir, port) = topo.first_port(0).expect("PE 0 is on the edge");
    let mut seg = SegmentBuilder::new(topo.pes());
    let mut ops: Vec<Op> = WORDS.iter().map(|&d| Op::Recv { d, dir }).collect();
    ops.extend(quarter_round_ops());
    ops.extend(WORDS.iter().map(|&s| Op::Send { dir, s }));
    seg.place_all(0, 0, &pad(&ops));
    let mut config = Config::new(topo);
    config.segments.push(seg.finish(1));
    Plan {
        config,
        inputs: vec![(port, words.to_vec())],
    }
}

/// One ring: its PEs in ring order with the direction to the next and to
/// the previous PE.
pub(super) struct Ring {
    pub(super) pes: [usize; 4],
    next: [Dir; 4],
    prev: [Dir; 4],
}

/// The ring of block `bi` (its quadrant), with the ring index of the PE
/// without an edge port (the inner corner) and of its relay, the ring PE
/// before it.
pub(super) struct Quad {
    pub(super) ring: Ring,
    pub(super) inner: usize,
    pub(super) relay_i: usize,
}

impl Quad {
    /// The ring of the 2 × 2 block of quadrant `bi`: clockwise.
    pub(super) fn at(topo: Topology, bi: usize) -> Quad {
        let (r, c) = (2 * (bi / 2), 2 * (bi % 2));
        let ring = Ring {
            pes: [
                topo.pe(r, c),
                topo.pe(r, c + 1),
                topo.pe(r + 1, c + 1),
                topo.pe(r + 1, c),
            ],
            next: [Dir::E, Dir::S, Dir::W, Dir::N],
            prev: [Dir::S, Dir::W, Dir::N, Dir::E],
        };
        let inner = (0..4)
            .find(|&i| topo.first_port(ring.pes[i]).is_none())
            .expect("inner corner");
        Quad {
            ring,
            inner,
            relay_i: (inner + 3) % 4,
        }
    }

    /// The relay PE.
    pub(super) fn relay(&self) -> usize {
        self.ring.pes[self.relay_i]
    }

    /// The direction from the relay to the inner PE.
    pub(super) fn to_inner(&self) -> Dir {
        self.ring.next[self.relay_i]
    }
}

/// The 16 initial words of one block.
pub type BlockInput = ([u8; 32], u32, [u8; 12]);

/// Places the unloading of one block after the final addition (from slot
/// 4 on) and adds its input words: (block, quadrant, segment, inputs).
pub(super) type Unload<'a> =
    dyn FnMut(usize, &Quad, &mut SegmentBuilder, &mut Vec<(usize, Vec<u32>)>) + 'a;

/// Map up to four keystream blocks (key, counter, nonce), one per
/// quadrant, with the 10 double rounds and the final addition.
pub fn block_plan(blocks: &[BlockInput]) -> Result<Plan, KernelError> {
    ring_plan(blocks, &mut |_, quad, fin, _| {
        let topo = Topology::DEFAULT;
        let back = quad.to_inner().opposite();
        let (relay_dir, _) = topo.first_port(quad.relay()).expect("relay on the edge");
        for (i, &pe) in quad.ring.pes.iter().enumerate() {
            for (k, &w) in WORDS.iter().enumerate() {
                if i == quad.inner {
                    fin.place(pe, 4 + 4 * k + 1, Op::Send { dir: back, s: w });
                } else {
                    let (dir, _) = topo.first_port(pe).expect("edge PE");
                    fin.place(pe, 4 + 4 * k, Op::Send { dir, s: w });
                }
            }
        }
        for k in 0..4 {
            let relay = quad.relay();
            fin.place(
                relay,
                4 + 4 * k + 2,
                Op::Recv {
                    d: RELAY,
                    dir: quad.to_inner(),
                },
            );
            fin.place(
                relay,
                4 + 4 * k + 3,
                Op::Send {
                    dir: relay_dir,
                    s: RELAY,
                },
            );
        }
    })
}

/// The load, the double rounds and the final addition of up to four
/// blocks; `unload` places the rest of the final segment.
pub(super) fn ring_plan(blocks: &[BlockInput], unload: &mut Unload) -> Result<Plan, KernelError> {
    let topo = Topology::DEFAULT;
    if blocks.is_empty() || blocks.len() > 4 {
        return Err(KernelError::Map("1..=4 blocks".into()));
    }
    let n = topo.pes();
    let (mut load, mut rounds, mut fin) = (
        SegmentBuilder::new(n),
        SegmentBuilder::new(n),
        SegmentBuilder::new(n),
    );
    let mut inputs = Vec::new();
    let qr = quarter_round_ops();
    let q = qr.len();
    let quads: Vec<Quad> = (0..blocks.len()).map(|bi| Quad::at(topo, bi)).collect();
    for ((key, counter, nonce), quad) in blocks.iter().zip(&quads) {
        let (ring, inner, relay_i) = (&quad.ring, quad.inner, quad.relay_i);
        let state = chacha20::initial_state(key, *counter, nonce);
        let to_inner = quad.to_inner();
        let (relay_dir, relay_port) = topo.first_port(quad.relay()).expect("relay on the edge");
        let mut relay_words = Vec::new();
        for i in 0..4 {
            let (pe, next, prev) = (ring.pes[i], ring.next[i], ring.prev[i]);
            let column: Vec<u32> = (0..4).map(|k| state[4 * k + i]).collect();
            if i == inner {
                for (k, &w) in WORDS.iter().enumerate() {
                    let dir = to_inner.opposite();
                    load.place(pe, 4 * k + 3, Op::Recv { d: w, dir });
                }
            } else {
                let (dir, port) = topo.first_port(pe).expect("edge PE");
                for (k, &w) in WORDS.iter().enumerate() {
                    load.place(pe, 4 * k, Op::Recv { d: w, dir });
                }
                if i == relay_i {
                    for k in 0..4 {
                        relay_words.extend([column[k], state[4 * k + inner]]);
                    }
                } else {
                    inputs.push((port, column));
                }
            }
            if i == relay_i {
                for k in 0..4 {
                    let dir = relay_dir;
                    load.place(pe, 4 * k + 1, Op::Recv { d: RELAY, dir });
                    load.place(
                        pe,
                        4 * k + 2,
                        Op::Send {
                            dir: to_inner,
                            s: RELAY,
                        },
                    );
                }
            }
            for (k, (&w, &c)) in WORDS.iter().zip(&COPY).enumerate() {
                load.place(pe, 16 + k, Op::Xor { d: c, s: w });
                fin.place(pe, k, Op::Add { d: w, s: c });
            }
            let [_, b, c, d] = WORDS;
            let shuffle = |there: Dir, back: Dir| {
                [
                    Op::Send { dir: there, s: b },
                    Op::Recv { d: b, dir: back },
                    Op::Send { dir: back, s: d },
                    Op::Recv { d, dir: there },
                    Op::Send { dir: next, s: c },
                    Op::Recv { d: c, dir: prev },
                    Op::Send { dir: next, s: c },
                    Op::Recv { d: c, dir: prev },
                ]
            };
            rounds.place_all(pe, 0, &qr);
            rounds.place_all(pe, q, &shuffle(prev, next));
            rounds.place_all(pe, q + 8, &qr);
            rounds.place_all(pe, 2 * q + 8, &shuffle(next, prev));
        }
        inputs.push((relay_port, relay_words));
    }
    for (bi, quad) in quads.iter().enumerate() {
        unload(bi, quad, &mut fin, &mut inputs);
    }
    let mut config = Config::new(topo);
    config.segments = vec![load.finish(1), rounds.finish(10), fin.finish(1)];
    Ok(Plan { config, inputs })
}

/// The most data [`encrypt_plan`] maps: four blocks.
pub const MAX_DATA: usize = 256;

/// Map the encryption of `data` (1 to [`MAX_DATA`] bytes) from block
/// `counter` on, one block per quadrant, as `chacha20::encrypt`: after the
/// final addition each port PE XORs a data word into each keystream word
/// that has one and returns the data word (`chacha_xor`).
pub fn encrypt_plan(
    key: &[u8; 32],
    counter: u32,
    nonce: &[u8; 12],
    data: &[u8],
) -> Result<Plan, KernelError> {
    if data.is_empty() || data.len() > MAX_DATA {
        return Err(KernelError::Map(format!("need 1..={MAX_DATA} bytes")));
    }
    let blocks: Vec<BlockInput> = (0..data.len().div_ceil(64))
        .map(|j| (*key, counter.wrapping_add(j as u32), *nonce))
        .collect();
    ring_plan(&blocks, &mut |bi, quad, fin, inputs| {
        chacha_xor::unload(data, bi, quad, fin, inputs);
    })
}

/// The `len` output bytes of a finished [`encrypt_plan`] run.
pub fn ciphertext(run: &Run, len: usize) -> Vec<u8> {
    (0..len.div_ceil(64))
        .flat_map(|bi| chacha_xor::read(run, len, bi))
        .flat_map(u32::to_le_bytes)
        .take(len)
        .collect()
}

/// Map, run, and return the output bytes with the run.
pub fn encrypt(
    key: &[u8; 32],
    counter: u32,
    nonce: &[u8; 12],
    data: &[u8],
) -> Result<(Vec<u8>, Run), KernelError> {
    let run = encrypt_plan(key, counter, nonce, data)?.execute()?;
    Ok((ciphertext(&run, data.len()), run))
}

/// The keystream words of each block of a finished run (state order).
pub fn block_words(run: &Run, blocks: usize) -> Vec<chacha20::State> {
    let topo = Topology::DEFAULT;
    (0..blocks)
        .map(|bi| {
            let quad = Quad::at(topo, bi);
            let mut s = [0u32; 16];
            for i in (0..4).filter(|&i| i != quad.inner) {
                let (_, port) = topo.first_port(quad.ring.pes[i]).expect("edge PE");
                let out = run.engine.output(port);
                for k in 0..4 {
                    if i == quad.relay_i {
                        s[4 * k + i] = out[2 * k];
                        s[4 * k + quad.inner] = out[2 * k + 1];
                    } else {
                        s[4 * k + i] = out[k];
                    }
                }
            }
            s
        })
        .collect()
}
