//! Gate 3's block calibration deck (issue #774): the 4-way rotated block
//! ([`crate::bank_cosim_rot::block_chain`]) on ideal rails written as
//! analytical `DC` + `SIN` sources, its step, and its memory estimate. The
//! two passes that run it: [`crate::bank_block_cal_run`].
//!
//! **The rails** ([`sin_lines`]): each phase `p` is a series chain from
//! ground, `Vph<p>_dc` (`Vdd/2`), one `SIN` per odd harmonic of the
//! bank's target wave and one per nonzero even harmonic of `evens[p]`,
//! then the 0 V meter `Vph<p> ph<p>` (so `i(vph<p>)` is the block's draw,
//! as in a PWL deck). The sum is [`Timing::hat_at`] of the target timing
//! with [`Shape::Evens`] (each even term in its own rail's reference,
//! [`crate::bank_even::even_of`]): `a cos(kθ + φ)` with
//! `θ = 2π (x − t_p) / T` is written `SIN(0 |a| k/T 0 0 deg)` with
//! `deg = φ − 2πk t_p/T + 90°` (`+180°` for `a < 0`). [`sin_sum_at`]
//! reads the numbers back from the deck text and sums them, so a sign or
//! phase slip shows against [`Timing::hat_at`]. The helper clamps and the
//! inputs stay PWL on the plain target wave, as in the coupled deck.
//!
//! **The step** is `T/8192` ([`STEPS_PER_RAMP`] = 819.2 per ramp; a cycle
//! is 10 ramps), the coupled run's [`crate::bank_cosim::STEPS`].
//!
//! **The estimate** ([`rot_block_bytes`]; [`block_bytes`] is left as it
//! is): per slice, the block run's base at the default `ramp/40` (its PWL
//! knots and matrices), plus #586's measured growth per step past
//! `ramp/40` for one slice, scaled by the kept vectors over one plain
//! slice's ([`SAVED_REF`]). For one plain slice it is [`block_bytes`],
//! 1.0–2.0× of #586's peaks. On [`Clocks::Sin`] rails (a block-cal
//! pass) the clocks are analytical, with no sampled PWL knots: the base
//! is the trapezoid's (Gate 3b Fix 2; the knots were 4 × 117 MiB of a
//! pass's 1,023 MiB, measured 480.5 MiB).

use crate::bank_cosim_jobs::block_bytes;
use crate::clocks::{Shape, TICKS, Timing};
use crate::harmonic::Even;
use std::f64::consts::PI;
use std::fmt::Write as _;

/// The store tag of every block-cal run (in its deck, so in its key).
pub const VERSION: &str = "rot4-sin-cal-v2";

/// The largest step, per ramp: `T/8192`.
pub const STEPS_PER_RAMP: f64 = 819.2;

/// Simulated cycles of a block-cal run.
pub const CYCLES: usize = 18;

/// Measured cycles (`1 ..= MEASURED`; the last cycle is left out).
pub const MEASURED: usize = 16;

/// Slices in the rotated block.
pub const SLICES: usize = 4;

/// The vectors one plain slice's block run keeps
/// ([`crate::lal2_chain_run::vectors`] of the prefix slice, median wire).
pub const SAVED_REF: usize = 234;

/// One `SIN` term: harmonic, amplitude (V), frequency (Hz), phase (deg).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Term {
    /// The harmonic.
    pub k: usize,
    /// Amplitude, V.
    pub va: f64,
    /// Frequency, Hz.
    pub freq: f64,
    /// Phase, degrees.
    pub deg: f64,
}

/// A rail's sources: the DC level and the `SIN` terms.
#[derive(Debug, Clone, PartialEq)]
pub struct Sin {
    /// The DC source, V.
    pub dc: f64,
    /// The terms.
    pub terms: Vec<Term>,
}

impl Sin {
    /// The rail at `x`, V (ngspice's `SIN` with no delay or damping).
    pub fn at(&self, x: f64) -> f64 {
        let ac: f64 = self
            .terms
            .iter()
            .map(|s| s.va * (2.0 * PI * s.freq * x + s.deg * PI / 180.0).sin())
            .sum();
        self.dc + ac
    }
}

/// The target timing `t` with each rail's even harmonics `evens`.
pub fn rail_timing(t: &Timing, evens: &[Even; TICKS]) -> Result<Timing, String> {
    match t.shape {
        Shape::Harmonic(b) | Shape::Evens(b, _) | Shape::Even(b, _) => {
            Ok(t.with_shape(Shape::Evens(b, *evens)))
        }
        s => Err(format!("no SIN rails for the {} wave", s.label())),
    }
}

/// Phase `ph`'s sources (module notes).
pub fn sin_rail(t: &Timing, evens: &[Even; TICKS], ph: usize) -> Result<Sin, String> {
    let Shape::Evens(b, es) = rail_timing(t, evens)?.shape else {
        unreachable!("rail_timing gives Evens")
    };
    let (c, tp) = (t.cycle(), t.peak(ph));
    let mut terms = Vec::new();
    let mut add = |k: usize, a: f64, phi: f64| {
        let mut rad = phi - 2.0 * PI * k as f64 * tp / c + PI / 2.0;
        if a < 0.0 {
            rad += PI;
        }
        terms.push(Term {
            k,
            va: a.abs() * t.vdd,
            freq: k as f64 / c,
            deg: rad.to_degrees().rem_euclid(360.0),
        });
    };
    for k in b.harmonics() {
        let (a, phi) = b.term(k, t.ramp / c);
        add(k, a, phi);
    }
    for (i, k) in Even::K.into_iter().enumerate() {
        if es[ph].amp[i] != 0.0 {
            add(k, es[ph].amp[i], es[ph].phase[i]);
        }
    }
    Ok(Sin {
        dc: 0.5 * t.vdd,
        terms,
    })
}

/// Phase `ph`'s deck lines (module notes).
pub fn sin_lines(t: &Timing, evens: &[Even; TICKS], ph: usize) -> Result<String, String> {
    let s = sin_rail(t, evens, ph)?;
    let mut out = format!("Vph{ph}_dc vs{ph}_0 0 DC {:e}\n", s.dc);
    for (i, x) in s.terms.iter().enumerate() {
        let _ = writeln!(
            out,
            "Vph{ph}_{} vs{ph}_{} vs{ph}_{i} SIN(0 {:e} {:e} 0 0 {:e})",
            x.k,
            i + 1,
            x.va,
            x.freq,
            x.deg
        );
    }
    let _ = writeln!(out, "Vph{ph} ph{ph} vs{ph}_{} 0", s.terms.len());
    Ok(out)
}

/// Phase `ph`'s sources read back from deck text (the lines of
/// [`sin_lines`]).
pub fn parse_sin(text: &str, ph: usize) -> Result<Sin, String> {
    let (dc_at, sin_at) = (format!("Vph{ph}_dc "), format!("Vph{ph}_"));
    let mut dc = None;
    let mut terms = Vec::new();
    for l in text.lines() {
        if let Some(r) = l.strip_prefix(&dc_at) {
            dc = r.rsplit(' ').next().and_then(|x| x.parse().ok());
        } else if let (Some(r), Some(a)) = (l.strip_prefix(&sin_at), l.find("SIN(")) {
            let k = r.split(' ').next().and_then(|x| x.parse().ok());
            let n: Vec<f64> = l[a + 4..]
                .trim_end_matches(')')
                .split(' ')
                .map(|x| x.parse().map_err(|e| format!("{l}: {e}")))
                .collect::<Result<_, _>>()?;
            match (k, n.as_slice()) {
                (Some(k), [0.0, va, freq, 0.0, 0.0, deg]) => terms.push(Term {
                    k,
                    va: *va,
                    freq: *freq,
                    deg: *deg,
                }),
                _ => return Err(format!("not a rail SIN: {l}")),
            }
        }
    }
    Ok(Sin {
        dc: dc.ok_or(format!("no DC source on phase {ph}"))?,
        terms,
    })
}

/// Phase `ph`'s rail at `x` from its deck lines (module notes).
pub fn sin_sum_at(t: &Timing, evens: &[Even; TICKS], ph: usize, x: f64) -> f64 {
    let text = sin_lines(t, evens, ph).expect("a SIN rail");
    parse_sin(&text, ph).expect("its own lines").at(x)
}

/// The block deck `body` with every clock source `Vph<p> ph<p> 0 …` in
/// place of the SIN rails of `t` with `evens` (module notes).
pub fn sin_deck(body: &str, t: &Timing, evens: &[Even; TICKS]) -> Result<String, String> {
    let heads: Vec<String> = (0..TICKS).map(|p| format!("Vph{p} ph{p} 0 ")).collect();
    let mut out = String::new();
    let mut seen = [false; TICKS];
    for l in body.lines() {
        match heads.iter().position(|h| l.starts_with(h.as_str())) {
            Some(p) => {
                seen[p] = true;
                out += &sin_lines(t, evens, p)?;
            }
            None => {
                out += l;
                out.push('\n');
            }
        }
    }
    match seen.iter().position(|s| !s) {
        Some(p) => Err(format!("no clock source on phase {p}")),
        None => Ok(out),
    }
}

/// The largest step of a block-cal run, s.
pub fn cal_tmax(t: &Timing) -> f64 {
    t.ramp / STEPS_PER_RAMP
}

/// How a block run's clocks are written.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Clocks {
    /// PWL sources on the knots of the shape.
    Pwl,
    /// Analytical `DC` + `SIN` rails ([`sin_deck`]): no knots.
    Sin,
}

/// A block run's estimated peak, bytes (module notes): `slices` slices
/// over `cycles` cycles on the knots of `shape` (none on [`Clocks::Sin`]),
/// `saved` kept vectors at `steps_per_ramp` (`None`: `ramp/40`).
pub fn rot_block_bytes(
    (cycles, clocks): (usize, Clocks),
    shape: &Shape,
    steps_per_ramp: Option<f64>,
    saved: usize,
    slices: usize,
) -> u64 {
    let knots = match clocks {
        Clocks::Pwl => shape,
        Clocks::Sin => &Shape::Trapezoid,
    };
    let base = block_bytes(cycles, knots, None).saturating_mul(slices as u64);
    let trap = Shape::Trapezoid;
    let step = block_bytes(cycles, &trap, steps_per_ramp) - block_bytes(cycles, &trap, None);
    let kept = (u128::from(step) * saved as u128).div_ceil(SAVED_REF.max(1) as u128);
    base.saturating_add(kept.min(u64::MAX as u128) as u64)
}
