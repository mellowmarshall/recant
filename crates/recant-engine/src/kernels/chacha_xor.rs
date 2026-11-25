//! The data XOR of the ChaCha20 encryption (`chacha::encrypt_plan`), after
//! the final addition of each block.
//!
//! Word s of block j carries data bytes 64j + 4s .. 64j + 4s + 4 (little
//! endian, the last word of short data zero-padded), if there are any.
//! For such a word its port PE runs `RECV P; XOR W,P; SEND W; SEND P`: the
//! data word comes in, the output word leaves and the data word goes back
//! across the boundary, so it stays nowhere in the array. The relay does
//! the same for the inner PE's words after receiving them. A keystream
//! word with no data leaves as in `chacha::block_plan`. Word k of every PE
//! takes the 9 slots from 4 + 9k on.

use super::Run;
use super::chacha::{Quad, RELAY, WORDS};
use crate::config::{SegmentBuilder, Topology};
use crate::op::{Op, Reg};

/// The data word's register.
const P: Reg = Reg::r(10);
/// Slots per word.
const STRIDE: usize = 9;

/// The data word of state word `s` of block `bi`, if it has one.
fn data_word(data: &[u8], bi: usize, s: usize) -> Option<u32> {
    let at = 64 * bi + 4 * s;
    let bytes = data.get(at..(at + 4).min(data.len()))?;
    if bytes.is_empty() {
        return None;
    }
    let mut w = [0u8; 4];
    w[..bytes.len()].copy_from_slice(bytes);
    Some(u32::from_le_bytes(w))
}

/// Place the XOR and unloading of block `bi` (from slot 4 on) and add
/// its data words to the port inputs.
pub(super) fn unload(
    data: &[u8],
    bi: usize,
    quad: &Quad,
    fin: &mut SegmentBuilder,
    inputs: &mut Vec<(usize, Vec<u32>)>,
) {
    let topo = Topology::DEFAULT;
    let to_inner = quad.to_inner();
    for (i, &pe) in quad.ring.pes.iter().enumerate() {
        if i == quad.inner {
            for (k, &w) in WORDS.iter().enumerate() {
                let dir = to_inner.opposite();
                fin.place(pe, 4 + STRIDE * k + 1, Op::Send { dir, s: w });
            }
            continue;
        }
        let (dir, port) = topo.first_port(pe).expect("edge PE");
        let mut words = Vec::new();
        // the word in `w` of state word `s`, from slot `at` on
        let mut xor_out = |fin: &mut SegmentBuilder, at: usize, w: Reg, s: usize| {
            if let Some(x) = data_word(data, bi, s) {
                fin.place_all(
                    pe,
                    at,
                    &[
                        Op::Recv { d: P, dir },
                        Op::Xor { d: w, s: P },
                        Op::Send { dir, s: w },
                        Op::Send { dir, s: P },
                    ],
                );
                words.push(x);
            } else {
                fin.place(pe, at + 2, Op::Send { dir, s: w });
            }
        };
        for (k, &w) in WORDS.iter().enumerate() {
            let at = 4 + STRIDE * k;
            xor_out(fin, at, w, 4 * k + i);
            if i == quad.relay_i {
                fin.place(
                    pe,
                    at + 4,
                    Op::Recv {
                        d: RELAY,
                        dir: to_inner,
                    },
                );
                xor_out(fin, at + 5, RELAY, 4 * k + quad.inner);
            }
        }
        if !words.is_empty() {
            inputs.push((port, words));
        }
    }
}

/// The 16 output words of block `bi` of a run over `len` bytes, in state
/// order: data XOR keystream, or keystream where there is no data.
pub(super) fn read(run: &Run, len: usize, bi: usize) -> [u32; 16] {
    let topo = Topology::DEFAULT;
    let quad = Quad::at(topo, bi);
    let has = |s: usize| 64 * bi + 4 * s < len;
    let mut out = [0u32; 16];
    for i in (0..4).filter(|&i| i != quad.inner) {
        let (_, port) = topo.first_port(quad.ring.pes[i]).expect("edge PE");
        let mut words = run.engine.output(port).iter().copied();
        let mut next = |s: usize| {
            out[s] = words.next().expect("output word");
            if has(s) {
                words.next().expect("returned data word");
            }
        };
        for k in 0..4 {
            next(4 * k + i);
            if i == quad.relay_i {
                next(4 * k + quad.inner);
            }
        }
    }
    out
}
