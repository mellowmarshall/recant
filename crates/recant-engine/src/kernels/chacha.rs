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

use super::{KernelError, Plan, Run};
use crate::config::{Config, SegmentBuilder, Topology};
use crate::op::{Dir, Op, Reg};
use crate::sched::pad;
use recant_workloads::chacha20;

const WORDS: [Reg; 4] = [Reg::r(1), Reg::r(2), Reg::r(3), Reg::r(4)];
const COPY: [Reg; 4] = [Reg::r(5), Reg::r(6), Reg::r(7), Reg::r(8)];
const RELAY: Reg = Reg::r(9);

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
struct Ring {
    pes: [usize; 4],
    next: [Dir; 4],
    prev: [Dir; 4],
}

impl Ring {
    /// The ring of the 2 × 2 block with top-left PE (r, c): clockwise.
    fn at(topo: Topology, r: usize, c: usize) -> Ring {
        Ring {
            pes: [
                topo.pe(r, c),
                topo.pe(r, c + 1),
                topo.pe(r + 1, c + 1),
                topo.pe(r + 1, c),
            ],
            next: [Dir::E, Dir::S, Dir::W, Dir::N],
            prev: [Dir::S, Dir::W, Dir::N, Dir::E],
        }
    }
}

/// The 16 initial words of one block.
pub type BlockInput = ([u8; 32], u32, [u8; 12]);

/// Map up to four keystream blocks (key, counter, nonce), one per
/// quadrant, with the 10 double rounds and the final addition.
pub fn block_plan(blocks: &[BlockInput]) -> Result<Plan, KernelError> {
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
    for (bi, (key, counter, nonce)) in blocks.iter().enumerate() {
        let ring = Ring::at(topo, 2 * (bi / 2), 2 * (bi % 2));
        let state = chacha20::initial_state(key, *counter, nonce);
        let inner = (0..4)
            .find(|&i| topo.first_port(ring.pes[i]).is_none())
            .expect("inner corner");
        let relay_i = (inner + 3) % 4;
        let (relay, to_inner) = (ring.pes[relay_i], ring.next[relay_i]);
        let (relay_dir, relay_port) = topo.first_port(relay).expect("relay on the edge");
        let mut relay_words = Vec::new();
        for i in 0..4 {
            let (pe, next, prev) = (ring.pes[i], ring.next[i], ring.prev[i]);
            let column: Vec<u32> = (0..4).map(|k| state[4 * k + i]).collect();
            if i == inner {
                for (k, &w) in WORDS.iter().enumerate() {
                    load.place(
                        pe,
                        4 * k + 3,
                        Op::Recv {
                            d: w,
                            dir: to_inner.opposite(),
                        },
                    );
                    fin.place(
                        pe,
                        4 + 4 * k + 1,
                        Op::Send {
                            dir: to_inner.opposite(),
                            s: w,
                        },
                    );
                }
            } else {
                let (dir, port) = topo.first_port(pe).expect("edge PE");
                for (k, &w) in WORDS.iter().enumerate() {
                    load.place(pe, 4 * k, Op::Recv { d: w, dir });
                    fin.place(pe, 4 + 4 * k, Op::Send { dir, s: w });
                }
                if i == relay_i {
                    for k in 0..4 {
                        relay_words.push(column[k]);
                        relay_words.push(state[4 * k + inner]);
                    }
                } else {
                    inputs.push((port, column));
                }
            }
            if i == relay_i {
                for k in 0..4 {
                    load.place(
                        pe,
                        4 * k + 1,
                        Op::Recv {
                            d: RELAY,
                            dir: relay_dir,
                        },
                    );
                    load.place(
                        pe,
                        4 * k + 2,
                        Op::Send {
                            dir: to_inner,
                            s: RELAY,
                        },
                    );
                    fin.place(
                        pe,
                        4 + 4 * k + 2,
                        Op::Recv {
                            d: RELAY,
                            dir: to_inner,
                        },
                    );
                    fin.place(
                        pe,
                        4 + 4 * k + 3,
                        Op::Send {
                            dir: relay_dir,
                            s: RELAY,
                        },
                    );
                }
            }
            for k in 0..4 {
                load.place(
                    pe,
                    16 + k,
                    Op::Xor {
                        d: COPY[k],
                        s: WORDS[k],
                    },
                );
                fin.place(
                    pe,
                    k,
                    Op::Add {
                        d: WORDS[k],
                        s: COPY[k],
                    },
                );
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
    let mut config = Config::new(topo);
    config.segments = vec![load.finish(1), rounds.finish(10), fin.finish(1)];
    Ok(Plan { config, inputs })
}

/// The keystream words of each block of a finished run (state order).
pub fn block_words(run: &Run, blocks: usize) -> Vec<chacha20::State> {
    let topo = Topology::DEFAULT;
    (0..blocks)
        .map(|bi| {
            let ring = Ring::at(topo, 2 * (bi / 2), 2 * (bi % 2));
            let inner = (0..4)
                .find(|&i| topo.first_port(ring.pes[i]).is_none())
                .expect("inner");
            let relay_i = (inner + 3) % 4;
            let mut s = [0u32; 16];
            for i in 0..4 {
                if i == inner {
                    continue;
                }
                let (_, port) = topo.first_port(ring.pes[i]).expect("edge PE");
                let out = run.engine.output(port);
                for k in 0..4 {
                    if i == relay_i {
                        s[4 * k + i] = out[2 * k];
                        s[4 * k + inner] = out[2 * k + 1];
                    } else {
                        s[4 * k + i] = out[k];
                    }
                }
            }
            s
        })
        .collect()
}
