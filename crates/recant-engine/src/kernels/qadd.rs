//! ONNX Runtime 1.32.0's residual `QLinearAdd` (`recant_onnx::residual::
//! QAdd::value`: `cvt(fma(a, r_a, fma(b, r_b, f)))` in `f32`, saturated
//! to int8) on one PE ([`super::lanes`], #48), bit-exact on every one of
//! the 65,536 int8 pairs, with the PISA-T operations plus `MULHX`.
//!
//! **The PE function.** For a tuple ([`AddTuple`]) of a left shift ℓ,
//! multipliers m_a, m_b (1 ≤ m < 2³¹), a 64-bit constant c and r (1 ≤ r
//! ≤ 31): `clamp(rhe(P / 2^(32 + r)), −128, 127)` with the 64-bit P =
//! (a << ℓ) · m_a + (b << ℓ) · m_b + c. The two products are (`MULHX`,
//! `MAC`) word pairs, summed with c with explicit carries (`SLTUX`);
//! the rounding is [`super::requant_ort`]'s, the clamp
//! [`super::requant`]'s with zero point 0 (c holds ORT's fixed part, the
//! output zero point included). One compute–copy–uncompute stage, then
//! the clamp; R keeps the unclamped value.
//!
//! **The solver.** [`solve`] puts both of ORT's `f32` ratios on one grid
//! 2^-E, E the greatest that keeps m_a and m_b below 2³¹ (exact while
//! the smaller ratio is within 2^7 of the larger: an `f32` has 24 bits;
//! else rounded, and the check below decides): L = a · m_a + b · m_b + C over 2^E must
//! round to each pair's golden y, so C lies in [(2y − 1) · 2^(E−1) −
//! a m_a − b m_b, (2y + 1) · 2^(E−1) − a m_a − b m_b], each end closed
//! when y is even (a tie rounds to it) and dropped at a clamped end. The
//! solver intersects all 65,536 intervals exactly (i128) and takes the
//! middle integer; ORT's two `f32` roundings move its output off the
//! exact rational sum on a few pairs, and the interval follows ORT there,
//! not the real ratios. Then it checks the tuple against the golden on
//! every pair. No C, or one differing pair, refuses the `Add` by name.

use super::lanes::{Lane, TAPS};
use super::requant::{self, M, R};
use super::requant_ort::{round, round_eval, round_registers};
use super::{KernelError, word8};
use crate::alu::mulh;
use crate::op::{Op, Reg};
use crate::sched::bennett;
use recant_onnx::requant::{QMAX, QMIN};
use recant_onnx::residual::QAdd;

// taps 0 and 1 only, so the other tap registers are free
const MB: Reg = Reg::r(6);
const CL: Reg = Reg::r(7);
const CH: Reg = Reg::r(13);
/// The stage's temporaries (zero before and after).
const T: [Reg; 13] = [
    Reg::r(19),
    Reg::r(20),
    Reg::r(21),
    Reg::r(22),
    Reg::r(23),
    Reg::r(24),
    Reg::r(25),
    Reg::r(26),
    Reg::r(14),
    Reg::r(15),
    Reg::r(16),
    Reg::r(27),
    Reg::r(28),
];

/// One exact PE residual `Add` (module docs).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct AddTuple {
    /// The left shift ℓ of both inputs.
    pub shl: u8,
    /// The first input's multiplier m_a.
    pub ma: u32,
    /// The second input's multiplier m_b.
    pub mb: u32,
    /// The constant c of P.
    pub c: i64,
    /// The shift r past the high word.
    pub r: u8,
}

/// Why an `Add` has no exact PE tuple.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum AddRefusal {
    /// A ratio is not finite and positive, or too small for the grid.
    Ratio(String),
    /// No constant fits: the pair `low`'s lower bound passes the pair
    /// `high`'s upper bound.
    NoConstant {
        /// The pair (a, b) of the binding lower bound.
        low: (i32, i32),
        /// The pair of the binding upper bound.
        high: (i32, i32),
    },
    /// The exhaustive check found a pair where the tuple differs.
    Mismatch {
        /// The pair (a, b).
        pair: (i32, i32),
        /// The golden.
        want: i32,
        /// The tuple's.
        got: i32,
    },
}

impl std::fmt::Display for AddRefusal {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            AddRefusal::Ratio(why) => write!(f, "no PE grid: {why}"),
            AddRefusal::NoConstant { low, high } => write!(
                f,
                "no exact constant: the pairs {low:?} and {high:?} cross on the f32 ratios' grid"
            ),
            AddRefusal::Mismatch { pair, want, got } => {
                write!(f, "pair {pair:?}: golden {want}, PE {got}")
            }
        }
    }
}

/// Every int8 pair (a, b) with its golden.
fn pairs(add: &QAdd) -> impl Iterator<Item = (i32, i32, i32)> + '_ {
    (QMIN..=QMAX).flat_map(move |a| (QMIN..=QMAX).map(move |b| (a, b, add.value(a, b))))
}

/// Find the exact tuple of `add`, checked on all 65,536 pairs (module docs).
pub fn solve(add: &QAdd) -> Result<AddTuple, AddRefusal> {
    let [(_, pa), (_, pb)] = add.inputs;
    let ratios = [pa.scale / add.y.scale, pb.scale / add.y.scale];
    if !ratios.iter().all(|r| r.is_finite() && *r > 0.0) {
        return Err(AddRefusal::Ratio(format!("ratios {ratios:?}")));
    }
    // the greatest E with both m = rnd(ratio · 2^E) below 2^31
    let top = ratios.iter().map(|r| r.log2().floor() as i32).max();
    let grid = |e: i32| ratios.map(|r| (f64::from(r) * 2f64.powi(e)).round() as i128);
    let mut e = 30 - top.unwrap_or(0);
    if grid(e).iter().any(|&m| m >= 1 << 31) {
        e -= 1;
    }
    let m = grid(e);
    if !(10..=63).contains(&e) || m.iter().any(|m| !(1..1 << 31).contains(m)) {
        return Err(AddRefusal::Ratio(format!("grid 2^-{e}, multipliers {m:?}")));
    }
    let half = 1i128 << (e - 1);
    let (mut low, mut high) = ((i128::MIN, (0, 0)), (i128::MAX, (0, 0)));
    for (a, b, y) in pairs(add) {
        let base = i128::from(a) * m[0] + i128::from(b) * m[1];
        let odd = i128::from(y & 1);
        if y > QMIN {
            let l = (2 * i128::from(y) - 1) * half - base + odd;
            if l > low.0 {
                low = (l, (a, b));
            }
        }
        if y < QMAX {
            let h = (2 * i128::from(y) + 1) * half - base - odd;
            if h < high.0 {
                high = (h, (a, b));
            }
        }
    }
    if low.0 > high.0 {
        return Err(AddRefusal::NoConstant {
            low: low.1,
            high: high.1,
        });
    }
    let (shl, r) = match e >= 33 {
        true => (0, e - 32),
        false => (33 - e, 1),
    };
    let c = (low.0.max(-(1 << 62)) + high.0.min(1 << 62)) / 2;
    let t = AddTuple {
        shl: shl as u8,
        ma: m[0] as u32,
        mb: m[1] as u32,
        c: i64::try_from(c << shl).map_err(|_| AddRefusal::Ratio(format!("constant {c}")))?,
        r: r as u8,
    };
    for (a, b, want) in pairs(add) {
        let got = t.eval(a, b);
        if got != want {
            return Err(AddRefusal::Mismatch {
                pair: (a, b),
                want,
                got,
            });
        }
    }
    Ok(t)
}

impl AddTuple {
    /// The PE's result for the pair (a, b), word for word as
    /// [`AddTuple::ops`] computes it.
    pub fn eval(&self, a: i32, b: i32) -> i32 {
        let (sa, sb) = ((a as u32) << self.shl, (b as u32) << self.shl);
        let (cl, ch) = (self.c as u32, (self.c >> 32) as u32);
        let (la, lb) = (sa.wrapping_mul(self.ma), sb.wrapping_mul(self.mb));
        let lo = la.wrapping_add(lb);
        let lo2 = lo.wrapping_add(cl);
        let hi = mulh(sa, self.ma)
            .wrapping_add(u32::from(lo < lb))
            .wrapping_add(mulh(sb, self.mb))
            .wrapping_add(u32::from(lo2 < cl))
            .wrapping_add(ch);
        round_eval(hi, lo2, self.r).clamp(QMIN, QMAX)
    }

    /// The operations (not latency-padded): taps 0 and 1 are a and b,
    /// OUT the sign-extended int8 result.
    pub fn ops(&self) -> Vec<Op> {
        let [sa, sb, hi, lo, h2, l2, c1, c2, rt @ ..] = T;
        let (a, b, sh) = (TAPS[0], TAPS[1], self.shl);
        let mut stage = vec![
            Op::Sllx { d: sa, a, sh },
            Op::Sllx { d: sb, a: b, sh },
            Op::Mulhx { d: hi, a: sa, b: M },
            Op::Mac { d: lo, a: sa, b: M },
            Op::Mulhx {
                d: h2,
                a: sb,
                b: MB,
            },
            Op::Mac {
                d: l2,
                a: sb,
                b: MB,
            },
            Op::Add { d: lo, s: l2 },
            Op::Sltux {
                d: c1,
                a: lo,
                b: l2,
            },
            Op::Add { d: hi, s: c1 },
            Op::Add { d: hi, s: h2 },
            Op::Add { d: lo, s: CL },
            Op::Sltux {
                d: c2,
                a: lo,
                b: CL,
            },
            Op::Add { d: hi, s: c2 },
            Op::Add { d: hi, s: CH },
        ];
        stage.extend(round(hi, lo, self.r, rt));
        let mut out = bennett(&stage, &[Op::Xor { d: R, s: rt[4] }]);
        out.extend(requant::clamp());
        out
    }

    /// The constants (parked) and live initial values: (register, value,
    /// parked).
    pub fn registers(&self) -> Vec<(Reg, u32, bool)> {
        let mut out = vec![
            (M, self.ma, true),
            (MB, self.mb, true),
            (CL, self.c as u32, true),
            (CH, (self.c >> 32) as u32, true),
        ];
        out.extend(round_registers(self.r));
        out.extend(requant::clamp_registers(QMIN, QMAX, 0));
        out
    }

    /// The lane of the pair (a, b).
    pub fn lane(&self, a: i32, b: i32) -> Result<Lane, KernelError> {
        let word = |v: i32| {
            i8::try_from(v)
                .map(word8)
                .map_err(|_| KernelError::Map(format!("input {v} is not int8")))
        };
        Ok(Lane {
            taps: vec![word(a)?, word(b)?],
            ops: self.ops(),
            registers: self.registers(),
        })
    }
}
