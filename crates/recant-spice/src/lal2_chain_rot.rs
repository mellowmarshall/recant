//! The 4-way phase-rotated `SymTree` block of issue #774 (Gate 3): one
//! composite [`Chain`] of four copies of the prefix slice
//! ([`crate::lal2_prefix::chain`]), each shifted by [`SHIFTS`] levels and
//! named under its own prefix ([`PREFIXES`]).
//!
//! **Why.** A 2LAL stage at level `l` charges rail `l` on its rise and
//! returns on rail `l + 2` ([`crate::bank_even`]). Copies at `−2, 0, +2`
//! and `+4` give every rail the levels of its parity once each, so the
//! odd rails carry equal loads and the even content cancels
//! ([`crate::bank_even::Knob::Rotated`]). `[0, 2, 4, 6]` is not used: its
//! `+6` copy reads inputs with no value on `φ4` at the run's start.
//!
//! **Names.** Every signal, gate input, load and tap of copy `r<s mod 8>_`
//! carries that prefix. The prefixes are lower case and hold no `ph<d>` or
//! `cl<d>`: [`Chain::build`] finds a unit's rails by substring.
//!
//! **Levels.** A copy shifted by `s` has every signal and stage level
//! `+s`, and every load on phase `(l + s + 1) mod 8`.
//!
//! **Waves.** Wave `w` of a level `l` signal rises in tick `l + 8w`. The
//! `−2` copy's level `−1` gates read wave `w + 1` one tick before the next
//! cycle, so a block of `cycles` simulated cycles takes wave −1 and the
//! waves `0 ..= cycles` ([`rot4_block_chain`], `cycles + 2` values per
//! signal, `Chain::cycles` set to `cycles`). A segment takes the waves
//! `first − 1 ..= first + 16` as #716's segments do
//! ([`rot4_segment_chain`]).
//!
//! **Null inputs** ([`null_shorts`]): a `SymTree` gate whose input has no
//! value while its clock is up joins the clock to ground. The audit walks
//! every clock pulse of every shared-tree gate inside a run and checks
//! that each input has exactly one wire up.

use crate::bank_slow_block_seg::SEGMENT;
use crate::clocks::{TICKS, Timing};
use crate::lal2_chain::{Chain, Kind, Load, Signal, polarity, wire};
use crate::lal2_prefix::{self as px, Combo};
use crate::lal2_symtree::shared;

/// The level shifts of the four copies.
pub const SHIFTS: [isize; 4] = [-2, 0, 2, 4];

/// The copies' name prefixes, in [`SHIFTS`] order (`r<s mod 8>_`).
pub const PREFIXES: [&str; 4] = ["r6_", "r0_", "r2_", "r4_"];

/// The input `x` (or its complement `~x`) of copy `prefix`.
fn rename(input: &str, prefix: &str) -> String {
    let (x, inv) = polarity(input);
    format!("{}{prefix}{x}", if inv { "~" } else { "" })
}

/// `c` with every name under `prefix` and every level shifted by `s`.
pub fn shifted(c: &Chain, prefix: &str, s: isize) -> Chain {
    let names = |v: &[String]| v.iter().map(|x| rename(x, prefix)).collect();
    let signals: Vec<Signal> = c
        .signals
        .iter()
        .map(|x| Signal {
            name: rename(&x.name, prefix),
            level: x.level + s,
            kind: match &x.kind {
                Kind::Stage {
                    op,
                    fwd,
                    rev,
                    gated,
                } => Kind::Stage {
                    op: *op,
                    fwd: names(fwd),
                    rev: names(rev),
                    gated: gated.clone(),
                },
                k => k.clone(),
            },
            values: x.values.clone(),
        })
        .collect();
    let loads = c
        .loads
        .iter()
        .map(|ld| {
            let from = rename(&ld.from, prefix);
            let lv = signals
                .iter()
                .find(|x| x.name == from)
                .map_or(0, |x| x.level);
            Load {
                from,
                ph: (lv + 1).rem_euclid(TICKS as isize) as usize,
            }
        })
        .collect();
    Chain {
        signals,
        loads,
        ..c.clone()
    }
}

/// The composite of the four shifted copies of the slice, copy `i` over
/// the waves `waves[i]` (wave −1 first, all of one length): shared trees,
/// no balanced dummies, `cycles` one less than the waves.
pub fn rot4(waves: [&[Combo]; 4]) -> Result<Chain, String> {
    let n = waves[0].len();
    if n < 2 || waves.iter().any(|w| w.len() != n) {
        return Err(format!("streams of {:?} waves", waves.map(<[Combo]>::len)));
    }
    let mut out = Chain {
        cycles: n - 1,
        symtree: true,
        ..Chain::default()
    };
    for ((w, p), s) in waves.iter().zip(PREFIXES).zip(SHIFTS) {
        let c = shifted(&px::chain(w), p, s);
        out.signals.extend(c.signals);
        out.loads.extend(c.loads);
    }
    Ok(out)
}

/// The block of `cycles` simulated cycles (module notes): each stream
/// holds wave −1 and the waves `0 ..= cycles`; `Chain::cycles` is
/// `cycles`, so the run stops at `cycles` periods.
pub fn rot4_block_chain(waves: [&[Combo]; 4], cycles: usize) -> Result<Chain, String> {
    if waves[0].len() != cycles + 2 {
        return Err(format!(
            "a {cycles}-cycle block takes {} waves, not {}",
            cycles + 2,
            waves[0].len()
        ));
    }
    let mut c = rot4(waves)?;
    c.cycles = cycles;
    c.check()?;
    Ok(c)
}

/// A slow-loop segment's chain: each stream holds the waves
/// `first − 1 ..= first + SEGMENT` ([`crate::bank_slow_block_seg::chain`]).
pub fn rot4_segment_chain(waves: [&[Combo]; 4]) -> Result<Chain, String> {
    if waves[0].len() != SEGMENT + 2 {
        return Err(format!("a segment takes {} waves", SEGMENT + 2));
    }
    let c = rot4(waves)?;
    c.check()?;
    Ok(c)
}

/// Every null input of a shared-tree gate of `chain` while its clock is
/// up within `[0, cycles]` periods of `t` (module notes): one line per
/// gate, clock pulse and input.
pub fn null_shorts(chain: &Chain, t: &Timing, cycles: usize) -> Vec<String> {
    let (tick, half, end) = (t.tick(), 0.5 * t.vdd, cycles as f64 * t.cycle());
    let up = |x: &str, at: f64| -> bool {
        let Some(s) = chain.get(polarity(x).0) else {
            return false;
        };
        let hi = |l: u8| chain.level_at(t, s, l, at) > half;
        hi(0) != hi(1)
    };
    let mut out = Vec::new();
    for s in &chain.signals {
        let Kind::Stage { op, fwd, rev, .. } = &s.kind else {
            continue;
        };
        if !shared(*op) {
            continue;
        }
        for (ins, k) in [(fwd, s.level), (rev, s.level + 2)] {
            let ph = k.rem_euclid(TICKS as isize) as usize;
            // pulses rising in ticks k + 8w, up from −4 ticks to the end
            let w0 = (-4 - k).div_euclid(TICKS as isize);
            for w in w0.. {
                let rise = (k + TICKS as isize * w) as f64 * tick;
                if rise >= end {
                    break;
                }
                let (a, b) = (rise + 0.5 * t.ramp, rise + 4.0 * tick + 0.5 * t.ramp);
                let (a, b) = (a.max(0.0), b.min(end));
                if a > b {
                    continue;
                }
                for at in [a, 0.5 * (a + b), b] {
                    if t.hat_at(ph, at) <= half {
                        continue;
                    }
                    for i in ins.iter().filter(|i| !up(i, at)) {
                        out.push(format!("{}: {i} null at {at:.4e} s (φ{ph})", s.name));
                    }
                }
            }
        }
    }
    out.sort();
    out.dedup();
    out
}

/// A restart seam's source steps (issue #774): per driven wire of the
/// segment `a`, its level at `a`'s end (`len` periods) less the next
/// segment `b`'s at its start, V, with the largest level of the clocks of
/// the gates it feeds at the seam (`(wire, step, clock)`, steps over
/// `1e-12` V only).
pub fn seam_steps(a: &Chain, b: &Chain, t: &Timing, len: usize) -> Vec<(String, f64, f64)> {
    let x = len as f64 * t.cycle();
    let inputs = a.gate_inputs();
    let mut out = Vec::new();
    for s in a.signals.iter().filter(|s| s.kind == Kind::Driven) {
        let Some(n) = b.get(&s.name) else { continue };
        for l in 0..2u8 {
            let step = a.level_at(t, s, l, x) - b.level_at(t, n, l, 0.0);
            if step.abs() <= 1e-12 {
                continue;
            }
            let w = wire(&s.name, l);
            let clock = inputs
                .iter()
                .filter(|i| i.1 == w)
                .map(|i| t.hat_at(i.2, x))
                .fold(0.0, f64::max);
            out.push((w, step, clock));
        }
    }
    out
}
