//! Logarithmic-depth combinational 2LAL word circuits over [`Graph`]:
//! - [`add`]: ripple-carry for `width <= 4` (preserving the 2/4-bit SPICE
//!   kernels byte for byte) and Kogge-Stone parallel-prefix for `width > 4`
//!   (`7` gate levels at 32 bits, matching #20's prefix tree).
//! - [`is_zero`], [`equal`], and [`less_than`]: balanced `O(log W)` trees for
//!   logical NOT (`a == 0`), equality (`a == b`), and unsigned less-than
//!   (`a < b`), returning a 1-bit Boolean word in bit 0 with 0 in upper bits.

use crate::bits::{Word, ripple};
use crate::gates::{Bit, Graph};

/// Sum `x + y + cin` over `x.len()` bits (no carry out).
///
/// Uses [`ripple`] when `x.len() <= 4` and a Kogge-Stone parallel-prefix
/// adder with 1-gate `mux(p_hi, g_lo, g_hi)` prefix cells when `x.len() > 4`.
pub fn add(g: &mut Graph, x: &[Bit], y: &[Bit], cin: bool) -> Word {
    debug_assert_eq!(x.len(), y.len());
    let n = x.len();
    if n <= 4 {
        return ripple(g, x, y, cin);
    }
    let mut p0 = Vec::with_capacity(n);
    let mut g_cur = Vec::with_capacity(n - 1);
    let mut p_cur = Vec::with_capacity(n - 1);
    for i in 0..n {
        let pi = g.xor(x[i], y[i]);
        p0.push(pi);
        if i + 1 < n {
            let gi = if i == 0 && cin {
                g.or(x[0], y[0])
            } else {
                g.and(x[i], y[i])
            };
            g_cur.push(gi);
            p_cur.push(pi);
        }
    }
    let mut step = 1;
    while step < n - 1 {
        let mut g_next = g_cur.clone();
        let mut p_next = p_cur.clone();
        for i in step..(n - 1) {
            g_next[i] = g.mux(p_cur[i], g_cur[i - step], g_cur[i]);
            if i >= 2 * step {
                p_next[i] = g.and(p_cur[i], p_cur[i - step]);
            }
        }
        g_cur = g_next;
        p_cur = p_next;
        step <<= 1;
    }
    let mut out = Vec::with_capacity(n);
    out.push(if cin { !p0[0] } else { p0[0] });
    for i in 1..n {
        out.push(g.xor(p0[i], g_cur[i - 1]));
    }
    out
}

/// Balanced `O(log n)` binary OR tree over `bits`.
pub fn or_tree(g: &mut Graph, bits: &[Bit]) -> Bit {
    if bits.is_empty() {
        return Bit::Const(false);
    }
    let mut cur = bits.to_vec();
    while cur.len() > 1 {
        let mut next = Vec::with_capacity(cur.len().div_ceil(2));
        for pair in cur.chunks(2) {
            if pair.len() == 2 {
                next.push(g.or(pair[0], pair[1]));
            } else {
                next.push(pair[0]);
            }
        }
        cur = next;
    }
    cur[0]
}

fn bool_word(bit: Bit, width: usize) -> Word {
    let mut out = vec![Bit::Const(false); width];
    if width > 0 {
        out[0] = bit;
    }
    out
}

/// Logical NOT: `u32::from(a == 0)` in `a.len()` bits.
pub fn is_zero(g: &mut Graph, a: &[Bit]) -> Word {
    bool_word(!or_tree(g, a), a.len())
}

/// Equality: `u32::from(a == b)` in `a.len()` bits.
pub fn equal(g: &mut Graph, a: &[Bit], b: &[Bit]) -> Word {
    debug_assert_eq!(a.len(), b.len());
    let diffs: Vec<Bit> = a.iter().zip(b).map(|(&x, &y)| g.xor(x, y)).collect();
    bool_word(!or_tree(g, &diffs), a.len())
}

/// Unsigned less-than: `u32::from(a < b)` in `a.len()` bits via a balanced
/// `O(log n)` prefix-borrow tree using 1-gate `mux(p_hi, g_lo, g_hi)` cells.
pub fn less_than(g: &mut Graph, a: &[Bit], b: &[Bit]) -> Word {
    debug_assert_eq!(a.len(), b.len());
    let n = a.len();
    if n == 0 {
        return Vec::new();
    }
    if n == 1 {
        return vec![g.and(!a[0], b[0])];
    }
    let mut cur: Vec<(Bit, Bit)> = a
        .iter()
        .zip(b)
        .map(|(&ai, &bi)| (g.and(!ai, bi), !g.xor(ai, bi)))
        .collect();
    while cur.len() > 1 {
        let final_round = cur.len() == 2;
        let mut next = Vec::with_capacity(cur.len().div_ceil(2));
        for pair in cur.chunks(2) {
            if pair.len() == 2 {
                let (lo, hi) = (pair[0], pair[1]);
                let g_out = g.mux(hi.1, lo.0, hi.0);
                let p_out = if final_round {
                    Bit::Const(false)
                } else {
                    g.and(hi.1, lo.1)
                };
                next.push((g_out, p_out));
            } else {
                next.push(pair[0]);
            }
        }
        cur = next;
    }
    bool_word(cur[0].0, n)
}
