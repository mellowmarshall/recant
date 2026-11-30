//! ONNX Runtime 1.32.0's requantization (`recant_onnx::requant::requant`:
//! `round_half_even(f32(acc) · s) + zy`, clamped) on one PE, bit-exact over
//! a layer's whole reachable accumulator range, with the PISA-T operations
//! plus `MULHX`, in two compute–copy–uncompute stages.
//!
//! **The PE function.** For a tuple ([`OrtRequant`]) of a left shift ℓ, a
//! multiplier m (1 ≤ m < 2³¹) and r (1 ≤ r ≤ 31):
//! `clamp(rhe((acc << ℓ) · m / 2^(32 + r)) + zy, lo, 127)`, where rhe
//! rounds the exact rational half to even. With the 64-bit product
//! P = (hi, lo) from `MULHX` and `MAC`, rhe(P / 2^(32 + r)) =
//! floor((P + 2^(31 + r) − 1 + b) / 2^(32 + r)) for b = bit 32 + r of P
//! (bit r of hi); the add's carry out of lo is b | [lo ≠ 0], so the result
//! is (hi + 2^(r−1) − 1 + (b | [lo ≠ 0])) >> r, the arithmetic shift as
//! ((h ⊕ 2³¹) >> r) − 2³¹⁻ʳ. Stage 2 is the clamp of
//! [`super::requant`].
//!
//! **The solver.** [`solve`] finds a tuple that equals the golden on every
//! accumulator of [`acc_range`], or refuses by name ([`Refusal`]). Both
//! functions are monotone step functions of acc, so they are equal on the
//! range when they have the same 255 steps ([`thresholds_by`]): the PE output
//! must reach each step's value at its threshold and not one below it. For
//! x = m · 2^(ℓ − 32 − r) each such condition is a half-line on x with the
//! rational end (2n − 1) / 2a, open or closed by the parity of n (a tie
//! rounds to the even side). The solver intersects them exactly (i128),
//! takes the least exponent 32 + r − ℓ that holds an integer m in the
//! interval, then checks the tuple against the golden on every single
//! accumulator of the range. ORT's f32 product can round a value onto a
//! half-way point that the exact product misses (or the reverse); the
//! interval then excludes s itself and the tuple follows ORT, not the
//! real scale. When no x fits every condition, or none of the tuple's
//! form does, the layer is refused: nothing is approximated.
//!
//! **Any monotone step function.** [`solve_steps`] is the same solver over
//! any monotone int8 map of an i32 range (a pool's window sum, #48): its
//! thresholds come from [`thresholds_by`]. With `early` set the zero
//! point is added before the rounding, as `QLinearAveragePool` adds it in
//! `f32`: the PE adds `zy · 2^(32 + r)` to P (`zy << r` to hi), so the
//! result is `clamp(rhe((acc << ℓ) · m / 2^(32 + r) + zy), lo, 127)` and a
//! tie goes to the even output, not to the even step above `zy`.

use super::requant::{self, ACC, B, BIAS, KE, M, R};
use crate::alu::mulh;
use crate::op::{Op, Reg};
use crate::sched::bennett;
use recant_onnx::graph::QLayer;
use recant_onnx::requant::{QMAX, QMIN, acc_range, requant as golden, thresholds_by};

/// 2^(r−1) − 1 (parked).
pub(super) const KH: Reg = Reg::r(8);
/// `zy << r`, an early zero point (parked).
const ZH: Reg = Reg::r(29);
/// The stage's temporaries (zero before and after).
const T: [Reg; 8] = [
    Reg::r(19),
    Reg::r(20),
    Reg::r(21),
    Reg::r(22),
    Reg::r(23),
    Reg::r(24),
    Reg::r(25),
    Reg::r(26),
];

/// One exact PE requantization (module docs).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct OrtRequant {
    /// The left shift ℓ of the accumulator.
    pub shl: u8,
    /// The multiplier m, 1 ≤ m < 2³¹.
    pub m: u32,
    /// The shift r past the high word, 1 ≤ r ≤ 31.
    pub r: u8,
    /// The output zero point.
    pub zy: i32,
    /// The clamp's low end (zy under a `Relu`, else −128).
    pub lo: i32,
    /// The zero point is added before the rounding (module docs).
    pub early: bool,
    /// The accumulator range the tuple is proved on.
    pub range: (i32, i32),
}

/// Why a layer has no exact PE requantization.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Refusal {
    /// The importer's accumulator range refusal.
    Range(String),
    /// No real x fits every step: the step condition at accumulator `low`
    /// puts x above the bound that the one at `high` puts it below.
    Empty {
        /// The accumulator of the binding lower bound.
        low: i32,
        /// The accumulator of the binding upper bound.
        high: i32,
    },
    /// The interval is not empty, but no ℓ, m < 2³¹, r of the form fits
    /// it (the scale is too large or the interval too narrow).
    NoTuple {
        /// The least exponent tried.
        from: u32,
        /// The greatest.
        to: u32,
    },
    /// The exhaustive check found an accumulator where the tuple differs
    /// from the golden (a solver bug, never approximated).
    Mismatch {
        /// The accumulator.
        acc: i32,
        /// The golden.
        want: i32,
        /// The tuple's.
        got: i32,
    },
}

impl std::fmt::Display for Refusal {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Refusal::Range(why) => write!(f, "accumulator range refused: {why}"),
            Refusal::Empty { low, high } => write!(
                f,
                "no exact scale: the steps at accumulators {low} and {high} cross"
            ),
            Refusal::NoTuple { from, to } => {
                write!(f, "no PE tuple m / 2^E with E in {from}..={to} fits")
            }
            Refusal::Mismatch { acc, want, got } => {
                write!(f, "accumulator {acc}: golden {want}, PE {got}")
            }
        }
    }
}

/// x against `num / den` (den > 0), set by accumulator `at`.
#[derive(Clone, Copy, Debug)]
struct Bound {
    num: i128,
    den: i128,
    strict: bool,
    at: i32,
}

impl Bound {
    /// `num / den` against `o`'s.
    fn cmp(&self, o: &Bound) -> std::cmp::Ordering {
        (self.num * o.den).cmp(&(o.num * self.den))
    }
}

/// The interval of x, intersected one condition at a time.
struct Interval {
    lower: Bound,
    upper: Option<Bound>,
}

impl Interval {
    fn lower(&mut self, b: Bound) {
        use std::cmp::Ordering::*;
        match b.cmp(&self.lower) {
            Greater => self.lower = b,
            Equal if b.strict => self.lower.strict = true,
            _ => {}
        }
    }

    fn upper(&mut self, b: Bound) {
        use std::cmp::Ordering::*;
        match self.upper.map(|u| b.cmp(&u)) {
            None | Some(Less) => self.upper = Some(b),
            Some(Equal) if b.strict => self.upper = self.upper.map(|u| Bound { strict: true, ..u }),
            _ => {}
        }
    }

    /// Whether m / 2^e lies in the interval.
    fn holds(&self, m: i128, e: u32) -> bool {
        let p = 1i128 << e;
        let l = (m * self.lower.den).cmp(&(self.lower.num * p));
        let lower = l.is_gt() || (l.is_eq() && !self.lower.strict);
        let upper = self.upper.is_none_or(|u| {
            let c = (m * u.den).cmp(&(u.num * p));
            c.is_lt() || (c.is_eq() && !u.strict)
        });
        lower && upper
    }

    /// The least integer m with m / 2^e above the lower bound.
    fn least(&self, e: u32) -> i128 {
        let t = self.lower.num << e;
        let f = t.div_euclid(self.lower.den);
        match (t.rem_euclid(self.lower.den) == 0, self.lower.strict) {
            (true, false) => f,
            _ => f + 1,
        }
    }
}

/// Add the condition "the PE output at `a` is at least `want`" (or, when
/// `at_least` is false, below it) to `iv`.
fn condition(
    iv: &mut Interval,
    a: i32,
    want: i32,
    at_least: bool,
    (zy, lo, early): (i32, i32, bool),
) -> Result<(), Refusal> {
    let empty = Refusal::Empty { low: a, high: a };
    if want <= lo {
        return if at_least { Ok(()) } else { Err(empty) };
    }
    let n = i128::from(want - zy);
    if a == 0 {
        return if (n <= 0) == at_least {
            Ok(())
        } else {
            Err(empty)
        };
    }
    // a tie rounds to the even step: of rhe(a x), or of rhe(a x + zy)
    let even = if early { want % 2 == 0 } else { n % 2 == 0 };
    let (num, den) = match a > 0 {
        true => (2 * n - 1, 2 * i128::from(a)),
        false => (1 - 2 * n, -2 * i128::from(a)),
    };
    // rhe(a x) >= n: a x > n - 1/2, or a x = n - 1/2 with n even
    let b = |strict| Bound {
        num,
        den,
        strict,
        at: a,
    };
    match (a > 0, at_least) {
        (true, true) => iv.lower(b(!even)),
        (false, true) => iv.upper(b(!even)),
        (true, false) => iv.upper(b(even)),
        (false, false) => iv.lower(b(even)),
    }
    Ok(())
}

/// Find the exact tuple of layer `l` (index `index`, for the range
/// refusal), checked on every accumulator of its range (module docs).
pub fn solve(l: &QLayer, index: usize) -> Result<OrtRequant, Refusal> {
    let range = acc_range(l, index).map_err(|e| Refusal::Range(e.to_string()))?;
    let zy = l.zy.clamp(QMIN, QMAX);
    let lo = if l.relu { zy } else { QMIN };
    let g = |acc| golden(acc, l.s_f32, l.zy, l.relu);
    solve_steps(&g, range, (zy, lo, false))
}

/// Find the exact tuple of the monotone int8 map `g` on `[lo_acc,
/// hi_acc]` for the zero point `zy`, the clamp's low end `lo` and the
/// zero point's place (`early`), checked on every accumulator of the
/// range (module docs).
pub fn solve_steps(
    g: &dyn Fn(i32) -> i32,
    (lo_acc, hi_acc): (i32, i32),
    (zy, lo, early): (i32, i32, bool),
) -> Result<OrtRequant, Refusal> {
    if hi_acc == i32::MAX || lo_acc > hi_acc {
        return Err(Refusal::Range(format!("{lo_acc}..={hi_acc}")));
    }
    let mut iv = Interval {
        lower: Bound {
            num: 0,
            den: 1,
            strict: true,
            at: 0,
        },
        upper: None,
    };
    for (k, &t) in thresholds_by(g, (lo_acc, hi_acc)).iter().enumerate() {
        let want = QMIN + k as i32 + 1;
        if t > lo_acc && t != i32::MIN {
            condition(&mut iv, t - 1, want, false, (zy, lo, early))?;
        }
        if t <= hi_acc {
            condition(&mut iv, t.max(lo_acc), want, true, (zy, lo, early))?;
        }
    }
    if let Some(u) = iv.upper {
        let c = u.cmp(&iv.lower);
        if c.is_lt() || (c.is_eq() && (u.strict || iv.lower.strict)) {
            return Err(Refusal::Empty {
                low: iv.lower.at,
                high: u.at,
            });
        }
    }
    // the most left shift that keeps every (acc << ℓ) in i32
    let span = lo_acc.unsigned_abs().max(hi_acc.unsigned_abs());
    let max_shl = (span.leading_zeros().saturating_sub(1)).min(31);
    let from = 33 - max_shl;
    let tuple = (from..=63).find_map(|e| {
        let m = iv.least(e).max(1);
        (m < 1 << 31 && iv.holds(m, e)).then_some((e, m as u32))
    });
    let (e, m) = tuple.ok_or(Refusal::NoTuple { from, to: 63 })?;
    let shl = 33u32.saturating_sub(e);
    let t = OrtRequant {
        shl: shl as u8,
        m,
        r: (e + shl - 32) as u8,
        zy,
        lo,
        early,
        range: (lo_acc, hi_acc),
    };
    for acc in lo_acc..=hi_acc {
        let (want, got) = (g(acc), t.eval(acc));
        if want != got {
            return Err(Refusal::Mismatch { acc, want, got });
        }
    }
    Ok(t)
}

/// rhe(P / 2^(32 + r)) of the 64-bit P = (hi, lo), word for word as
/// [`round`] computes it (module docs).
pub(super) fn round_eval(hi: u32, lo: u32, r: u8) -> i32 {
    let (kh, ke) = ((1u32 << (r - 1)) - 1, 1u32 << (31 - r));
    let b = (hi << (31 - r)) >> 31;
    let h = hi.wrapping_add(kh).wrapping_add(b | u32::from(lo != 0));
    ((h ^ BIAS) >> r).wrapping_sub(ke) as i32
}

/// The operations of rhe((hi, lo) / 2^(32 + r)) into `q` (the last of the
/// zero temporaries `t1, b, nz, t, q`), with KH = 2^(r−1) − 1, KE =
/// 2^(31−r) and B = 2³¹ parked; hi ends as it began, the others are
/// garbage for a Bennett uncompute.
pub(super) fn round(hi: Reg, lo: Reg, r: u8, [t1, b, nz, t, q]: [Reg; 5]) -> Vec<Op> {
    vec![
        Op::Sllx {
            d: t1,
            a: hi,
            sh: 31 - r,
        },
        Op::Srlx {
            d: b,
            a: t1,
            sh: 31,
        },
        Op::Sltux {
            d: nz,
            a: Reg::ZERO,
            b: lo,
        },
        Op::Orx { d: t, a: b, b: nz },
        Op::Add { d: hi, s: KH },
        Op::Add { d: hi, s: t },
        Op::Xor { d: hi, s: B },
        Op::Srlx { d: q, a: hi, sh: r },
        Op::Xor { d: hi, s: B },
        Op::Sub { d: q, s: KE },
    ]
}

/// KH and KE of shift `r` (parked).
pub(super) fn round_registers(r: u8) -> [(Reg, u32, bool); 2] {
    [
        (KH, (1u32 << (r - 1)) - 1, true),
        (KE, 1u32 << (31 - r), true),
    ]
}

impl OrtRequant {
    /// `zy << r`, added to hi when the zero point is early.
    fn zh(&self) -> u32 {
        (self.zy as u32) << self.r
    }

    /// The zero point the clamp adds after the rounding.
    fn late_zy(&self) -> i32 {
        if self.early { 0 } else { self.zy }
    }

    /// The PE's result for `acc`, word for word as [`OrtRequant::ops`]
    /// computes it.
    pub fn eval(&self, acc: i32) -> i32 {
        let s = (acc as u32) << self.shl;
        let mut hi = mulh(s, self.m);
        if self.early {
            hi = hi.wrapping_add(self.zh());
        }
        let q = round_eval(hi, s.wrapping_mul(self.m), self.r);
        let z = self.late_zy();
        q.clamp(self.lo - z, QMAX - z) + z
    }

    /// The operations, stage order (not latency-padded): ACC in, OUT the
    /// sign-extended int8 result; R keeps the unclamped value.
    pub fn ops(&self) -> Vec<Op> {
        let [s, hi, lo, t1, b, nz, t, q] = T;
        let mut stage1 = vec![
            Op::Sllx {
                d: s,
                a: ACC,
                sh: self.shl,
            },
            Op::Mulhx { d: hi, a: s, b: M },
            Op::Mac { d: lo, a: s, b: M },
        ];
        if self.early {
            stage1.push(Op::Add { d: hi, s: ZH });
        }
        stage1.extend(round(hi, lo, self.r, [t1, b, nz, t, q]));
        let mut out = bennett(&stage1, &[Op::Xor { d: R, s: q }]);
        out.extend(requant::clamp());
        out
    }

    /// The constants (parked) and live initial values: (register, value,
    /// parked).
    pub fn registers(&self) -> Vec<(Reg, u32, bool)> {
        let mut out = vec![(M, self.m, true)];
        out.extend(round_registers(self.r));
        if self.early {
            out.push((ZH, self.zh(), true));
        }
        out.extend(requant::clamp_registers(self.lo, QMAX, self.late_zy()));
        out
    }
}
