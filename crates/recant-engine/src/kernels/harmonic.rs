//! The IEEE 519 harmonic detector of `recant_workloads::harmonic` (#45)
//! on the array, as two runs of [`super::lanes`]:
//!
//! 1. **Powers.** One lane per bin h·k1 (h = 1..=H), taps (re, im) as
//!    sign-extended words: OUT += re·re, then OUT += im·im (`MAC`). Each
//!    square is at most 2^30 and their sum at most 2^31, so the low 32
//!    bits are P_h exactly; there is no temporary.
//! 2. **Decision.** One lane whose taps are P_1..=P_H (the first run's
//!    outputs) and whose OUT is the flags word
//!    (`recant_workloads::harmonic::Detection::flags`), every comparison
//!    exact in 64 bits on 32-bit words:
//!
//!    - an unsigned 32 × 16-bit product (hi, lo) = x·c ([`mul64`]): lo by
//!      `MAC`, hi by `MULHX` (the signed high half) plus c·(x >> 31),
//!      the correction from signed to unsigned (c < 2^31);
//!    - den·P > num·P_1 as A > B on (hi, lo) pairs: with b = [B_lo <u
//!      A_lo] (`SLTUX`), A > B exactly when B_hi <u A_hi + b (A_hi + b
//!      cannot wrap: A_hi < 2^21);
//!    - P_H = Σ P_h in (hi, lo) with a carry c = [lo <u P_h] after each
//!      add, added to hi and cleared by the same `SLTUX` again.
//!
//!    Each harmonic's comparison is its own compute–copy–uncompute
//!    (copy: FLAGS ^= t << h), so its temporaries are free for the next;
//!    the whole decision is one more (copy: OUT ^= FLAGS). Every
//!    temporary, FLAGS included, ends at 0: only the taps and the parked
//!    limits stay set.

use recant_workloads::fft::Cq15;
use recant_workloads::harmonic::{Limits, Ratio};

use super::lanes::{Lane, TAPS};
use super::requant::OUT;
use super::{KernelError, word16};
use crate::op::{Op, Reg};
use crate::sched::bennett;

/// The parked limits: individual num, den; THD num, den.
pub const LIMITS: [Reg; 4] = [Reg::r(29), Reg::r(30), Reg::r(4), Reg::r(5)];

/// The flags word before its copy to OUT.
pub const FLAGS: Reg = Reg::r(8);

/// The temporaries: num·P_1 at the individual limit (lo, hi), at the THD
/// limit (lo, hi), P_H (lo, hi), a product (lo, hi), the sign bit, the
/// borrow, the trip and the carry. None is a tap, OUT or a limit.
const TEMPS: [Reg; 14] = [
    Reg::r(9),
    Reg::r(10),
    Reg::r(11),
    Reg::r(12),
    Reg::r(17),
    Reg::r(18),
    Reg::r(19),
    Reg::r(20),
    Reg::r(21),
    Reg::r(22),
    Reg::r(23),
    Reg::r(24),
    Reg::r(25),
    Reg::r(26),
];

/// The most harmonics of a decision, fundamental included: one tap each.
pub const MAX_HARMONICS: usize = TAPS.len();

/// The lane of bin `c`'s power (module docs, run 1).
pub fn power_lane(c: Cq15) -> Lane {
    let [re, im] = [TAPS[0], TAPS[1]];
    Lane {
        taps: vec![word16(c.re), word16(c.im)],
        ops: vec![
            Op::Mac {
                d: OUT,
                a: re,
                b: re,
            },
            Op::Mac {
                d: OUT,
                a: im,
                b: im,
            },
        ],
        registers: Vec::new(),
    }
}

/// (hi, lo) ^= x·c unsigned, for zeroed hi and lo and a constant c <
/// 2^31 (module docs); the sign temporary `s` ends at 0.
pub fn mul64(x: Reg, c: Reg, (hi, lo): (Reg, Reg), s: Reg) -> [Op; 5] {
    [
        Op::Mac { d: lo, a: x, b: c },
        Op::Mulhx { d: hi, a: x, b: c },
        Op::Srlx { d: s, a: x, sh: 31 },
        Op::Mac { d: hi, a: s, b: c },
        Op::Srlx { d: s, a: x, sh: 31 },
    ]
}

/// t ^= [B < A] for (hi, lo) pairs A in `a` and B in `b` (module docs);
/// A's hi is left holding A_hi + b and `borrow` holding b.
fn greater(a: (Reg, Reg), b: (Reg, Reg), borrow: Reg, t: Reg) -> [Op; 3] {
    [
        Op::Sltux {
            d: borrow,
            a: b.1,
            b: a.1,
        },
        Op::Add { d: a.0, s: borrow },
        Op::Sltux {
            d: t,
            a: b.0,
            b: a.0,
        },
    ]
}

/// The decision's operations over harmonics 1..=`h` (module docs, run 2).
pub fn decide_ops(h: usize) -> Vec<Op> {
    let [i_num, i_den, t_num, t_den] = LIMITS;
    let [bil, bih, btl, bth, hl, hh, al, ah, s, b, t, cy, ..] = TEMPS;
    let p1 = TAPS[0];
    let mut compute = mul64(p1, i_num, (bih, bil), s).to_vec();
    for (k, &p) in TAPS.iter().enumerate().take(h).skip(1) {
        let mut one = mul64(p, i_den, (ah, al), s).to_vec();
        one.extend(greater((ah, al), (bih, bil), b, t));
        let sh = (k + 1) as u8;
        compute.extend(bennett(&one, &[Op::Sllx { d: FLAGS, a: t, sh }]));
    }
    compute.extend(mul64(p1, t_num, (bth, btl), s));
    for &p in &TAPS[1..h] {
        compute.extend([
            Op::Add { d: hl, s: p },
            Op::Sltux { d: cy, a: hl, b: p },
            Op::Add { d: hh, s: cy },
            Op::Sltux { d: cy, a: hl, b: p },
        ]);
    }
    compute.extend(mul64(hl, t_den, (ah, al), s));
    compute.push(Op::Mac {
        d: ah,
        a: hh,
        b: t_den,
    });
    compute.extend(greater((ah, al), (bth, btl), b, t));
    compute.push(Op::Xor { d: FLAGS, s: t });
    bennett(&compute, &[Op::Xor { d: OUT, s: FLAGS }])
}

/// The decision lane over `powers` (P_1..=P_H) at `lim` (module docs).
pub fn decide_lane(powers: &[u32], lim: &Limits) -> Result<Lane, KernelError> {
    let h = powers.len();
    if !(2..=MAX_HARMONICS).contains(&h) {
        return Err(KernelError::Map(format!(
            "a decision over {h} harmonics: 2 to {MAX_HARMONICS}"
        )));
    }
    let terms = |r: Ratio| [r.num, r.den];
    let values = [terms(lim.individual), terms(lim.thd)].concat();
    if values.iter().any(|&v| v >= 1 << 16) {
        return Err(KernelError::Map(format!("{}: a term ≥ 2^16", lim.class)));
    }
    Ok(Lane {
        taps: powers.to_vec(),
        ops: decide_ops(h),
        registers: LIMITS
            .iter()
            .zip(values)
            .map(|(&r, v)| (r, v, true))
            .collect(),
    })
}
