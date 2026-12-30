//! Logarithmic-depth combinational 2LAL word circuits over [`Graph`]:
//! - [`add`]: ripple-carry for `width <= 4` (preserving the 2/4-bit SPICE
//!   kernels byte for byte) and Kogge-Stone parallel-prefix for `width > 4`
//!   (`7` gate levels at 32 bits, matching #20's prefix tree).
//! - [`is_zero`], [`equal`], and [`less_than`]: balanced `O(log W)` trees for
//!   logical NOT (`a == 0`), equality (`a == b`), and unsigned less-than
//!   (`a < b`), returning a 1-bit Boolean word in bit 0 with 0 in upper bits.

use crate::bits::{Word, ripple};
use crate::gates::{Bit, Graph, MAX_NODES};

fn add_prefix(
    g: &mut Graph,
    x: &[Bit],
    y: &[Bit],
    cin: bool,
    p0: &mut [Bit],
    gp: &mut [(Bit, Bit)],
) -> Word {
    let n = x.len();
    let m = n - 1;
    let (mut cur, mut next) = gp.split_at_mut(m);
    for i in 0..n {
        let pi = g.xor(x[i], y[i]);
        p0[i] = pi;
        if i < m {
            let gi = if i == 0 && cin {
                g.or(x[0], y[0])
            } else {
                g.and(x[i], y[i])
            };
            cur[i] = (gi, pi);
        }
    }
    let mut step = 1;
    while step < m {
        next[..step].copy_from_slice(&cur[..step]);
        for i in step..m {
            let g_i = g.mux(cur[i].1, cur[i - step].0, cur[i].0);
            let p_i = if i >= 2 * step {
                g.and(cur[i].1, cur[i - step].1)
            } else {
                cur[i].1
            };
            next[i] = (g_i, p_i);
        }
        std::mem::swap(&mut cur, &mut next);
        step <<= 1;
    }
    let mut out = Vec::with_capacity(n);
    out.push(if cin { !p0[0] } else { p0[0] });
    for i in 1..n {
        out.push(g.xor(p0[i], cur[i - 1].0));
    }
    out
}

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
    if n <= 32 {
        let mut p0 = [Bit::Const(false); 32];
        let mut gp = [(Bit::Const(false), Bit::Const(false)); 62];
        add_prefix(g, x, y, cin, &mut p0[..n], &mut gp[..2 * (n - 1)])
    } else {
        let mut p0 = vec![Bit::Const(false); n];
        let mut gp = vec![(Bit::Const(false), Bit::Const(false)); 2 * (n - 1)];
        add_prefix(g, x, y, cin, &mut p0, &mut gp)
    }
}

fn or_tree_in_place(g: &mut Graph, buf: &mut [Bit]) -> Bit {
    let mut len = buf.len();
    while len > 1 {
        let pairs = len / 2;
        for i in 0..pairs {
            buf[i] = g.or(buf[2 * i], buf[2 * i + 1]);
        }
        if len & 1 == 1 {
            buf[pairs] = buf[len - 1];
        }
        len = len.div_ceil(2);
    }
    buf[0]
}

/// Balanced `O(log n)` binary OR tree over `bits`.
pub fn or_tree(g: &mut Graph, bits: &[Bit]) -> Bit {
    let n = bits.len();
    if n == 0 {
        return Bit::Const(false);
    }
    if n <= 32 {
        let mut buf = [Bit::Const(false); 32];
        buf[..n].copy_from_slice(bits);
        or_tree_in_place(g, &mut buf[..n])
    } else {
        let mut buf = bits.to_vec();
        or_tree_in_place(g, &mut buf)
    }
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
    let n = a.len();
    if n == 0 {
        return Vec::new();
    }
    let any = if n <= 32 {
        let mut diffs = [Bit::Const(false); 32];
        for ((dst, &x), &y) in diffs.iter_mut().zip(a).zip(b) {
            *dst = g.xor(x, y);
        }
        or_tree_in_place(g, &mut diffs[..n])
    } else {
        let mut diffs: Vec<Bit> = a.iter().zip(b).map(|(&x, &y)| g.xor(x, y)).collect();
        or_tree_in_place(g, &mut diffs)
    };
    bool_word(!any, n)
}

fn less_than_in_place(g: &mut Graph, buf: &mut [(Bit, Bit)]) -> Bit {
    let mut len = buf.len();
    while len > 1 {
        let final_round = len == 2;
        let pairs = len / 2;
        for i in 0..pairs {
            let (lo, hi) = (buf[2 * i], buf[2 * i + 1]);
            let g_out = g.mux(hi.1, lo.0, hi.0);
            let p_out = if final_round {
                Bit::Const(false)
            } else {
                g.and(hi.1, lo.1)
            };
            buf[i] = (g_out, p_out);
        }
        if len & 1 == 1 {
            buf[pairs] = buf[len - 1];
        }
        len = len.div_ceil(2);
    }
    buf[0].0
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
    let bit = if n <= 32 {
        let mut buf = [(Bit::Const(false), Bit::Const(false)); 32];
        for ((dst, &ai), &bi) in buf.iter_mut().zip(a).zip(b) {
            *dst = (g.and(!ai, bi), !g.xor(ai, bi));
        }
        less_than_in_place(g, &mut buf[..n])
    } else {
        let mut buf: Vec<(Bit, Bit)> = a
            .iter()
            .zip(b)
            .map(|(&ai, &bi)| (g.and(!ai, bi), !g.xor(ai, bi)))
            .collect();
        less_than_in_place(g, &mut buf)
    };
    bool_word(bit, n)
}

/// Modular product `(a * b) mod 2^n` over `n = a.len()` bits.
pub fn mul(g: &mut Graph, a: &[Bit], b: &[Bit]) -> Result<Word, String> {
    debug_assert_eq!(a.len(), b.len());
    let n = a.len();
    if n == 0 {
        return Ok(Vec::new());
    }
    if g.nodes.len() > MAX_NODES {
        return Err(format!("netlist exceeded {MAX_NODES} gate nodes"));
    }
    let active = |w: &[Bit]| w.iter().filter(|&&bit| bit != Bit::Const(false)).count();
    let (lhs, rhs) = if active(a) < active(b) {
        (b, a)
    } else {
        (a, b)
    };
    let mut acc: Option<Word> = None;
    for (k, &rk) in rhs.iter().enumerate() {
        if rk == Bit::Const(false) {
            continue;
        }
        let mut pp = vec![Bit::Const(false); n];
        for i in k..n {
            pp[i] = g.and(lhs[i - k], rk);
            if g.nodes.len() > MAX_NODES {
                return Err(format!("netlist exceeded {MAX_NODES} gate nodes"));
            }
        }
        if pp.iter().all(|&bit| bit == Bit::Const(false)) {
            continue;
        }
        acc = Some(match acc {
            None => pp,
            Some(cur) => add(g, &cur, &pp, false),
        });
        if g.nodes.len() > MAX_NODES {
            return Err(format!("netlist exceeded {MAX_NODES} gate nodes"));
        }
    }
    Ok(acc.unwrap_or_else(|| vec![Bit::Const(false); n]))
}
