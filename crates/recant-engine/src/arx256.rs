//! ARX-256 (#1056, #732 Stage 2): a constant-load, in-place reversible
//! ARX block permutation, **`research-only`** ([`STATUS`];
//! [`crate::cipher::RESEARCH_ONLY_WARNING`]): a design of this repository,
//! NOT independently analysed, never for production security. RFC 8439
//! ChaCha20 is the `vetted` cipher ([`crate::cipher::CHACHA20`]).
//!
//! **The permutation.** A 256-bit block `x0..x7` under a 256-bit key
//! `k0..k7` (32-bit words, little-endian). The block is a 4 × 2 matrix,
//! word `2·row + column`, rows a, b, c, d. Round `i` (of [`ROUNDS`]):
//! - **key layer** `i`: `x_j ^= k_{(j + i) mod 8}` for every `j`;
//! - two **quarter rounds** ([`QUARTERS`]): on the two columns when `i` is
//!   even, on the two diagonals when it is odd, each RFC 8439's 12 steps
//!   `a += b; d ^= a; d rotl= 16; c += d; b ^= c; b rotl= 12; a += b;
//!   d ^= a; d rotl= 8; c += d; b ^= c; b rotl= 7` ([`ROTATIONS`]).
//!
//! and a last key layer [`ROUNDS`] after the last round. Every step is in
//! place and bijective (`+=`, `^=` of another word, `rotl=`), so the
//! cipher is its steps forward and [`decrypt_block`] its inverses
//! backward: no copy, no erasure, no memory, 16 words in all. No round
//! constant: the rounds differ by their key rotation and by column or
//! diagonal (a known open question of this design, among others).
//!
//! **Why this round.** A quarter round is 4 additions and 8 one-level
//! operations (4 XOR, 4 rotations), and its 4 key XORs make it 1 adder
//! issue in 4: on the engine a PE issues one operation a cycle, and four
//! PEs whose additions fall in different cycles of 4 keep exactly one
//! addition in every cycle, the same rail load each cycle
//! (`kernels::arx256`). Two rounds diffuse every word into every word.
//!
//! **CTR use.** [`encrypt`] XORs the data with the permutation of
//! [`ctr_block`] (the block counter, the 96-bit nonce and RFC 8439's
//! four constants) under the key, block by block.
//!
//! Std only: recant-core-model's and recant-smt's tests include this file
//! with `crate::cipher` by `#[path]`.

use super::cipher::CipherStatus;

/// ARX-256's provenance.
pub const STATUS: CipherStatus = CipherStatus::ResearchOnly;
/// Words in the block, and in the key.
pub const WORDS: usize = 8;
/// Rounds of the permutation.
pub const ROUNDS: usize = 12;
/// The quarter round's rotations (RFC 8439's).
pub const ROTATIONS: [u32; 4] = [16, 12, 8, 7];
/// The quarter rounds (a, b, c, d) of an even round (the columns) and of
/// an odd round (the diagonals).
pub const QUARTERS: [[[usize; 4]; 2]; 2] =
    [[[0, 2, 4, 6], [1, 3, 5, 7]], [[0, 3, 4, 7], [1, 2, 5, 6]]];
/// RFC 8439's constants `expand 32-byte k`, the last words of a CTR
/// block.
pub const SIGMA: [u32; 4] = [0x6170_7865, 0x3320_646e, 0x7962_2d32, 0x6b20_6574];
/// Bytes per block.
pub const BLOCK_BYTES: usize = 4 * WORDS;

/// One in-place step on the block (`x`) and the key (`k`) words: `d` is
/// the block word written, `s` the block word and `k` the key word read,
/// `n` the rotation.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Step {
    /// `x_d ^= k_k`.
    Key {
        /// The block word written.
        d: usize,
        /// The key word read.
        k: usize,
    },
    /// `x_d += x_s`.
    Add {
        /// The block word written.
        d: usize,
        /// The block word read.
        s: usize,
    },
    /// `x_d ^= x_s`.
    Xor {
        /// The block word written.
        d: usize,
        /// The block word read.
        s: usize,
    },
    /// `x_d rotl= n`.
    Rotl {
        /// The block word rotated.
        d: usize,
        /// The rotation, bits.
        n: u32,
    },
}

/// A deliberately weakened permutation, for the tests that show the
/// proofs catch one.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Mutant {
    /// ARX-256 as stated.
    None,
    /// Every rotation of the first quarter round of every round 0.
    LaneRotZero,
    /// Every round on the columns: no diagonal round.
    ColumnsOnly,
}

/// The pieces of `rounds` rounds of `mutant`: piece `i < rounds` is
/// round `i` (its key layer and its two quarter rounds), the last piece
/// the last key layer.
pub fn pieces(rounds: usize, mutant: Mutant) -> Vec<Vec<Step>> {
    let key = |i: usize| {
        (0..WORDS)
            .map(move |j| Step::Key {
                d: j,
                k: (j + i) % WORDS,
            })
            .collect::<Vec<Step>>()
    };
    let mut out = Vec::new();
    for i in 0..rounds {
        let mut round = key(i);
        let parity = if mutant == Mutant::ColumnsOnly {
            0
        } else {
            i % 2
        };
        for (q, &[a, b, c, d]) in QUARTERS[parity].iter().enumerate() {
            let r = match (mutant, q) {
                (Mutant::LaneRotZero, 0) => [0; 4],
                _ => ROTATIONS,
            };
            for (h, [x, y, z]) in [[a, b, d], [c, d, b], [a, b, d], [c, d, b]]
                .into_iter()
                .enumerate()
            {
                round.extend([
                    Step::Add { d: x, s: y },
                    Step::Xor { d: z, s: x },
                    Step::Rotl { d: z, n: r[h] },
                ]);
            }
        }
        out.push(round);
    }
    out.push(key(rounds));
    out
}

/// The steps of `rounds` rounds of `mutant` and the last key layer: its
/// [`pieces`] in order.
pub fn steps(rounds: usize, mutant: Mutant) -> Vec<Step> {
    pieces(rounds, mutant).concat()
}

/// `steps` applied to the block `x` under the key `k`.
pub fn run(steps: &[Step], x: [u32; WORDS], k: &[u32; WORDS]) -> [u32; WORDS] {
    let mut x = x;
    for &s in steps {
        match s {
            Step::Key { d, k: i } => x[d] ^= k[i],
            Step::Add { d, s } => x[d] = x[d].wrapping_add(x[s]),
            Step::Xor { d, s } => x[d] ^= x[s],
            Step::Rotl { d, n } => x[d] = x[d].rotate_left(n),
        }
    }
    x
}

/// The inverse of [`run`]: each step's inverse, last step first.
pub fn run_back(steps: &[Step], y: [u32; WORDS], k: &[u32; WORDS]) -> [u32; WORDS] {
    let mut x = y;
    for &s in steps.iter().rev() {
        match s {
            Step::Key { d, k: i } => x[d] ^= k[i],
            Step::Add { d, s } => x[d] = x[d].wrapping_sub(x[s]),
            Step::Xor { d, s } => x[d] ^= x[s],
            Step::Rotl { d, n } => x[d] = x[d].rotate_right(n),
        }
    }
    x
}

/// ARX-256 of the block `x` under the key `k`.
pub fn encrypt_block(x: [u32; WORDS], k: &[u32; WORDS]) -> [u32; WORDS] {
    run(&steps(ROUNDS, Mutant::None), x, k)
}

/// The inverse of [`encrypt_block`].
pub fn decrypt_block(y: [u32; WORDS], k: &[u32; WORDS]) -> [u32; WORDS] {
    run_back(&steps(ROUNDS, Mutant::None), y, k)
}

/// `bytes` as little-endian words.
pub fn words<const N: usize>(bytes: &[u8]) -> [u32; N] {
    core::array::from_fn(|i| {
        u32::from_le_bytes(bytes[4 * i..4 * i + 4].try_into().expect("4 bytes"))
    })
}

/// The CTR input block `counter`: the counter, the nonce's three words,
/// then [`SIGMA`].
pub fn ctr_block(counter: u32, nonce: &[u8; 12]) -> [u32; WORDS] {
    let n: [u32; 3] = words(nonce);
    [
        counter, n[0], n[1], n[2], SIGMA[0], SIGMA[1], SIGMA[2], SIGMA[3],
    ]
}

/// `data` XORed with the permutation of the CTR blocks from `counter` on
/// under `key` (so its own inverse).
pub fn encrypt(key: &[u8; 32], counter: u32, nonce: &[u8; 12], data: &[u8]) -> Vec<u8> {
    let k: [u32; WORDS] = words(key);
    data.chunks(BLOCK_BYTES)
        .enumerate()
        .flat_map(|(j, chunk)| {
            let y = encrypt_block(ctr_block(counter.wrapping_add(j as u32), nonce), &k);
            let stream: Vec<u8> = y.iter().flat_map(|w| w.to_le_bytes()).collect();
            chunk
                .iter()
                .zip(stream)
                .map(|(d, s)| d ^ s)
                .collect::<Vec<u8>>()
        })
        .collect()
}

/// The R-MIR statements of `steps`, in order.
pub fn statements(steps: &[Step]) -> Vec<String> {
    steps
        .iter()
        .map(|s| match *s {
            Step::Key { d, k } => format!("x{d} ^= k{k}"),
            Step::Add { d, s } => format!("x{d} += x{s}"),
            Step::Xor { d, s } => format!("x{d} ^= x{s}"),
            Step::Rotl { d, n } => format!("x{d} rotl= {n}"),
        })
        .collect()
}

/// The R-MIR source of `rounds` rounds of `mutant`: the store is `k0..k7`
/// then `x0..x7`, and `main` is [`steps`] in order, one statement each.
pub fn source(rounds: usize, mutant: Mutant) -> String {
    let title = format!("ARX-256 ({rounds} rounds, {mutant:?}), research-only");
    program(&title, &statements(&steps(rounds, mutant)))
}

/// A broken inverse, for the test that shows the inverse proof catches one.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Broken {
    /// The inverse as stated.
    None,
    /// The inverse's first key XOR (the last key layer's last) left out.
    NoKeyXor,
    /// The inverse's first rotation (the last round's last `rotl= 7`
    /// undone) by 15, not 7.
    Rot15,
}

/// The inverse of `steps` written forward (`-=`, `rotr=`), last step
/// first, with `broken`.
pub fn inverse_statements(steps: &[Step], broken: Broken) -> Vec<String> {
    let mut st: Vec<String> = Vec::new();
    let (mut first_key, mut first_rot) = (true, true);
    for s in steps.iter().rev() {
        match *s {
            Step::Key { d, k } => {
                if !(first_key && broken == Broken::NoKeyXor) {
                    st.push(format!("x{d} ^= k{k}"));
                }
                first_key = false;
            }
            Step::Add { d, s } => st.push(format!("x{d} -= x{s}")),
            Step::Xor { d, s } => st.push(format!("x{d} ^= x{s}")),
            Step::Rotl { d, n } => {
                let n = match (first_rot, broken, n) {
                    (true, Broken::Rot15, 7) => 15,
                    _ => n,
                };
                first_rot = false;
                st.push(format!("x{d} rotr= {n}"));
            }
        }
    }
    st
}

/// The R-MIR source of [`decrypt_block`] written forward, on the same
/// store, with `broken`.
pub fn decrypt_source(broken: Broken) -> String {
    let st = inverse_statements(&steps(ROUNDS, Mutant::None), broken);
    program(&format!("ARX-256 inverse ({broken:?}), research-only"), &st)
}

/// A module of the store `k0..k7 x0..x7` whose `main` is `st`.
pub fn program(title: &str, st: &[String]) -> String {
    let keys: Vec<String> = (0..WORDS).map(|i| format!("k{i}")).collect();
    let xs: Vec<String> = (0..WORDS).map(|i| format!("x{i}")).collect();
    format!(
        "// {title} (#1056; generated by crates/recant-engine/src/arx256.rs)\n\n{} {}\n\nprocedure main\n  {}\n",
        keys.join(" "),
        xs.join(" "),
        st.join(";\n  ")
    )
}

/// The R-MIR start store for `x` under `k`.
pub fn store(x: &[u32; WORDS], k: &[u32; WORDS]) -> Vec<u32> {
    k.iter().chain(x).copied().collect()
}

/// The block words of an R-MIR store.
pub fn block(store: &[u32]) -> [u32; WORDS] {
    store[WORDS..2 * WORDS].try_into().expect("16 words")
}
