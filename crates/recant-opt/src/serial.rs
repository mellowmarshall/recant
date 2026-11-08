//! The step form (issue #338): a region, read under an entry contract,
//! where one slot changes, written as rotations of that slot, each
//! followed by a masked step `x ^= k * bit 31 of x` through a clean slot,
//! and folds of the other slots in. Each slot's word may be written many
//! times, where by slots (`crate::synth::by_slots`) writes it once.
//!
//! **The form.** With `x` the changed slot, the map on it is `x' = A x ⊕
//! Σ B_j x_j ⊕ c` (the columns of bits the contract makes 0 are read
//! nowhere). A masked step is the transvection `X_k = I ⊕ k e_31ᵀ` (`k`'s
//! bit 31 is 0, so bit 31, the control, is unchanged). The form is
//! `x' = T (x ⊕ Σ F_j x_j) ⊕ c` with `T = (X_k R_r)^n R_q`, `R` the
//! rotations: one mask `k` and one rotation `r` in every step. `T` is
//! `A` when `x` is live, and one of the `B_j` when the contract makes
//! `x` 0 at the start (lifted code writes its result into a clean slot);
//! a fold `F_j` is `T⁻¹ B_j` before `T`, or `B_j` after it, whichever the
//! backend's estimate says is cheaper.
//!
//! **Finding `T`** (exact linear algebra on 32 × 32 matrices, no
//! sampling). The rank distance `d = min_q rank(T ⊕ R_q)` bounds the
//! steps from below: each masked step changes the rank by at most one.
//! The last step's mask is any `k` with `rank(E ⊕ k gᵀ) = d - 1`, where
//! `E = T ⊕ R_q` and `g` is `T`'s row 31 (the control row, which the
//! last step does not change); those are the `k = U b` with `aᵀ b = 1`
//! for `E = U V` and `gᵀ = aᵀ V`, at most `2^d` of them. For each such
//! `k` and each `r`, `d` steps are peeled off (`R_r⁻¹ X_k`), and the
//! form is found when what is left is a rotation. crc32's byte update is
//! `T = (X_0x6DB88320 R_31)^8`, the only solution.
//!
//! **Its temporaries.** The control bit goes through a slot that the
//! contract makes 0 and the map leaves unchanged (an ancilla of the
//! lifter), and is cleared after each step. When a second such slot is
//! there, the mask is held in it for the whole form, loaded and unloaded
//! once (`^= k` at the start and at the end), so each step reads a
//! register, not a constant; both variants are candidates, and the
//! module's cost decides.
//!
//! **The check.** Every candidate's instructions are read back with the
//! region's own reading under the contract (`crate::region::meaning_under`)
//! and must give the region's map exactly; any other is dropped. Without
//! a contract no slot is clean, so this gives nothing: `recant ... --opt`
//! is unchanged.

use crate::emit;
use crate::gf2::{Affine, Mat32, compose32, identity32, rotation, rotl32};
use crate::region::{self, block32};
use crate::synth::{self, Estimate, Mask, Step};
use recant_mir::ir::Value;

/// The most masked steps the form takes (the masks tried for the last
/// step are at most `2^MAX_STEPS`).
pub const MAX_STEPS: usize = 12;

/// `T = (X_k R_r)^n R_q`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Factor {
    /// The masked steps.
    pub n: usize,
    /// Each step's rotation left, `1..32`.
    pub r: u32,
    /// Each step's mask (bit 31 is 0).
    pub k: u32,
    /// The rotation left first, `0..32`.
    pub q: u32,
}

/// The masked step `x ^= k * bit 31 of x` as a word map (`k`'s bit 31 is
/// 0).
pub fn masked(k: u32) -> Mat32 {
    std::array::from_fn(|r| match r != 31 && k >> r & 1 == 1 {
        true => 1 << r | 1 << 31,
        false => 1 << r,
    })
}

fn xor32(a: &Mat32, b: &Mat32) -> Mat32 {
    std::array::from_fn(|r| a[r] ^ b[r])
}

fn transpose32(a: &Mat32) -> Mat32 {
    std::array::from_fn(|j| (0..32).fold(0, |c, i| c | (a[i] >> j & 1) << i))
}

/// A basis of the span of `rows`.
fn basis(rows: impl IntoIterator<Item = u32>) -> Vec<u32> {
    let mut out: Vec<u32> = Vec::new();
    for v in rows {
        let v = out.iter().fold(v, |v, b| v.min(v ^ b));
        if v != 0 {
            out.push(v);
        }
    }
    out
}

fn rank(rows: impl IntoIterator<Item = u32>) -> usize {
    basis(rows).len()
}

/// `G ↦ R_r⁻¹ X_k G`: the last step of `G` peeled off.
fn peel(g: &Mat32, k: u32, r: u32) -> Mat32 {
    let h: Mat32 = std::array::from_fn(|i| g[i] ^ if k >> i & 1 == 1 { g[31] } else { 0 });
    std::array::from_fn(|i| h[(i + r as usize) % 32])
}

/// The masks `k` (bit 31 clear) whose step can be the last of `d` from
/// `R_q` to `t` (module documentation).
fn last_masks(t: &Mat32, q: &Mat32, d: usize) -> Vec<u32> {
    let e = xor32(t, q);
    let g = t[31];
    if rank(e.iter().copied().chain([g])) != d {
        return Vec::new();
    }
    let cols = basis(transpose32(&e));
    (1u32..1 << cols.len())
        .map(|b| {
            (0..cols.len())
                .filter(|i| b >> i & 1 == 1)
                .fold(0, |k, i| k ^ cols[i])
        })
        .filter(|k| k >> 31 & 1 == 0)
        .filter(|k| rank((0..32).map(|i| e[i] ^ if k >> i & 1 == 1 { g } else { 0 })) + 1 == d)
        .collect()
}

/// `t` as `(X_k R_r)^n R_q`, with one mask and one rotation for every
/// step and the fewest steps, if it is one; `None` for a rotation (no
/// step) and above [`MAX_STEPS`].
pub fn factor(t: &Mat32) -> Option<Factor> {
    let (d, q0) = (0..32).map(|q| (rank(xor32(t, &rotl32(q))), q)).min()?;
    if d == 0 || d > MAX_STEPS {
        return None;
    }
    for k in last_masks(t, &rotl32(q0), d) {
        for r in (1..32).rev() {
            let left = (0..d).fold(*t, |g, _| peel(&g, k, r));
            if let Some(q) = rotation(&left) {
                return Some(Factor { n: d, r, k, q });
            }
        }
    }
    None
}

impl Factor {
    /// The word map `T`.
    pub fn map(&self) -> Mat32 {
        let step = compose32(&masked(self.k), &rotl32(self.r));
        (0..self.n).fold(rotl32(self.q), |t, _| compose32(&step, &t))
    }

    /// `T⁻¹ = R_q⁻¹ (R_r⁻¹ X_k)^n` (`X_k` is its own inverse).
    pub fn inverse(&self) -> Mat32 {
        let back = compose32(&rotl32(32 - self.r), &masked(self.k));
        (0..self.n).fold(rotl32(32 - self.q), |t, _| compose32(&t, &back))
    }
}

/// Block `(i, j)` of `map` on the bits `zero[j]` does not make 0.
fn live(map: &Affine, zero: &[u32], i: usize, j: usize) -> Mat32 {
    block32(&map.m, i, j).map(|row| row & !zero[j])
}

/// Is slot `i` unchanged by `map` (on the bits it reads)?
fn unchanged(map: &Affine, zero: &[u32], i: usize) -> bool {
    let id = identity32().map(|row| row & !zero[i]);
    map.c.word(i) == 0
        && (0..zero.len()).all(|j| live(map, zero, i, j) == if i == j { id } else { [0; 32] })
}

/// The slots `map` changes, on the bits `zero` does not make 0 (a slot
/// that only gets a constant changes too: it is not clean).
pub fn changed(map: &Affine, zero: &[u32]) -> Vec<usize> {
    (0..zero.len())
        .filter(|i| !unchanged(map, zero, *i))
        .collect()
}

/// The cheapest word map on slot `j`'s word that agrees with `t` on the
/// bits `free` does not make 0: `t`, the identity, a rotation or a shift.
fn completed(t: &Mat32, free: u32, cost: &dyn Fn(&Mat32) -> u32) -> Mat32 {
    let left =
        |d: u32| -> Mat32 { std::array::from_fn(|r| (1u32 << r).checked_shr(d).unwrap_or(0)) };
    let right =
        |d: u32| -> Mat32 { std::array::from_fn(|r| (1u32 << r).checked_shl(d).unwrap_or(0)) };
    (1..32)
        .flat_map(|d| [rotl32(d), left(d), right(d)])
        .chain([identity32()])
        .filter(|s| (0..32).all(|r| s[r] & !free == t[r]))
        .fold(*t, |best, s| if cost(&s) < cost(&best) { s } else { best })
}

/// The candidates in the step form for `map` on its slots, whose start
/// bits `zero` are 0 (module documentation): the mask held in a clean
/// slot, when there is a second one, and the mask as a literal. Each is
/// checked against `map` exactly; none when the form does not fit.
pub fn steps(map: &Affine, zero: &[u32], est: Estimate) -> Vec<Vec<Step>> {
    let m = zero.len();
    let [x] = changed(map, zero)[..] else {
        return Vec::new();
    };
    let clean: Vec<usize> = (0..m).filter(|s| *s != x && zero[*s] == u32::MAX).collect();
    let Some(&temp) = clean.first() else {
        return Vec::new();
    };
    let invertible = |t: &Mat32| rank(t.iter().copied()) == 32;
    let maps: Vec<Mat32> = match zero[x] {
        0 => vec![live(map, zero, x, x)],
        u32::MAX => (0..m)
            .filter(|j| *j != x && zero[*j] == 0)
            .map(|j| live(map, zero, x, j))
            .filter(invertible)
            .collect(),
        _ => Vec::new(),
    };
    let mut out = Vec::new();
    for f in maps.iter().filter_map(factor) {
        let held = clean.get(1).map(|h| Mask::Slot(*h));
        for mask in held.into_iter().chain([Mask::Lit(f.k)]) {
            let s = form(map, zero, x, temp, mask, &f, est);
            if agrees(&s, map, zero) && !out.contains(&s) {
                out.push(s);
            }
        }
    }
    out
}

/// The steps of the form for `T = f` on slot `x`, folds placed by `est`.
fn form(
    map: &Affine,
    zero: &[u32],
    x: usize,
    temp: usize,
    mask: Mask,
    f: &Factor,
    est: Estimate,
) -> Vec<Step> {
    let inv = f.inverse();
    let xor = |terms: Vec<(usize, Mat32)>, k: u32| Step::Xor { slot: x, terms, k };
    let cost = |j: usize| move |t: &Mat32| est(&xor(vec![(j, *t)], 0));
    let (mut before, mut after) = (Vec::new(), Vec::new());
    for j in (0..zero.len()).filter(|j| *j != x) {
        let b = live(map, zero, x, j);
        if b == [0; 32] {
            continue;
        }
        let early = completed(&compose32(&inv, &b), zero[j], &cost(j));
        let late = completed(&b, zero[j], &cost(j));
        match cost(j)(&early) <= cost(j)(&late) {
            true => before.push(xor(vec![(j, early)], 0)),
            false => after.push(xor(vec![(j, late)], 0)),
        }
    }
    let c = map.c.word(x);
    let c_early = (0..32).fold(0u32, |a, r| a | ((inv[r] & c).count_ones() & 1) << r);
    match est(&xor(Vec::new(), c_early)) < est(&xor(Vec::new(), c)) {
        true => before.push(xor(Vec::new(), c_early)),
        false => after.push(xor(Vec::new(), c)),
    }
    let mut out = Vec::new();
    if let Mask::Slot(h) = mask {
        out.push(Step::Xor {
            slot: h,
            terms: Vec::new(),
            k: f.k,
        });
    }
    out.extend(synth::merge(before));
    let first = (f.q + f.r) % 32;
    for i in 0..f.n {
        let k = if i == 0 { first } else { f.r };
        if k != 0 {
            out.push(Step::Rot { slot: x, k });
        }
        out.push(Step::Masked {
            slot: x,
            temp,
            mask,
        });
    }
    out.extend(synth::merge(after));
    if let Mask::Slot(h) = mask {
        out.push(Step::Xor {
            slot: h,
            terms: Vec::new(),
            k: f.k,
        });
    }
    out
}

/// Do `steps`, read back with the region's reading under the contract
/// (`crate::region::meaning_under`), give `map` exactly?
pub fn agrees(steps: &[Step], map: &Affine, zero: &[u32]) -> bool {
    let inputs: Vec<Value> = (0..zero.len() as u32).map(Value).collect();
    let mut next = zero.len() as u32;
    let mut fresh = || {
        next += 1;
        Value(next)
    };
    let (code, ends) = emit::instrs(steps, &inputs, &mut fresh);
    region::meaning_under(&code, &inputs, &ends, zero).is_some_and(|got| got == *map)
}
