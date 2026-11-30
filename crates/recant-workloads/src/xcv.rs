//! CORE-V SIMD paths of the Q15 FIR, the Q15 FFT and the INT8 GEMM and
//! convolution, for Baseline B (#49): OpenHW CV32E40P v2 with
//! `COREV_PULP=1`. Built only with the `xcv` feature on `riscv32` (the
//! Baseline B firmware); the host golden models and Baseline A never
//! build it.
//!
//! Each path gives the golden model's exact bits or declines (`None`),
//! and the golden function then runs its own code. A path declines when
//! its 32-bit or 16-bit arithmetic could differ from the golden
//! definition; the conditions below are checked on every call.
//!
//! - [`fir_filter`]: `cv.sdotsp.h`, two Q15 products per instruction,
//!   accumulated in an `i32` that wraps. The exact sum has magnitude at
//!   most Σ|h|·2^15, so it fits when Σ|h| ≤ [`FIR_MAX_ABS_TAPS`].
//! - [`fft_q15`]: `cv.cplxmul.r` and `cv.cplxmul.i` give the packed
//!   q⁺ = ⌊b·w / 2^15⌋ and q⁻ = ⌊b·(−w) / 2^15⌋ of a butterfly (−w by
//!   `cv.sub.h` once per twiddle); `cv.add.h` forms a + 1 + q±, and
//!   `cv.sra.sci.h` halves it. For an integer a and t = ±b·w,
//!   ⌊(a·2^15 + t + 2^15) / 2^16⌋ = ⌊(a + 1 + ⌊t / 2^15⌋) / 2⌋ (the
//!   remainder of t / 2^15 adds less than ½ to an integer or a half), so
//!   the result is the golden rounding; it needs |a| + |q±| + 1 ≤ 2^15 − 1
//!   and no saturation. With every value's modulus at most M, |q±| ≤
//!   M + 1, and a stage adds at most √2/2 to M (its rounding; the exact
//!   scaled butterfly does not grow a modulus). Inputs with every
//!   component at most [`FFT_MAX_COMPONENT`] have M ≤ 16 369 + 11·√2/2 <
//!   16 377 before the last of up to 12 stages, so 2M + 3 < 2^15: every
//!   sum fits and no output saturates.
//! - [`accumulate`] and [`conv2d_acc`]: `cv.sdotsp.b`, four int8 products
//!   per instruction, on raw operands: Σ(a − Z_a)(w − Z_w) = Σa·w −
//!   Z_w·Σa − Z_a·Σw + K·Z_a·Z_w, all in a wrapping `i32`. The identity
//!   holds modulo 2^32, so the result is exact whenever the exact value
//!   fits; it does when |bias| + K·255² ≤ `i32::MAX`, else the path
//!   declines (and the golden model refuses an out-of-range accumulator).
//!
//! Word loads may be misaligned: CV32E40P splits them in hardware.
#![allow(unsafe_code)] // inline assembly and word loads within slices

use alloc::vec;
use alloc::vec::Vec;
use core::arch::asm;

use crate::fft::{Cq15, MAX_LEN, twiddle_q15};
use crate::fir::round_sat_q15;
use crate::qconv::{Conv2dParams, Filter, QTensor};
use crate::qgemm::QMatrix;

/// The largest Σ|h| whose Q15 dot products fit an `i32` (module docs).
pub const FIR_MAX_ABS_TAPS: u32 = 65_535;

/// The largest |re| and |im| of an FFT input for the SIMD path (module
/// docs): 11 574·√2 < 16 369.
pub const FFT_MAX_COMPONENT: i16 = 11_574;

/// The largest |a − Z_a|·|w − Z_w| of an int8 product.
const MAX_PRODUCT: i64 = 255 * 255;

/// The word at `p`: four bytes or two halves, little-endian.
///
/// # Safety
///
/// `p..p + 4` is within one slice.
unsafe fn load(p: *const u8) -> u32 {
    let v: u32;
    // SAFETY: the caller's range is readable; CV32E40P loads a misaligned
    // word in two bus accesses.
    unsafe {
        asm!("lw {v}, 0({p})", v = out(reg) v, p = in(reg) p, options(pure, readonly, nostack))
    };
    v
}

/// `acc` + the dot product of the four signed bytes of `x` and `y`.
fn sdotsp_b(acc: i32, x: u32, y: u32) -> i32 {
    let mut acc = acc;
    // SAFETY: register arithmetic only.
    unsafe {
        asm!(
            ".option push", ".option arch, +xcvsimd",
            "cv.sdotsp.b {acc}, {x}, {y}",
            ".option pop",
            acc = inout(reg) acc, x = in(reg) x, y = in(reg) y,
            options(pure, nomem, nostack),
        )
    };
    acc
}

/// `acc` + the dot product of the two signed halves of `x` and `y`.
fn sdotsp_h(acc: i32, x: u32, y: u32) -> i32 {
    let mut acc = acc;
    // SAFETY: register arithmetic only.
    unsafe {
        asm!(
            ".option push", ".option arch, +xcvsimd",
            "cv.sdotsp.h {acc}, {x}, {y}",
            ".option pop",
            acc = inout(reg) acc, x = in(reg) x, y = in(reg) y,
            options(pure, nomem, nostack),
        )
    };
    acc
}

/// The packed bytes of 0x01 (a byte sum as a dot product).
const ONES: u32 = 0x0101_0101;

/// Σ a[i]·w[i] over two int8 slices of one length, wrapping.
fn dot_i8(a: &[i8], w: &[i8]) -> i32 {
    debug_assert_eq!(a.len(), w.len());
    let words = a.len() / 4;
    let mut dot = 0i32;
    for k in 0..words {
        // SAFETY: 4k + 4 ≤ len for both slices.
        let (x, y) = unsafe {
            (
                load(a.as_ptr().add(4 * k).cast()),
                load(w.as_ptr().add(4 * k).cast()),
            )
        };
        dot = sdotsp_b(dot, x, y);
    }
    (4 * words..a.len()).fold(dot, |d, k| {
        d.wrapping_add(i32::from(a[k]) * i32::from(w[k]))
    })
}

/// Σ a[i] over an int8 slice, wrapping.
fn sum_i8(a: &[i8]) -> i32 {
    let words = a.len() / 4;
    let mut sum = 0i32;
    for k in 0..words {
        // SAFETY: 4k + 4 ≤ len.
        sum = sdotsp_b(sum, unsafe { load(a.as_ptr().add(4 * k).cast()) }, ONES);
    }
    a[4 * words..]
        .iter()
        .fold(sum, |s, &v| s.wrapping_add(i32::from(v)))
}

/// Whether |bias| + K·255² fits an `i32` for every bias (module docs).
fn fits(bias: &[i32], k: usize) -> bool {
    let products = (k as i64).saturating_mul(MAX_PRODUCT);
    bias.iter()
        .all(|&b| i64::from(b).abs().saturating_add(products) <= i64::from(i32::MAX))
}

/// Row `i` of a matrix of `k` columns.
fn row<'a>(m: &QMatrix<'a>, i: usize, k: usize) -> &'a [i8] {
    &m.data[i * k..(i + 1) * k]
}

/// `qgemm::accumulate` with `cv.sdotsp.b` (module docs); `None` if the
/// accumulator could leave the `i32` range. The shapes are checked by
/// the caller.
pub fn accumulate(a: &QMatrix, w: &QMatrix, bias: &[i32]) -> Option<Vec<i32>> {
    let k = a.cols;
    if !fits(bias, k) {
        return None;
    }
    let (za, zw) = (i32::from(a.zero_point), i32::from(w.zero_point));
    let w_sums: Vec<i32> = (0..w.rows).map(|j| sum_i8(row(w, j, k))).collect();
    let zz = (k as i32).wrapping_mul(za).wrapping_mul(zw);
    let mut out = Vec::with_capacity(a.rows * w.rows);
    for i in 0..a.rows {
        let ai = row(a, i, k);
        let a_sum = sum_i8(ai);
        for (j, &b) in bias.iter().enumerate() {
            let dot = dot_i8(ai, row(w, j, k));
            out.push(
                b.wrapping_add(dot)
                    .wrapping_sub(zw.wrapping_mul(a_sum))
                    .wrapping_sub(za.wrapping_mul(w_sums[j]))
                    .wrapping_add(zz),
            );
        }
    }
    Some(out)
}

/// The direct convolution's accumulators, in output order (NHWC), with
/// `cv.sdotsp.b` (module docs): each kernel row's in-image taps are one
/// contiguous run of input and filter bytes, and a padded tap adds
/// exactly 0. The term Z_a·Σw of a run depends on the output column only
/// through its in-image taps j0..j1, so it is summed once per (j0..j1, o,
/// i) for each distinct j0..j1 before the loop, not once per output
/// pixel; the rows in the image (i0..i1) depend only on the output row.
/// `None` if an accumulator could leave the `i32` range or the kernel has
/// no row. The shapes are checked by the caller.
pub fn conv2d_acc(
    input: &QTensor,
    filter: &Filter,
    bias: &[i32],
    p: &Conv2dParams,
) -> Option<Vec<i32>> {
    let [batch, h, w, cin] = input.shape;
    let [cout, kh, kw, _] = filter.shape;
    if kh == 0 || !fits(bias, kh * kw * cin) {
        return None;
    }
    let [ho, wo] = p.output_size(h, w, kh, kw);
    let zp = i32::from(input.zero_point);
    // the in-image taps j0..j1 of every output column
    let taps = |x: usize| {
        let x0 = (x * p.stride[1]) as isize - p.pad[2] as isize;
        let j0 = ((-x0).max(0) as usize).min(kw);
        let j1 = ((w as isize - x0).min(kw as isize)).max(j0 as isize) as usize;
        (x0, j0, j1)
    };
    let mut spans: Vec<(usize, usize)> = (0..wo).map(|x| (taps(x).1, taps(x).2)).collect();
    spans.sort_unstable();
    spans.dedup();
    // Z_a·Σw per (span, o, i), and each column's taps and span
    let zw: Vec<i32> = spans
        .iter()
        .flat_map(|&(j0, j1)| {
            (0..cout * kh).map(move |oi| {
                if j0 == j1 {
                    return 0;
                }
                let f = (oi * kw + j0) * cin;
                zp.wrapping_mul(sum_i8(&filter.data[f..f + (j1 - j0) * cin]))
            })
        })
        .collect();
    let cols: Vec<(isize, usize, usize, &[i32])> = (0..wo)
        .map(|x| {
            let (x0, j0, j1) = taps(x);
            let s = spans.partition_point(|&t| t < (j0, j1)) * cout * kh;
            (x0, j0, j1, &zw[s..s + cout * kh])
        })
        .collect();
    let mut out = Vec::with_capacity(batch * ho * wo * cout);
    for b in 0..batch {
        for y in 0..ho {
            // the kernel rows i0..i1 in the image
            let y0 = (y * p.stride[0]) as isize - p.pad[0] as isize;
            let i0 = ((-y0).max(0) as usize).min(kh);
            let i1 = ((h as isize - y0).min(kh as isize)).max(i0 as isize) as usize;
            for &(x0, j0, j1, zw_x) in &cols {
                if j0 == j1 {
                    out.extend_from_slice(bias);
                    continue;
                }
                let n = (j1 - j0) * cin;
                for ((o, &bias_o), zw_o) in bias.iter().enumerate().zip(zw_x.chunks_exact(kh)) {
                    let mut acc = bias_o;
                    for (i, &zwi) in (i0..i1).zip(&zw_o[i0..i1]) {
                        let iy = (y0 + i as isize) as usize;
                        let src = ((b * h + iy) * w + (x0 + j0 as isize) as usize) * cin;
                        let f = ((o * kh + i) * kw + j0) * cin;
                        let dot = dot_i8(&input.data[src..src + n], &filter.data[f..f + n]);
                        acc = acc.wrapping_add(dot).wrapping_sub(zwi);
                    }
                    out.push(acc);
                }
            }
        }
    }
    Some(out)
}

/// `fir::filter` with `cv.sdotsp.h` (module docs); `None` if Σ|h| is
/// above [`FIR_MAX_ABS_TAPS`]. With T taps rounded up to an even T₂, x is
/// padded with T₂ − 1 leading zeros (xp) and the taps reversed (hr), so
/// y[n] = Σ_j hr[j]·xp[n + j], two taps per word.
pub fn fir_filter(taps: &[i16], x: &[i16]) -> Option<Vec<i16>> {
    let abs: u32 = taps.iter().map(|&h| u32::from(h.unsigned_abs())).sum();
    if abs > FIR_MAX_ABS_TAPS {
        return None;
    }
    let t2 = taps.len().div_ceil(2) * 2;
    let mut hr = vec![0i16; t2];
    for (k, &h) in taps.iter().enumerate() {
        hr[t2 - 1 - k] = h;
    }
    let mut xp = vec![0i16; t2 - 1 + x.len()];
    xp[t2 - 1..].copy_from_slice(x);
    let hr_words: Vec<u32> = hr
        .chunks(2)
        .map(|c| u32::from(c[0] as u16) | (u32::from(c[1] as u16) << 16))
        .collect();
    Some(
        (0..x.len())
            .map(|n| {
                let acc = hr_words.iter().enumerate().fold(0i32, |acc, (m, &h)| {
                    // SAFETY: n + 2m + 1 ≤ n + T₂ − 1 < xp.len().
                    let xw = unsafe { load(xp.as_ptr().add(n + 2 * m).cast()) };
                    sdotsp_h(acc, xw, h)
                });
                round_sat_q15(i64::from(acc))
            })
            .collect(),
    )
}

/// (re, im) packed: re in the low half.
fn pack(c: Cq15) -> u32 {
    u32::from(c.re as u16) | (u32::from(c.im as u16) << 16)
}

fn unpack(v: u32) -> Cq15 {
    Cq15 {
        re: v as u16 as i16,
        im: (v >> 16) as u16 as i16,
    }
}

/// −w per half (`cv.sub.h` from zero); a twiddle half is never −2^15.
fn neg_h(w: u32) -> u32 {
    let nw: u32;
    // SAFETY: register arithmetic only.
    unsafe {
        asm!(
            ".option push", ".option arch, +xcvsimd",
            "cv.sub.h {nw}, zero, {w}",
            ".option pop",
            nw = out(reg) nw, w = in(reg) w,
            options(pure, nomem, nostack),
        )
    };
    nw
}

/// `a + 1 + ⌊b·w / 2^15⌋`, halved, per half (`cv.cplxmul.r` and `.i`
/// write the low and the high half of q).
fn half_sum(a1: u32, b: u32, w: u32) -> u32 {
    let out: u32;
    // SAFETY: register arithmetic only.
    unsafe {
        asm!(
            ".option push", ".option arch, +xcvsimd",
            "cv.cplxmul.r {q}, {b}, {w}",
            "cv.cplxmul.i {q}, {b}, {w}",
            "cv.add.h {q}, {a1}, {q}",
            "cv.sra.sci.h {out}, {q}, 1",
            ".option pop",
            q = inout(reg) 0u32 => _, b = in(reg) b, w = in(reg) w, a1 = in(reg) a1,
            out = out(reg) out,
            options(pure, nomem, nostack),
        )
    };
    out
}

/// One butterfly on packed values (module docs): (⌊(a + 1 + q⁺)/2⌋,
/// ⌊(a + 1 + q⁻)/2⌋) per half, with the twiddle `w` and its negation `nw`.
fn butterfly(a: u32, b: u32, w: u32, nw: u32) -> (u32, u32) {
    let a1: u32;
    // SAFETY: register arithmetic only.
    unsafe {
        asm!(
            ".option push", ".option arch, +xcvsimd",
            "cv.add.sci.h {a1}, {a}, 1",
            ".option pop",
            a1 = out(reg) a1, a = in(reg) a,
            options(pure, nomem, nostack),
        )
    };
    (half_sum(a1, b, w), half_sum(a1, b, nw))
}

/// `fft::fft_q15` (`inverse` false) or `fft::ifft_q15` (true) with the
/// CORE-V complex instructions (module docs); `None` if a component is
/// above [`FFT_MAX_COMPONENT`] in magnitude or the length is not one of
/// the golden model's (which then refuses it). The stages are the golden
/// model's.
pub fn fft_q15(x: &[Cq15], inverse: bool) -> Option<Vec<Cq15>> {
    let bound = FFT_MAX_COMPONENT.unsigned_abs();
    if !x.len().is_power_of_two() || x.len() > MAX_LEN {
        return None;
    }
    if x.iter()
        .any(|c| c.re.unsigned_abs() > bound || c.im.unsigned_abs() > bound)
    {
        return None;
    }
    let n = x.len();
    let bits = n.trailing_zeros();
    let mut v: Vec<u32> = (0..n)
        .map(|i| {
            let j = if bits == 0 {
                0
            } else {
                i.reverse_bits() >> (usize::BITS - bits)
            };
            pack(x[j])
        })
        .collect();
    let mut len = 2;
    while len <= n {
        let half = len / 2;
        for j in 0..half {
            let (c, s) = twiddle_q15(j * (MAX_LEN / len));
            let w = pack(Cq15 {
                re: c,
                im: if inverse { s } else { -s },
            });
            let nw = neg_h(w);
            for start in (0..n).step_by(len) {
                let (top, bottom) = butterfly(v[start + j], v[start + j + half], w, nw);
                v[start + j] = top;
                v[start + j + half] = bottom;
            }
        }
        len *= 2;
    }
    Some(v.into_iter().map(unpack).collect())
}
