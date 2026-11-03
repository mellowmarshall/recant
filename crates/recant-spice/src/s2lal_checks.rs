//! Waveform checks of the S2LAL transient benches (issue #88).
//!
//! - [`rails`]: the clock rails and the supply node at their levels (the
//!   sources are ideal, so a deviation is a broken deck or run).
//! - [`swing`]: every output rail at its logic level (`Vdd` or 0) at the
//!   valid and inactive sample times of every cycle ([`Cell::samples`]).
//! - [`track`]: every output rail against its expected waveform
//!   ([`expected_hat`]) every [`TRACK_SAMPLES`]th of a tick over the whole
//!   run, ramps included, to catch glitches between the samples (with
//!   trapezoidal clocks; an active output follows its clock with the stage's
//!   lag, about `τ/T` of `Vdd` during a ramp).

use crate::clocks::{self, Shape, TICKS, Timing};
use crate::energy::{self, Table};
use crate::s2lal::{self, ACT, Cell, Inputs};
use crate::s2lal_gates::Rails;

/// Largest deviation of a clock rail or the supply node from its level, as
/// a fraction of `Vdd`.
pub const RAIL_TOL: f64 = 1e-3;

/// Samples per tick of [`track`].
pub const TRACK_SAMPLES: usize = 8;

fn col<'a>(t: &'a Table, name: &str) -> Result<&'a [f64], String> {
    t.get(name)
        .map(Vec::as_slice)
        .ok_or(format!("no {name} in the waveform"))
}

/// Check the clock rails and the supply node over `cycles` cycles.
pub fn rails(tab: &Table, t: &Timing, cycles: usize) -> Result<(), String> {
    let time = col(tab, "time")?;
    let tol = RAIL_TOL * t.vdd;
    if let Some(v) = col(tab, "v(vdd)")?
        .iter()
        .find(|v| (**v - t.vdd).abs() > tol)
    {
        return Err(format!("supply node at {v} V, not {} V", t.vdd));
    }
    for i in 0..TICKS {
        let v = col(tab, &format!("v({})", clocks::hat(i)))?;
        for c in 0..cycles {
            let base = c as f64 * t.cycle();
            for (at, want) in [(t.peak(i), t.vdd), (t.peak(i) + 4.0 * t.tick(), 0.0)] {
                let at = base + at.rem_euclid(t.cycle());
                let got = energy::interp(time, v, at);
                if (got - want).abs() > tol {
                    return Err(format!(
                        "clock {} at {got} V at {at:e} s, expected {want} V",
                        clocks::hat(i)
                    ));
                }
            }
        }
    }
    Ok(())
}

/// The expected active-high rail of an output symbol of `cell` that is
/// active in the cycles `c` where `active[c]`, at time `x`: the activation
/// clock `φ̂_1` over its pulse (ticks 1–5 of the cycle), or for the latch the
/// Fig. 7 signal `S_1` (rising with `φ̂_1`, falling with `φ̂_3`).
pub fn expected_hat(cell: Cell, t: &Timing, active: &[bool], x: f64) -> f64 {
    if cell == Cell::Latch {
        return t.data_hat(ACT + 1, active, x);
    }
    let (lo, hi) = (ACT as f64 * t.tick(), (ACT + 5) as f64 * t.tick());
    let c = (x / t.cycle()).floor();
    let tau = x - c * t.cycle();
    let on = c >= 0.0 && active.get(c as usize).copied().unwrap_or(false);
    if on && tau >= lo && tau <= hi {
        t.hat_at(ACT, x)
    } else {
        0.0
    }
}

/// For each output rail of `cell`: its node, whether it is active-high, and
/// whether it is active in each cycle of `pat`.
fn output_rails(cell: Cell, pat: &[Inputs], cycles: usize) -> Vec<(String, bool, Vec<bool>)> {
    let mut out = Vec::new();
    for (k, o) in cell.outputs().iter().enumerate() {
        for l in 0..2u8 {
            let active: Vec<bool> = (0..cycles)
                .map(|c| cell.outputs_of(&pat[c % pat.len()])[k] == Some(l == 1))
                .collect();
            let r = Rails::of(o, l);
            out.push((r.hat, true, active.clone()));
            out.push((r.cup, false, active));
        }
    }
    out
}

/// Worst deviation (fraction of `Vdd`) of an output rail from its logic
/// level at the sample times of every cycle, and where.
pub fn swing(
    tab: &Table,
    cell: Cell,
    t: &Timing,
    pat: &[Inputs],
    cycles: usize,
) -> Result<(f64, String), String> {
    let time = col(tab, "time")?;
    let end = *time.last().unwrap_or(&0.0);
    let (valid, inactive) = cell.samples(t);
    let (mut worst, mut at) = (0.0, String::new());
    for (node, is_hat, active) in output_rails(cell, pat, cycles) {
        let v = col(tab, &format!("v({node})"))?;
        for (c, &on) in active.iter().enumerate() {
            let times = valid
                .iter()
                .map(|s| (s, on))
                .chain(inactive.iter().map(|s| (s, false)));
            for (s, high) in times {
                let x = c as f64 * t.cycle() + s;
                if x > end {
                    continue;
                }
                let level = if high == is_hat { t.vdd } else { 0.0 };
                let got = energy::interp(time, v, x);
                let e = (got - level).abs() / t.vdd;
                if e > worst {
                    worst = e;
                    at = format!("{node} = {got:.4} V (expected {level} V) at {x:e} s, cycle {c}");
                }
            }
        }
    }
    Ok((worst, at))
}

/// Worst deviation (fraction of `Vdd`) of an output rail from
/// [`expected_hat`] (or its complement) over the whole run, sampled every
/// [`TRACK_SAMPLES`]th of a tick, and where; `None` for the sinusoidal
/// clocks.
pub fn track(
    tab: &Table,
    cell: Cell,
    t: &Timing,
    pat: &[Inputs],
    cycles: usize,
) -> Result<Option<(f64, String)>, String> {
    if t.shape != Shape::Trapezoid {
        return Ok(None);
    }
    let time = col(tab, "time")?;
    let end = *time.last().unwrap_or(&0.0);
    let n = (end / t.tick() * TRACK_SAMPLES as f64).floor() as usize;
    let (mut worst, mut at) = (0.0, String::new());
    for (node, is_hat, active) in output_rails(cell, pat, cycles) {
        let v = col(tab, &format!("v({node})"))?;
        for k in 0..=n {
            let x = k as f64 * t.tick() / TRACK_SAMPLES as f64;
            let hat = expected_hat(cell, t, &active, x);
            let want = if is_hat { hat } else { t.vdd - hat };
            let got = energy::interp(time, v, x);
            let e = (got - want).abs() / t.vdd;
            if e > worst {
                worst = e;
                at = format!("{node} = {got:.4} V (expected {want:.4} V) at {x:e} s");
            }
        }
    }
    Ok(Some((worst, at)))
}

/// The expected output rails at time `x` of a run of `cell` with pattern
/// `pat` over `cycles` cycles: `(node, volts)`.
pub fn expected_outputs(
    cell: Cell,
    t: &Timing,
    pat: &[Inputs],
    cycles: usize,
    x: f64,
) -> Vec<(String, f64)> {
    output_rails(cell, pat, cycles)
        .into_iter()
        .map(|(node, is_hat, active)| {
            let hat = expected_hat(cell, t, &active, x);
            (node, if is_hat { hat } else { t.vdd - hat })
        })
        .collect()
}

/// The input rails at time `x` of a run with pattern `pat` over `cycles`
/// cycles: `(node, volts)`.
pub fn input_levels(
    cell: Cell,
    t: &Timing,
    pat: &[Inputs],
    cycles: usize,
    x: f64,
) -> Vec<(String, f64)> {
    let mut out = Vec::new();
    for inp in cell.inputs() {
        for l in 0..2u8 {
            let active: Vec<bool> = (0..cycles)
                .map(|c| s2lal::input_active(&pat[c % pat.len()], inp.value, l))
                .collect();
            let v = t.data_hat(inp.phase, &active, x);
            let r = Rails::of(inp.name, l);
            out.push((r.hat, v));
            out.push((r.cup, t.vdd - v));
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn expected_waveforms() {
        let t = Timing::new(0.7, 1e-10);
        let tick = t.tick();
        let on = [true, false];
        // a buffer output follows φ̂_1 in cycle 0 and stays low in cycle 1
        let near =
            |got: [f64; 5], want: [f64; 5]| got.iter().zip(want).all(|(a, b)| (a - b).abs() < 1e-9);
        let h = |x: f64| expected_hat(Cell::Buffer, &t, &on, x * tick);
        assert!(near(
            [h(0.5), h(1.4), h(3.0), h(5.4), h(6.0)],
            [0.0, 0.35, 0.7, 0.35, 0.0]
        ));
        assert_eq!(h(11.0), 0.0);
        // the latch output S_1: rises in tick 1, high to tick 6, falls in 7
        let q = |x: f64| expected_hat(Cell::Latch, &t, &on, x * tick);
        assert!(near(
            [q(0.5), q(1.4), q(6.5), q(7.4), q(7.9)],
            [0.0, 0.35, 0.7, 0.35, 0.0]
        ));
        let pat = s2lal::pattern(Cell::Buffer, true);
        let outs = expected_outputs(Cell::Buffer, &t, &pat, 4, 3.0 * tick);
        // cycle 0 has A = 0: q0 active, q1 inactive
        assert!(outs.contains(&("q0h".into(), 0.7)) && outs.contains(&("q1c".into(), 0.7)));
        let ins = input_levels(Cell::Buffer, &t, &pat, 4, 3.0 * tick);
        assert!(ins.contains(&("a0h".into(), 0.7)) && ins.contains(&("a1h".into(), 0.0)));
        // the null cycle 1: every output inactive
        let outs = expected_outputs(Cell::Buffer, &t, &pat, 4, (8.0 + 3.0) * tick);
        assert!(
            outs.iter()
                .all(|(n, v)| (n.ends_with('h') && *v == 0.0) || (n.ends_with('c') && *v == 0.7))
        );
    }
}
