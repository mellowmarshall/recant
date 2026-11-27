//! Resynthesis of a region's map into in-place steps, with no ancilla.
//!
//! **By slots** ([`by_slots`]), a word-level synthesis for any region: each
//! slot whose word changes is written once, as `x ^= e` with `e` an affine
//! expression of the other slots' words, possibly with one constant
//! rotation of `x` before or after. When some slots are written, the
//! others still hold their start words, so the state after a set `S` of
//! slots is written is `z = Z x ⊕ c_Z`, where `Z` has the map's rows for
//! `S` and the identity elsewhere. Slot `i` can be written next when its
//! target, read in terms of `z` (`M_i Z⁻¹`), takes `z_i` through a
//! rotation (the identity included): then `y_i = R z_i ⊕ Q(z_others) ⊕ c`.
//! The order is chosen by exact dynamic programming over the sets `S` (up
//! to [`MAX_EXACT`] slots; greedily above), on the estimate the caller
//! gives. When no order works, one swap first is tried.
//!
//! **Patel–Markov–Hayes** ([`pmh`]) for a word-aligned region (every
//! 32 × 32 block of the map is 0 or the identity): the map is an `n × n`
//! matrix over GF(2) on whole words, synthesized into `x_t ^= x_c` steps
//! (K. N. Patel, I. L. Markov, J. P. Hayes, "Optimal synthesis of linear
//! reversible circuits", QIC 8(3), 2008), then its constant. Steps on one
//! slot that follow each other are merged into one `^=`.

use crate::gf2::{self, Affine, Bits, Mat, Mat32, compose32, identity32, rotation};
use crate::region::block32;
use std::collections::HashMap;

/// One in-place step on a region's slots (indices into its slots).
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Step {
    /// `x_slot ^= Σ t(x_j) ^ k` over the terms `(j, t)`, `j ≠ slot`.
    Xor {
        /// The slot written.
        slot: usize,
        /// The words read and the linear maps applied to them.
        terms: Vec<(usize, Mat32)>,
        /// The constant.
        k: u32,
    },
    /// `x_slot rotl= k`, `k` in `1..32`.
    Rot {
        /// The slot written.
        slot: usize,
        /// The amount.
        k: u32,
    },
    /// `swap(x_a, x_b)`.
    Swap(usize, usize),
    /// `x_slot ^= mask * bit 31 of x_slot`, through the clean slot `temp`
    /// (`crate::serial`): `t ^= x >> 31; x ^= (0 - t) & mask; t ^= x >>
    /// 31`. Right only when `temp` holds 0 before and the mask's bit 31
    /// is 0 (then bit 31 of `x` is unchanged, and `t` is 0 again).
    Masked {
        /// The slot written.
        slot: usize,
        /// The clean slot that holds the control bit for the step.
        temp: usize,
        /// The mask.
        mask: Mask,
    },
}

/// The mask of a [`Step::Masked`]: a literal, or a slot that holds it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Mask {
    /// The literal.
    Lit(u32),
    /// The slot that holds it (loaded and unloaded by `^=` steps).
    Slot(usize),
}

/// The estimated cost of one step, from the caller (the backend's
/// selection).
pub type Estimate<'a> = &'a dyn Fn(&Step) -> u32;

/// The most changed slots the exact order search takes; above it the
/// order is greedy.
pub const MAX_EXACT: usize = 10;

/// A cost: the estimate, then the number of steps.
type Cost = (u32, u32);

fn cost_of(steps: &[Step], est: Estimate) -> Cost {
    (steps.iter().map(est).sum(), steps.len() as u32)
}

/// Is slot `i` of `map` the identity (its word unchanged)?
fn unchanged(map: &Affine, i: usize) -> bool {
    map.c.word(i) == 0
        && (0..32).all(|r| map.m.rows[32 * i + r] == Bits::unit(map.c.width(), 32 * i + r))
}

/// The steps by slots for `map` on `m` slots (module documentation), or
/// `None` when neither an order nor one swap then an order is found.
pub fn by_slots(map: &Affine, m: usize, est: Estimate) -> Option<Vec<Step>> {
    let direct = order(map, m, est);
    if direct.is_some() {
        return direct;
    }
    let changed: Vec<usize> = (0..m).filter(|i| !unchanged(map, *i)).collect();
    let mut best: Option<(Cost, Vec<Step>)> = None;
    for (x, a) in changed.iter().enumerate() {
        for b in &changed[x + 1..] {
            let Some(rest) = order(&swapped(map, *a, *b), m, est) else {
                continue;
            };
            let mut steps = vec![Step::Swap(*a, *b)];
            steps.extend(rest);
            let c = cost_of(&steps, est);
            if best.as_ref().is_none_or(|(bc, _)| c < *bc) {
                best = Some((c, steps));
            }
        }
    }
    best.map(|(_, s)| s)
}

/// `map` after a swap of slots `a` and `b` at the start: its columns of
/// the two slots exchanged.
fn swapped(map: &Affine, a: usize, b: usize) -> Affine {
    let mut out = map.clone();
    for row in &mut out.m.rows {
        let (wa, wb) = (row.word(a), row.word(b));
        row.set_word(a, wb);
        row.set_word(b, wa);
    }
    out
}

/// The best order of writing the changed slots, each once.
fn order(map: &Affine, m: usize, est: Estimate) -> Option<Vec<Step>> {
    let changed: Vec<usize> = (0..m).filter(|i| !unchanged(map, *i)).collect();
    let t = changed.len();
    if t > MAX_EXACT {
        return greedy(map, &changed, est);
    }
    let full = (1usize << t) - 1;
    // best[S]: the cheapest way to write the slots of S, and the set before
    let mut best: Vec<Option<(Cost, usize, Vec<Step>)>> = vec![None; full + 1];
    best[0] = Some(((0, 0), 0, Vec::new()));
    for s in 0..full {
        let Some((cs, _, _)) = best[s].clone() else {
            continue;
        };
        let state = State::new(map, &changed, s);
        for (x, i) in changed.iter().enumerate().filter(|(x, _)| s >> x & 1 == 0) {
            let Some(steps) = state.write(*i, est) else {
                continue;
            };
            let c = cost_of(&steps, est);
            let total = (cs.0 + c.0, cs.1 + c.1);
            let next = s | 1 << x;
            if best[next].as_ref().is_none_or(|(b, _, _)| total < *b) {
                best[next] = Some((total, s, steps));
            }
        }
    }
    best[full].as_ref()?;
    let mut chain = Vec::new();
    let mut s = full;
    while s != 0 {
        let (_, prev, steps) = best[s].clone()?;
        chain.push(steps);
        s = prev;
    }
    Some(chain.into_iter().rev().flatten().collect())
}

/// The cheapest next slot each time.
fn greedy(map: &Affine, changed: &[usize], est: Estimate) -> Option<Vec<Step>> {
    let mut s = 0usize;
    let mut out = Vec::new();
    for _ in changed {
        let state = State::new(map, changed, s);
        let (x, steps) = changed
            .iter()
            .enumerate()
            .filter(|(x, _)| s >> x & 1 == 0)
            .filter_map(|(x, i)| state.write(*i, est).map(|st| (x, st)))
            .min_by_key(|(_, st)| cost_of(st, est))?;
        s |= 1 << x;
        out.extend(steps);
    }
    Some(out)
}

/// The state after the changed slots in a set are written: `Z⁻¹` and
/// `Z⁻¹ c_Z`.
struct State<'a> {
    map: &'a Affine,
    zinv: Mat,
    v: Bits,
}

impl<'a> State<'a> {
    fn new(map: &'a Affine, changed: &[usize], s: usize) -> State<'a> {
        let n = map.c.width();
        let mut z = Mat::identity(n);
        let mut cz = Bits::zero(n);
        let mut active = Vec::new();
        for (_, i) in changed.iter().enumerate().filter(|(x, _)| s >> x & 1 == 1) {
            for r in 0..32 {
                z.rows[32 * i + r] = map.m.rows[32 * i + r].clone();
                active.push(32 * i + r);
            }
            cz.set_word(*i, map.c.word(*i));
        }
        let zinv = z
            .inverse_active(&active)
            .expect("each step is invertible, so Z is");
        let v = zinv.apply(&cz);
        State { map, zinv, v }
    }

    /// The steps that write slot `i` next, if it can be.
    fn write(&self, i: usize, est: Estimate) -> Option<Vec<Step>> {
        let rows = Mat {
            rows: (0..32)
                .map(|r| self.map.m.rows[32 * i + r].clone())
                .collect(),
        };
        let w = rows.mul(&self.zinv);
        let k = self.map.c.word(i)
            ^ (0..32).fold(0u32, |a, r| a | u32::from(rows.rows[r].dot(&self.v)) << r);
        let m = self.map.c.width() / 32;
        let rot = rotation(&block32(&w, 0, i))?;
        let q: Vec<(usize, Mat32)> = (0..m)
            .filter(|j| *j != i)
            .map(|j| (j, block32(&w, 0, j)))
            .filter(|(_, t)| t.iter().any(|r| *r != 0))
            .collect();
        let xor = |terms: Vec<(usize, Mat32)>, k: u32| Step::Xor { slot: i, terms, k };
        if rot == 0 {
            return Some(vec![xor(q, k)]);
        }
        let turn = Step::Rot { slot: i, k: rot };
        if q.is_empty() && k == 0 {
            return Some(vec![turn]);
        }
        // y = R z ⊕ Q z' ⊕ k: rotate, then add; or add R⁻¹(Q z' ⊕ k), then rotate
        let back = gf2::rotl32(32 - rot);
        let undone: Vec<(usize, Mat32)> =
            q.iter().map(|(j, t)| (*j, compose32(&back, t))).collect();
        let first = vec![turn.clone(), xor(q, k)];
        let after = vec![xor(undone, k.rotate_right(rot)), turn];
        Some(match cost_of(&after, est) < cost_of(&first, est) {
            true => after,
            false => first,
        })
    }
}

/// Is `map` word-aligned (every block 0 or the identity)? Then its word
/// matrix: bit `j` of row `i` is the block from slot `j` to slot `i`.
pub fn word_matrix(map: &Affine, m: usize) -> Option<Vec<u64>> {
    let id = identity32();
    (0..m)
        .map(|i| {
            (0..m).try_fold(0u64, |row, j| match block32(&map.m, i, j) {
                t if t == id => Some(row | 1 << j),
                t if t.iter().all(|r| *r == 0) => Some(row),
                _ => None,
            })
        })
        .collect()
}

/// The PMH steps of a word-aligned `map` on `m` slots (at most 64), or
/// `None` when it is not word-aligned.
pub fn pmh(map: &Affine, m: usize) -> Option<Vec<Step>> {
    let a = word_matrix(map, m)?;
    let sec = (((m as f64).log2() / 2.0).round() as usize).max(1);
    let mut steps: Vec<Step> = cnot(&a, m, sec)
        .into_iter()
        .map(|(c, t)| Step::Xor {
            slot: t,
            terms: vec![(c, identity32())],
            k: 0,
        })
        .collect();
    for i in (0..m).filter(|i| map.c.word(*i) != 0) {
        steps.push(Step::Xor {
            slot: i,
            terms: Vec::new(),
            k: map.c.word(i),
        });
    }
    Some(merge(steps))
}

/// The gates `(control, target)`, applied in order, of a circuit whose
/// map is the invertible `n × n` matrix `a` (`y = A x`, row `i` bit `j`):
/// PMH's lower-triangular pass on `A`, then on the transpose of what is
/// left; the second pass's gates come first, each with control and target
/// exchanged, then the first pass's in reverse.
pub fn cnot(a: &[u64], n: usize, sec: usize) -> Vec<(usize, usize)> {
    let mut state = a.to_vec();
    let lower = lower_pass(&mut state, n, sec);
    let mut t = transpose(&state, n);
    let upper = lower_pass(&mut t, n, sec);
    upper
        .into_iter()
        .map(|(c, t)| (t, c))
        .chain(lower.into_iter().rev())
        .collect()
}

/// PMH's `Lwr_CNOT_Synth`: row operations that clear `state` below its
/// diagonal, section by section (`sec` columns each); each is recorded
/// as `(source row, row changed)`.
fn lower_pass(state: &mut [u64], n: usize, sec: usize) -> Vec<(usize, usize)> {
    let mut out = Vec::new();
    let bit = |row: u64, j: usize| row >> j & 1 == 1;
    for lo in (0..n).step_by(sec) {
        let hi = (lo + sec).min(n);
        let mask = (1u64 << (hi - lo)) - 1;
        let mut seen: HashMap<u64, usize> = HashMap::new();
        for row in lo..n {
            let sub = state[row] >> lo & mask;
            if sub == 0 {
                continue;
            }
            match seen.get(&sub) {
                Some(&first) => {
                    state[row] ^= state[first];
                    out.push((first, row));
                }
                None => {
                    seen.insert(sub, row);
                }
            }
        }
        for col in lo..hi {
            let mut diag = bit(state[col], col);
            for row in col + 1..n {
                if bit(state[row], col) {
                    if !diag {
                        state[col] ^= state[row];
                        out.push((row, col));
                        diag = true;
                    }
                    state[row] ^= state[col];
                    out.push((col, row));
                }
            }
        }
    }
    out
}

fn transpose(a: &[u64], n: usize) -> Vec<u64> {
    (0..n)
        .map(|j| (0..n).fold(0u64, |row, i| row | (a[i] >> j & 1) << i))
        .collect()
}

/// Merge each run of `^=` steps on one slot into one step; drop a step
/// that adds nothing.
pub fn merge(steps: Vec<Step>) -> Vec<Step> {
    let mut out: Vec<Step> = Vec::new();
    for s in steps {
        match (out.last_mut(), s) {
            (
                Some(Step::Xor { slot, terms, k }),
                Step::Xor {
                    slot: s2,
                    terms: t2,
                    k: k2,
                },
            ) if *slot == s2 => {
                *k ^= k2;
                for (j, t) in t2 {
                    match terms.iter_mut().find(|(i, _)| *i == j) {
                        Some((_, have)) => have.iter_mut().zip(t).for_each(|(a, b)| *a ^= b),
                        None => terms.push((j, t)),
                    }
                }
                terms.retain(|(_, t)| t.iter().any(|r| *r != 0));
            }
            (_, s) => out.push(s),
        }
    }
    out.retain(|s| !matches!(s, Step::Xor { terms, k: 0, .. } if terms.is_empty()));
    out
}
