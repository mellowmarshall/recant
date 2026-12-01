//! An IEEE 519 harmonic detector on a Q15 spectrum (#45): the voltage
//! distortion limits of IEEE Std 519-2014, Table 1, checked on the bins of
//! [`crate::fft::fft_q15`] with integers only (no division, no square
//! root, no floating point).
//!
//! # Definition
//!
//! The spectrum `X` is the output of a length-N [`crate::fft::fft_q15`]
//! (X\[k\]/N); the fundamental sits in bin `k1` (one grid cycle per window:
//! `k1 = 1`) and harmonic h in bin h·k1, for h = 1..=H with H·k1 ≤ N/2.
//!
//! - **Power.** P_h = re² + im² of bin h·k1, exact in `u32`: each square is
//!   at most 2^30, so P_h ≤ 2^31 (only re = im = −32768 reaches it).
//! - **Harmonic power.** P_H = Σ_{h=2..=H} P_h, exact in `u64` (at most
//!   (H − 1)·2^31 < 2^36 for H ≤ [`MAX_H`]).
//! - **Limits.** A limit is a squared ratio r² = num/den ([`Ratio`]): a
//!   bin trips when P_h/P_1 > r², i.e. when den·P_h > num·P_1, both sides
//!   exact in `u64` (den, num < 2^16, so each side is below 2^52).
//!   [`Detection::individual`] has bit h set when harmonic h trips the
//!   individual limit; [`Detection::thd`] is den·P_H > num·P_1 at the THD
//!   limit (THD² = P_H/P_1). A spectrum with P_1 = 0 trips every limit
//!   its harmonics exceed at all (den·P > 0).
//! - **Flags.** [`Detection::flags`] packs both into one word: bit 0 the
//!   THD trip, bit h (2 ≤ h ≤ H) harmonic h's trip; bit 1 is always 0.
//!
//! THD here runs to harmonic H only, where IEEE 519 runs it to the 50th: a
//! detector with H < 50 sees a THD at most the standard's.
//!
//! # Test waveforms
//!
//! [`waveform`] synthesizes one cycle of a distorted grid voltage from
//! the FFT's own quarter-wave cosine table with integer arithmetic, so it
//! needs no `std`: x\[n\] = sat16(⌊(Σ a_h·cos_q15(2π·h·n/N + φ_h) + 2^14) /
//! 2^15⌋), with cos_q15 from [`crate::fft::quarter_cos_q15`] and φ_h a
//! multiple of 2π/4096.

use alloc::vec::Vec;

use crate::fft::{Cq15, MAX_LEN, quarter_cos_q15};

/// The most harmonics a detection may use: harmonic h is bit h of the
/// flags word.
pub const MAX_H: usize = 31;

/// A squared ratio num/den, both below 2^16.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Ratio {
    /// The numerator.
    pub num: u32,
    /// The denominator.
    pub den: u32,
}

/// The two voltage limits of one bus-voltage class, squared.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Limits {
    /// The class, as IEEE 519-2014 Table 1 names it.
    pub class: &'static str,
    /// The individual-harmonic limit, squared.
    pub individual: Ratio,
    /// The total harmonic distortion limit, squared.
    pub thd: Ratio,
}

const fn sq(num: u32, den: u32) -> Ratio {
    Ratio { num, den }
}

/// IEEE 519-2014 Table 1, voltage distortion limits: individual harmonic
/// and THD in % of the fundamental, squared and reduced.
pub const IEEE519: [Limits; 4] = [
    // 5.0 %, 8.0 %
    Limits {
        class: "V ≤ 1.0 kV",
        individual: sq(1, 400),
        thd: sq(4, 625),
    },
    // 3.0 %, 5.0 %
    Limits {
        class: "1 kV < V ≤ 69 kV",
        individual: sq(9, 10000),
        thd: sq(1, 400),
    },
    // 1.5 %, 2.5 %
    Limits {
        class: "69 kV < V ≤ 161 kV",
        individual: sq(9, 40000),
        thd: sq(1, 1600),
    },
    // 1.0 %, 1.5 %
    Limits {
        class: "161 kV < V",
        individual: sq(1, 10000),
        thd: sq(9, 40000),
    },
];

/// What one spectrum shows (module docs).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Detection {
    /// P_1..=P_H, the fundamental first.
    pub powers: Vec<u32>,
    /// P_H = Σ_{h=2..=H} P_h.
    pub harmonic_power: u64,
    /// Bit h set when harmonic h trips the individual limit.
    pub individual: u32,
    /// Whether the THD trips its limit.
    pub thd: bool,
}

impl Detection {
    /// The packed flags word (module docs).
    pub fn flags(&self) -> u32 {
        self.individual | u32::from(self.thd)
    }
}

/// P = re² + im², exact.
pub fn power(c: Cq15) -> u32 {
    let (re, im) = (i32::from(c.re), i32::from(c.im));
    (re * re) as u32 + (im * im) as u32
}

/// Whether `p` over `p1` exceeds the squared ratio `r`: den·p > num·p1.
pub fn exceeds(p: u64, p1: u32, r: Ratio) -> bool {
    u64::from(r.den) * p > u64::from(r.num) * u64::from(p1)
}

/// The detection of harmonics 2..=`h` of fundamental bin `k1` in
/// `spectrum` at `lim` (module docs). Panics unless 2 ≤ h ≤ [`MAX_H`],
/// k1 ≥ 1, h·k1 ≤ N/2 and both ratios' terms are below 2^16.
pub fn detect(spectrum: &[Cq15], k1: usize, h: usize, lim: &Limits) -> Detection {
    assert!((2..=MAX_H).contains(&h) && k1 >= 1, "harmonics 2..={h}");
    assert!(h * k1 <= spectrum.len() / 2, "harmonic {h} past Nyquist");
    for r in [lim.individual, lim.thd] {
        assert!(r.num < 1 << 16 && r.den < 1 << 16, "{r:?}");
    }
    let powers: Vec<u32> = (1..=h).map(|i| power(spectrum[i * k1])).collect();
    let p1 = powers[0];
    let mut individual = 0;
    let mut harmonic_power = 0u64;
    for (i, &p) in powers.iter().enumerate().skip(1) {
        harmonic_power += u64::from(p);
        if exceeds(u64::from(p), p1, lim.individual) {
            individual |= 1 << (i + 1);
        }
    }
    Detection {
        thd: exceeds(harmonic_power, p1, lim.thd),
        powers,
        harmonic_power,
        individual,
    }
}

/// One component of a test waveform: harmonic `h` at amplitude `amp`
/// (Q15) and phase `phase`·2π/4096.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Component {
    /// The harmonic number (1 is the fundamental).
    pub h: usize,
    /// The amplitude, Q15.
    pub amp: i16,
    /// The phase, in units of 2π/4096.
    pub phase: usize,
}

/// cos(2π·k/4096) in Q15 for any k, from the quarter-wave table by
/// symmetry.
fn cos_q15(k: usize) -> i32 {
    let q = MAX_LEN / 4;
    let k = k % MAX_LEN;
    i32::from(match k / q {
        0 => quarter_cos_q15(k),
        1 => -quarter_cos_q15(2 * q - k),
        2 => -quarter_cos_q15(k - 2 * q),
        _ => quarter_cos_q15(MAX_LEN - k),
    })
}

/// `n` samples of one cycle of the sum of `parts` (module docs). Panics
/// unless `n` divides 4096.
pub fn waveform(parts: &[Component], n: usize) -> Vec<i16> {
    assert!(n > 0 && MAX_LEN.is_multiple_of(n), "{n} samples");
    let step = MAX_LEN / n;
    (0..n)
        .map(|i| {
            let acc: i64 = parts
                .iter()
                .map(|c| i64::from(c.amp) * i64::from(cos_q15(c.h * i * step + c.phase)))
                .sum();
            ((acc + (1 << 14)) >> 15).clamp(-32768, 32767) as i16
        })
        .collect()
}

/// A real signal as the FFT's complex input (imaginary parts 0).
pub fn real_input(x: &[i16]) -> Vec<Cq15> {
    x.iter().map(|&re| Cq15 { re, im: 0 }).collect()
}

const fn c(h: usize, amp: i16, phase: usize) -> Component {
    Component { h, amp, phase }
}

/// The fundamental of the test waveforms: 0.8 of full scale.
pub const FUNDAMENTAL: i16 = 26214;

/// The test waveforms, one grid cycle each: (name, components). The
/// harmonics are in % of [`FUNDAMENTAL`]; the phases are arbitrary.
pub const TEST_WAVEFORMS: [(&str, &[Component]); 4] = [
    ("clean", &[c(1, FUNDAMENTAL, 0)]),
    ("5th 6 %", &[c(1, FUNDAMENTAL, 0), c(5, 1573, 512)]),
    (
        "3rd 2.5 %, 5th 4 %, 7th 2.5 %",
        &[
            c(1, FUNDAMENTAL, 0),
            c(3, 655, 1024),
            c(5, 1049, 300),
            c(7, 655, 2048),
        ],
    ),
    (
        "3rd 4 %, 5th 6 %, 7th 4 %, 9th 0.5 %",
        &[
            c(1, FUNDAMENTAL, 0),
            c(3, 1049, 1024),
            c(5, 1573, 512),
            c(7, 1049, 3000),
            c(9, 131, 100),
        ],
    ),
];
