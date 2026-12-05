//! The kernels of issue #37, Recant programs lowered to R-MIR and run by
//! its interpreter: a 4-bit add update ([`ADDER`], `kernels/adder4.rc`),
//! a radix-2 FFT butterfly with W⁰ = 1 on 4-bit Q3 words ([`BUTTERFLY`],
//! `kernels/butterfly4.rc`) and the complex one with W₄¹ = −j
//! ([`BUTTERFLY_J`], `kernels/butterfly4_j.rc`), each with the vectors of
//! its SPICE runs, the inputs of its Boolean check, its deck size and its
//! conditions; and the one-gate kernels placed in post-layout: AND (issue
//! #1013, [`AND4`], `kernels/and4.rc`), XOR and mux (issue #1055,
//! [`XOR4`], [`MUX4`]: `kernels/xor4.rc`, `kernels/mux4.rc`); and the
//! two-level Toffoli (issue #1083, [`TOFFOLI4`], `kernels/toffoli4.rc`);
//! and the kernels whose bit rows share signals (issue #1086): the
//! broadcast-select mux ([`BCAST_MUX4`], `kernels/bcast_mux4.rc`) and the
//! rotated Toffoli ([`ROT_TOFFOLI4`], `kernels/rot_toffoli4.rc`); and the
//! adders placed whole (issue #1089): the 2-bit add update ([`ADDER2`],
//! `kernels/adder2.rc`) and [`ADDER`] over [`adder4_placed`].

use recant_mir::interp::run;
use recant_mir::ir::{Dir, Module};
use recant_mir::lower::lower;
use recant_mir::wf::{self, Checked};
use recant_spice::lal2_prefix_report::CONDS;
use recant_spice::vdd_flavor::Cond;

/// A kernel: its program, the netlist width, its ancillas and inputs.
#[derive(Debug, Clone, Copy)]
pub struct Kernel {
    /// The name.
    pub name: &'static str,
    /// The Recant source.
    pub source: &'static str,
    /// The netlist's word width, bits.
    pub width: usize,
    /// The variables that start at 0 (constant bits in the netlist).
    pub zero: &'static [&'static str],
    /// The input vectors of the SPICE runs: one word per store variable
    /// (an ancilla's 0).
    pub vectors: fn() -> Vec<Vec<u32>>,
    /// Every input of the Boolean check against the interpreter (a
    /// superset of `vectors`).
    pub every: fn() -> Vec<Vec<u32>>,
    /// Vectors per SPICE deck, so a run stays near 5 minutes.
    pub deck: usize,
    /// The conditions of the SPICE runs.
    pub conds: &'static [Cond],
}

/// Every `(a, b)` of 4 bits.
fn every_pair() -> Vec<Vec<u32>> {
    (0..256).map(|x| vec![x & 15, x >> 4]).collect()
}

/// The Q3 values of the butterfly's sample: both ends of the range, 0 and
/// ±1, and the values next to the ends.
pub const Q3_SAMPLE: [i32; 8] = [-8, -7, -2, -1, 0, 1, 6, 7];

/// A Q3 value as a 4-bit word.
fn w4(x: i32) -> u32 {
    (x & 15) as u32
}

/// Every `(a, b, 0)` of 4 bits.
fn every_triple() -> Vec<Vec<u32>> {
    (0..256).map(|x| vec![x & 15, x >> 4, 0]).collect()
}

/// 4096 inputs `(ar, ai, br, bi, 0, 0)` of 4 bits in which each part
/// sees every pair: `(ar, bi)` all 256 (16 times), and with
/// `br = ar + bi + ai`, `(ai, br)` all 256 too; then the SPICE sample.
fn every_complex() -> Vec<Vec<u32>> {
    let mut v: Vec<Vec<u32>> = (0..1 << 12)
        .map(|x: u32| {
            let (ar, bi, ai) = (x & 15, x >> 4 & 15, x >> 8);
            vec![ar, ai, (ar + bi + ai) & 15, bi, 0, 0]
        })
        .collect();
    v.extend(q3_complex());
    v
}

/// The complex butterfly's sample, 32 vectors: `ar` over all of
/// [`Q3_SAMPLE`], `bi` over its corners −8, −1, 0 and 7, and the
/// imaginary parts mirrored (`ai`, `br` the values at the other end of
/// [`Q3_SAMPLE`]), so both parts see −8 and 7 against −8 and 7.
fn q3_complex() -> Vec<Vec<u32>> {
    let s = |i: usize| w4(Q3_SAMPLE[i]);
    let mut v = Vec::new();
    for y in [0, 3, 4, 7] {
        for x in 0..8 {
            v.push(vec![s(x), s(7 - x), s(7 - y), s(y), 0, 0]);
        }
    }
    v
}

/// Every pair of [`Q3_SAMPLE`] as 4-bit words, with the ancilla `d` = 0.
fn q3_pairs() -> Vec<Vec<u32>> {
    let mut v = Vec::new();
    for a in Q3_SAMPLE {
        for b in Q3_SAMPLE {
            v.push(vec![w4(a), w4(b), 0]);
        }
    }
    v
}

/// The adder: `b += a` at 4 bits, every input pair.
pub const ADDER: Kernel = Kernel {
    name: "adder4",
    source: include_str!("../kernels/adder4.rc"),
    width: 4,
    zero: &[],
    vectors: every_pair,
    every: every_pair,
    deck: 32,
    conds: &[CONDS[0], CONDS[1]],
};

/// Every `(a, b)` of 2 bits.
fn every_pair2() -> Vec<Vec<u32>> {
    (0..16).map(|x| vec![x & 3, x >> 2]).collect()
}

/// The 2-bit adder: `b += a` at 2 bits, every input pair; placed whole,
/// its forward sum and Bennett reverse, by `recant-layout`'s slice 9
/// (#39, #1089), from `kernels/adder2.chain`.
pub const ADDER2: Kernel = Kernel {
    name: "adder2",
    source: include_str!("../kernels/adder2.rc"),
    width: 2,
    zero: &[],
    vectors: every_pair2,
    every: every_pair2,
    deck: 16,
    conds: &[CONDS[0]],
};

/// The 4 vectors of the 4-bit adder placed whole (#1089): a carry
/// through every bit (`15 + 1`), the first run line's `3 + 5`, no carry
/// (`5 + 10`), and `0 + 0`.
pub fn adder4_placed() -> Vec<Vec<u32>> {
    vec![vec![15, 1], vec![3, 5], vec![5, 10], vec![0, 0]]
}

/// The butterfly: `(a, b, 0) → (a + b, b, a − b)` at 4 bits, the pairs of
/// [`Q3_SAMPLE`].
pub const BUTTERFLY: Kernel = Kernel {
    name: "butterfly4",
    source: include_str!("../kernels/butterfly4.rc"),
    width: 4,
    zero: &["d"],
    vectors: q3_pairs,
    every: every_triple,
    deck: 16,
    conds: &[CONDS[0]],
};

#[doc = "The four Q3 input vectors for the placed butterfly."]
pub fn butterfly4_placed() -> Vec<Vec<u32>> {
    [(-8, -8), (-8, 7), (7, -8), (3, 2)]
        .map(|(a, b)| vec![w4(a), w4(b), 0])
        .into()
}

/// The complex butterfly with W₄¹ = −j: `(a, b) → (a − j b, a + j b)` on
/// complex 4-bit Q3 words, the 32 vectors of [`q3_complex`].
pub const BUTTERFLY_J: Kernel = Kernel {
    name: "butterfly4_j",
    source: include_str!("../kernels/butterfly4_j.rc"),
    width: 4,
    zero: &["dr", "di"],
    vectors: q3_complex,
    every: every_complex,
    deck: 8,
    conds: &[CONDS[0]],
};

#[doc = "The four Q3 input vectors for the placed complex butterfly."]
pub fn butterfly4_j_placed() -> Vec<Vec<u32>> {
    [
        (-8, -8, -8, -8),
        (-8, 7, -8, 7),
        (7, -8, 7, -8),
        (3, 1, 2, 1),
    ]
    .map(|(ar, ai, br, bi)| vec![w4(ar), w4(ai), w4(br), w4(bi), 0, 0])
    .into()
}

/// Four `(a, b, 0)` whose bit `i` in vector `w` is the pair `w + i`
/// (mod 4) of `(0, 0), (0, 1), (1, 0), (1, 1)`: every bit sees every pair.
fn and_vectors() -> Vec<Vec<u32>> {
    (0..4)
        .map(|w| {
            let pair = |i: u32| (w + i) % 4;
            let word = |f: &dyn Fn(u32) -> bool| (0..4).map(|i| u32::from(f(i)) << i).sum();
            vec![word(&|i| pair(i) >> 1 == 1), word(&|i| pair(i) & 1 == 1), 0]
        })
        .collect()
}

/// The AND kernel: `d ^= a & b` from `d = 0` at 4 bits (one AND a bit),
/// the vectors of [`and_vectors`]; placed in post-layout by
/// `recant-layout`'s slice 3 (#39), from its chain's text form
/// (`kernels/and4.chain`).
pub const AND4: Kernel = Kernel {
    name: "and4",
    source: include_str!("../kernels/and4.rc"),
    width: 4,
    zero: &["d"],
    vectors: and_vectors,
    every: every_triple,
    deck: 4,
    conds: &[CONDS[0]],
};

/// The XOR kernel: `d ^= a ^ b` from `d = 0` at 4 bits (one XOR a bit),
/// every pair at every bit ([`and_vectors`]); placed by `recant-layout`'s
/// slice 4 (#39), from `kernels/xor4.chain`.
pub const XOR4: Kernel = Kernel {
    name: "xor4",
    source: include_str!("../kernels/xor4.rc"),
    ..AND4
};

/// Eight `(s, a, b, 0)` whose bit `i` in vector `w` is the triple
/// `w + i` (mod 8) of `(s, a, b)`: every bit sees every triple.
fn mux_vectors() -> Vec<Vec<u32>> {
    (0..8)
        .map(|w| {
            let word = |k: u32| (0..4).map(|i| (((w + i) % 8) >> k & 1) << i).sum();
            vec![word(2), word(1), word(0), 0]
        })
        .collect()
}

/// Every `(s, a, b, 0)` of 4 bits.
fn every_select() -> Vec<Vec<u32>> {
    (0..4096)
        .map(|x| vec![x & 15, x >> 4 & 15, x >> 8, 0])
        .collect()
}

/// The mux kernel: `d ^= (s & a) | ((s ^ 15) & b)` from `d = 0` at 4 bits (one
/// mux a bit, the select of [`crate::gates`]), the vectors of
/// [`mux_vectors`]; placed by `recant-layout`'s slice 4 (#39), from
/// `kernels/mux4.chain`.
pub const MUX4: Kernel = Kernel {
    name: "mux4",
    source: include_str!("../kernels/mux4.rc"),
    width: 4,
    zero: &["d"],
    vectors: mux_vectors,
    every: every_select,
    deck: 8,
    conds: &[CONDS[0]],
};

/// Eight `(a, b, c)` whose bit `i` in vector `w` is the triple `w + i`
/// (mod 8) of `(a, b, c)`: every bit sees every triple.
fn toffoli_vectors() -> Vec<Vec<u32>> {
    (mux_vectors().into_iter())
        .map(|mut v| {
            v.pop();
            v
        })
        .collect()
}

/// Every `(a, b, c)` of 4 bits.
fn every_toffoli() -> Vec<Vec<u32>> {
    (0..4096)
        .map(|x| vec![x & 15, x >> 4 & 15, x >> 8])
        .collect()
}

/// The Toffoli kernel: `c ^= a & b` at 4 bits, `c` an input (an AND and
/// an XOR a bit, on two levels), the vectors of [`toffoli_vectors`];
/// placed by `recant-layout`'s slice 7 (#39), from
/// `kernels/toffoli4.chain`.
pub const TOFFOLI4: Kernel = Kernel {
    name: "toffoli4",
    source: include_str!("../kernels/toffoli4.rc"),
    width: 4,
    zero: &[],
    vectors: toffoli_vectors,
    every: every_toffoli,
    deck: 8,
    conds: &[CONDS[0]],
};

/// Eight `(s, a, b, 0)`: `s`'s bit 0 is 1 in the last four (its other
/// bits vary, unread), and bit `i` of `(a, b)` in vector `w` is the pair
/// `w + i` (mod 4): every bit sees every `(s_0, a_i, b_i)`.
fn bcast_vectors() -> Vec<Vec<u32>> {
    let pairs = and_vectors();
    (0..8)
        .map(|w: u32| {
            let p = &pairs[w as usize % 4];
            vec![w >> 2 | (w << 1 & 14), p[0], p[1], 0]
        })
        .collect()
}

/// The broadcast-select kernel: `d ^= s_0 ? a : b` from `d = 0` at 4
/// bits (one mux a bit, all on `s`'s bit 0), the vectors of
/// [`bcast_vectors`]; placed by `recant-layout`'s slice 8 (#39, #1086),
/// its select on M5 channels across the bit rows, from
/// `kernels/bcast_mux4.chain`.
pub const BCAST_MUX4: Kernel = Kernel {
    name: "bcast_mux4",
    source: include_str!("../kernels/bcast_mux4.rc"),
    vectors: bcast_vectors,
    ..MUX4
};

/// The rotated Toffoli kernel: `c ^= rotl4(a & b, 1)` at 4 bits, `c` an
/// input (an AND a bit, then an XOR of the bit below's AND), the vectors
/// of [`toffoli_vectors`] (bit `i`'s XOR sees every `(a_{i−1}, b_{i−1},
/// c_i)`); placed by `recant-layout`'s slice 8 (#39, #1086), each AND's
/// output on an M5 channel one bit row up, from
/// `kernels/rot_toffoli4.chain`.
pub const ROT_TOFFOLI4: Kernel = Kernel {
    name: "rot_toffoli4",
    source: include_str!("../kernels/rot_toffoli4.rc"),
    ..TOFFOLI4
};

/// The kernels.
pub const KERNELS: [Kernel; 3] = [ADDER, BUTTERFLY, BUTTERFLY_J];

impl Kernel {
    /// The program lowered to R-MIR.
    pub fn module(&self) -> Result<Module, String> {
        let p = recant_syntax::parse_checked(self.source)
            .map_err(|d| format!("{}: {d:?}", self.name))?;
        lower(&p).map_err(|d| format!("{}: {d:?}", self.name))
    }

    /// The indices of the ancillas.
    pub fn zero_vars(&self, m: &Module) -> Result<Vec<usize>, String> {
        self.zero
            .iter()
            .map(|z| {
                m.vars
                    .iter()
                    .position(|v| v == z)
                    .ok_or(format!("no variable {z}"))
            })
            .collect()
    }
}

/// `m` checked for the interpreter.
pub fn checked(m: &Module) -> Result<Checked<'_>, String> {
    wf::check(m).map_err(|e| format!("{e:?}"))
}

/// The interpreter's result of running `c` from `store` in `dir`.
pub fn interpret(c: &Checked, dir: Dir, store: &[u32]) -> Result<Vec<u32>, String> {
    run(c, dir, 1 << 16, 1 << 16, store).map_err(|s| s.name().to_string())
}

#[cfg(test)]
mod tests {
    use super::*;
    use recant_ast::runs::Outcome;
    use recant_ast::runs::runs;

    const PLACED: [Kernel; 7] = [AND4, XOR4, MUX4, TOFFOLI4, BCAST_MUX4, ROT_TOFFOLI4, ADDER2];

    /// Each kernel's run lines hold in the interpreter, forward and back.
    #[test]
    fn the_kernels_run_as_stated() {
        for k in KERNELS.into_iter().chain(PLACED) {
            let m = k.module().unwrap();
            let c = checked(&m).unwrap();
            let rs = runs(k.source).unwrap();
            assert!(!rs.is_empty(), "{}", k.name);
            for r in rs {
                let Outcome::Ok(want) = &r.want else {
                    panic!("{}: a run that stops", k.name)
                };
                assert_eq!(&interpret(&c, Dir::Forward, &r.start).unwrap(), want);
                assert_eq!(interpret(&c, Dir::Backward, want).unwrap(), r.start);
            }
        }
        assert_eq!((ADDER.vectors)().len(), 256);
        assert_eq!((BUTTERFLY.vectors)().len(), 64);
        assert_eq!((BUTTERFLY_J.vectors)().len(), 32);
        // each part of the complex check sees every pair
        let pairs = |i: usize, j: usize| {
            let mut p: Vec<(u32, u32)> =
                (BUTTERFLY_J.every)().iter().map(|v| (v[i], v[j])).collect();
            p.sort();
            p.dedup();
            p.len()
        };
        assert_eq!((pairs(0, 3), pairs(1, 2)), (256, 256));
        // each bit of the AND kernel's vectors sees every pair
        let v = (AND4.vectors)();
        for i in 0..4 {
            let mut p: Vec<u32> = v
                .iter()
                .map(|x| (x[0] >> i & 1) * 2 + (x[1] >> i & 1))
                .collect();
            p.sort();
            assert_eq!(p, [0, 1, 2, 3], "bit {i}");
        }
        // and of the mux kernel's, every triple
        let v = (MUX4.vectors)();
        for i in 0..4 {
            let mut p: Vec<u32> = (v.iter())
                .map(|x| (0..3).map(|k| (x[k] >> i & 1) << (2 - k)).sum())
                .collect();
            p.sort();
            assert_eq!(p, [0, 1, 2, 3, 4, 5, 6, 7], "bit {i}");
        }
        // and of the Toffoli kernel's, every triple, with no ancilla
        let v = (TOFFOLI4.vectors)();
        for i in 0..4 {
            let mut p: Vec<u32> = (v.iter())
                .map(|x| (0..3).map(|k| (x[k] >> i & 1) << (2 - k)).sum())
                .collect();
            p.sort();
            assert_eq!(p, [0, 1, 2, 3, 4, 5, 6, 7], "bit {i}");
        }
        assert_eq!((v[0].len(), (TOFFOLI4.every)().len()), (3, 4096));
        // the broadcast mux's: every (s_0, a_i, b_i) at every bit
        let v = (BCAST_MUX4.vectors)();
        for i in 0..4 {
            let mut p: Vec<u32> = (v.iter())
                .map(|x| (x[0] & 1) << 2 | (x[1] >> i & 1) << 1 | (x[2] >> i & 1))
                .collect();
            p.sort();
            assert_eq!(p, [0, 1, 2, 3, 4, 5, 6, 7], "bit {i}");
        }
        // the rotated Toffoli's: every (a_{i-1}, b_{i-1}, c_i) at every bit
        let v = (ROT_TOFFOLI4.vectors)();
        for i in 0..4 {
            let j = (i + 3) % 4;
            let mut p: Vec<u32> = (v.iter())
                .map(|x| (x[0] >> j & 1) << 2 | (x[1] >> j & 1) << 1 | (x[2] >> i & 1))
                .collect();
            p.sort();
            assert_eq!(p, [0, 1, 2, 3, 4, 5, 6, 7], "bit {i}");
        }
        // each SPICE vector is in the Boolean check's inputs
        for k in KERNELS.into_iter().chain(PLACED) {
            let every = (k.every)();
            assert!(
                (k.vectors)().iter().all(|v| every.contains(v)),
                "{}",
                k.name
            );
        }
    }
}
