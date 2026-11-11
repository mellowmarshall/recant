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
//!   lag, about `τ/T` of `Vdd` during a ramp; also with the harmonic clocks
//!   of issue #269, against the harmonic waveform).
//!
//! Every check takes the [`Family`] (issue #269): a 2LAL output symbol is
//! one active-high wire.

use crate::clocks::{self, Shape, TICKS, Timing};
use crate::energy::{self, Table};
use crate::lal2::{self, Family};
use crate::s2lal::{self, ACT, Cell, Inputs};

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

/// Check the clock rails and the supply node over `cycles` cycles: each
/// clock at the value of its waveform (`Vdd` or 0 for the trapezoid) at its
/// peaks and troughs, and, independently of the waveform code, at `Vdd/2`
/// at the midpoint of each of its ramps in tick `i` and `i + 4` (exact for
/// the trapezoid, the ω + 3ω sinusoid and any odd-harmonic bank without
/// phase errors, whose odd cosines vanish there; issue #269 review: a phase
/// skewed in the waveform code moves this crossing).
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
            for at in [t.peak(i), t.peak(i) + 4.0 * t.tick()] {
                let at = base + at.rem_euclid(t.cycle());
                let want = t.hat_at(i, at);
                let got = energy::interp(time, v, at);
                if (got - want).abs() > tol {
                    return Err(format!(
                        "clock {} at {got} V at {at:e} s, expected {want} V",
                        clocks::hat(i)
                    ));
                }
            }
            // a phase error or an even harmonic moves the ramp midpoints
            if matches!(t.shape, Shape::Harmonic(b) if b.has_phase_error())
                || matches!(t.shape, Shape::Even(..) | Shape::Evens(..))
            {
                continue;
            }
            for k in [i, i + TICKS / 2] {
                let at = base + (k as f64 * t.tick() + 0.5 * t.ramp).rem_euclid(t.cycle());
                let got = energy::interp(time, v, at);
                if (got - 0.5 * t.vdd).abs() > tol {
                    return Err(format!(
                        "clock {} at {got} V at {at:e} s, the midpoint of its ramp in tick {}",
                        clocks::hat(i),
                        k % TICKS
                    ));
                }
            }
        }
    }
    Ok(())
}

/// The expected active-high rail of an output symbol of `cell` that is
/// active in the cycles `c` where `active[c]`, at time `x`: the activation
/// clock `φ̂_1` over the whole of its pulse (the half cycle on each side of
/// its peak), or for the latch the Fig. 7 signal `S_1` (rising with `φ̂_1`,
/// falling with `φ̂_3`). Both follow the clocks' own edges, so a harmonic
/// bank's wave is expected where it is, not cut at the trapezoid's ticks
/// (issue #274 review: a step at the tick edge read the bank's level there
/// as a deviation).
pub fn expected_hat(cell: Cell, t: &Timing, active: &[bool], x: f64) -> f64 {
    if cell == Cell::Latch {
        return t.data_hat(ACT + 1, active, x);
    }
    let half = 0.5 * t.cycle();
    let c = ((x - t.peak(ACT) + half) / t.cycle()).floor();
    let on = c >= 0.0 && active.get(c as usize).copied().unwrap_or(false);
    if on { t.hat_at(ACT, x) } else { 0.0 }
}

/// The adiabatic rule on the waveforms of a cell run (issue #274): the
/// worst distance (fraction of `Vdd`) of a driven input wire, or of a 2LAL
/// helper clamp, from the nearer rail while the clock of the stage it
/// gates ramps (ticks `a` and `a + 4`, sampled at 5%, 50% and 95% of the
/// ramp), from time `from` on. With the trapezoid every gate stands still
/// then; with a harmonic bank whose edges spread, a real overlap shows.
pub fn adiabatic_rule(
    tab: &Table,
    fam: Family,
    cell: Cell,
    t: &Timing,
    cycles: usize,
    from: f64,
) -> Result<f64, String> {
    let time = col(tab, "time")?;
    let mut gates: Vec<(String, usize)> = Vec::new();
    for inp in cell.inputs() {
        for l in 0..2u8 {
            gates.extend(fam.wires(inp.name, l).into_iter().map(|w| (w.0, inp.phase)));
        }
    }
    if !fam.quad() {
        gates.extend(cell.stages().iter().map(|&a| (lal2::clamp(a), a)));
    }
    let mut worst = 0.0f64;
    for (node, a) in gates {
        let v = col(tab, &format!("v({node})"))?;
        for c in 0..cycles {
            for tick in [a, a + TICKS / 2] {
                for f in [0.05, 0.5, 0.95] {
                    let x = c as f64 * t.cycle() + (tick % TICKS) as f64 * t.tick() + f * t.ramp;
                    if x < from {
                        continue;
                    }
                    let y = energy::interp(time, v, x);
                    worst = worst.max(y.abs().min((y - t.vdd).abs()) / t.vdd);
                }
            }
        }
    }
    Ok(worst)
}

/// For each output rail of `cell`: its node, whether it is active-high, and
/// whether it is active in each cycle of `pat`.
fn output_rails(
    fam: Family,
    cell: Cell,
    pat: &[Inputs],
    cycles: usize,
) -> Vec<(String, bool, Vec<bool>)> {
    let mut out = Vec::new();
    for (k, o) in cell.outputs().iter().enumerate() {
        for l in 0..2u8 {
            let active: Vec<bool> = (0..cycles)
                .map(|c| cell.outputs_of(&pat[c % pat.len()])[k] == Some(l == 1))
                .collect();
            for (x, hat) in fam.wires(o, l) {
                out.push((x, hat, active.clone()));
            }
        }
    }
    out
}

/// Worst deviation (fraction of `Vdd`) of an output rail from its logic
/// level at the sample times of every cycle, and where. The level is the
/// expected waveform there ([`expected_hat`]): `Vdd` or 0 with the
/// trapezoid, the bank's own level with a harmonic clock.
pub fn swing(
    tab: &Table,
    fam: Family,
    cell: Cell,
    t: &Timing,
    pat: &[Inputs],
    cycles: usize,
) -> Result<(f64, String), String> {
    let time = col(tab, "time")?;
    let end = *time.last().unwrap_or(&0.0);
    let (valid, inactive) = cell.samples(t);
    let (mut worst, mut at) = (0.0, String::new());
    for (node, is_hat, active) in output_rails(fam, cell, pat, cycles) {
        let v = col(tab, &format!("v({node})"))?;
        for (c, &on) in active.iter().enumerate() {
            let times = valid
                .iter()
                .map(|s| (s, on))
                .chain(inactive.iter().map(|s| (s, false)));
            for (s, _) in times {
                let x = c as f64 * t.cycle() + s;
                if x > end {
                    continue;
                }
                // the expected waveform there: Vdd or 0 for the trapezoid;
                // a harmonic bank's own level (issue #274 review)
                let want = expected_hat(cell, t, &active, x);
                let level = if is_hat { want } else { t.vdd - want };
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
    fam: Family,
    cell: Cell,
    t: &Timing,
    pat: &[Inputs],
    cycles: usize,
) -> Result<Option<(f64, String)>, String> {
    track_from(tab, fam, cell, t, pat, cycles, 0.0)
}

/// [`track`] over the samples from time `from` on (issue #16: the
/// measurement window, without the warm-up pass and its operating point
/// at `t = 0`).
pub fn track_from(
    tab: &Table,
    fam: Family,
    cell: Cell,
    t: &Timing,
    pat: &[Inputs],
    cycles: usize,
    from: f64,
) -> Result<Option<(f64, String)>, String> {
    if t.shape == Shape::FlatTopSine {
        return Ok(None);
    }
    let time = col(tab, "time")?;
    let end = *time.last().unwrap_or(&0.0);
    let dt = t.tick() / TRACK_SAMPLES as f64;
    let n = (end / dt).floor() as usize;
    let k0 = (from / dt - 1e-9).ceil().max(0.0) as usize;
    let (mut worst, mut at) = (0.0, String::new());
    for (node, is_hat, active) in output_rails(fam, cell, pat, cycles) {
        let v = col(tab, &format!("v({node})"))?;
        for k in k0..=n {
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

/// The time of a [`track`] location, seconds.
pub fn track_time(at: &str) -> Option<f64> {
    at.rsplit_once(" at ")?.1.strip_suffix(" s")?.parse().ok()
}

/// The expected output rails at time `x` of a run of `cell` with pattern
/// `pat` over `cycles` cycles: `(node, volts)`.
pub fn expected_outputs(
    fam: Family,
    cell: Cell,
    t: &Timing,
    pat: &[Inputs],
    cycles: usize,
    x: f64,
) -> Vec<(String, f64)> {
    output_rails(fam, cell, pat, cycles)
        .into_iter()
        .map(|(node, is_hat, active)| {
            let hat = expected_hat(cell, t, &active, x);
            (node, if is_hat { hat } else { t.vdd - hat })
        })
        .collect()
}

/// The input rails and (2LAL) the helper clamps at time `x` of a run with
/// pattern `pat` over `cycles` cycles: `(node, volts)`.
pub fn input_levels(
    fam: Family,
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
            for (w, hat) in fam.wires(inp.name, l) {
                out.push((w, if hat { v } else { t.vdd - v }));
            }
        }
    }
    if !fam.quad() {
        let wave = |i: usize, y: f64| t.hat_at(i, y);
        for &a in cell.stages() {
            out.push((lal2::clamp(a), lal2::clamp_at(t, a, cycles, x, &wave)));
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn track_from_leaves_out_the_start() {
        // the expected 2LAL buffer waveform, 50 mV off at t = 0 only
        let t = Timing::new(0.7, 1e-9);
        let (fam, cell) = (Family::Lal2, Cell::Buffer);
        let pat = s2lal::pattern(cell, false);
        let cycles = 2 * pat.len();
        let end = cycles as f64 * t.cycle();
        let n = 40000;
        let time: Vec<f64> = (0..=n).map(|k| k as f64 * end / n as f64).collect();
        let mut tab = Table::new();
        for (node, is_hat, active) in output_rails(fam, cell, &pat, cycles) {
            let v: Vec<f64> = time
                .iter()
                .map(|&x| {
                    let h = expected_hat(cell, &t, &active, x);
                    if is_hat { h } else { t.vdd - h }
                })
                .collect();
            tab.insert(format!("v({node})"), v);
        }
        for col in tab.values_mut() {
            col[0] += 0.05;
        }
        tab.insert("time".into(), time);
        let whole = track(&tab, fam, cell, &t, &pat, cycles).unwrap().unwrap();
        let from = pat.len() as f64 * t.cycle();
        let win = track_from(&tab, fam, cell, &t, &pat, cycles, from)
            .unwrap()
            .unwrap();
        assert!(
            whole.0 > 0.07 && track_time(&whole.1) == Some(0.0),
            "{whole:?}"
        );
        assert!(
            win.0 < 1e-3 && track_time(&win.1).unwrap() >= from,
            "{win:?}"
        );
    }

    #[test]
    fn expected_output_follows_the_bank_edges() {
        // with a harmonic bank the clock is above 0 at the start of its
        // rising tick: the expected output of an active cycle is the clock
        // there, of an inactive one 0
        let b = crate::harmonic::Bank::lanczos(9);
        let t = Timing::new(0.5, 1e-8).with_shape(Shape::Harmonic(b));
        let at = ACT as f64 * t.tick();
        let clk = t.hat_at(ACT, at);
        assert!(clk > 0.01, "{clk}");
        let e = expected_hat(Cell::Buffer, &t, &[true, false], at);
        assert!((e - clk).abs() < 1e-15);
        assert_eq!(expected_hat(Cell::Buffer, &t, &[false, true], at), 0.0);
        // before the trapezoid's rising tick the bank already rises
        let early = (ACT as f64 - 0.2) * t.tick();
        let rising = t.hat_at(ACT, early);
        assert!(rising > 1e-3, "{rising}");
        assert!((expected_hat(Cell::Buffer, &t, &[true, false], early) - rising).abs() < 1e-15);
        // the next cycle's pulse belongs to cycle 1
        let x = at + t.cycle();
        assert!((expected_hat(Cell::Buffer, &t, &[false, true], x) - clk).abs() < 1e-15);
    }

    #[test]
    fn track_location_time() {
        assert_eq!(
            track_time("q0h = 0.0302 V (expected 0.0000 V) at 0e0 s"),
            Some(0.0)
        );
        assert_eq!(
            track_time("q1h = 0.1 V (expected 0 V) at 1.9375e-7 s"),
            Some(1.9375e-7)
        );
        assert_eq!(track_time(""), None);
    }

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
        let outs = expected_outputs(Family::S2lal, Cell::Buffer, &t, &pat, 4, 3.0 * tick);
        // cycle 0 has A = 0: q0 active, q1 inactive
        assert!(outs.contains(&("q0h".into(), 0.7)) && outs.contains(&("q1c".into(), 0.7)));
        let ins = input_levels(Family::S2lal, Cell::Buffer, &t, &pat, 4, 3.0 * tick);
        assert!(ins.contains(&("a0h".into(), 0.7)) && ins.contains(&("a1h".into(), 0.0)));
        // 2LAL: hat wires and the helper clamp of φ_1 (low in tick 3)
        let ins2 = input_levels(Family::Lal2, Cell::Buffer, &t, &pat, 4, 3.0 * tick);
        assert_eq!(ins2.len(), 3);
        assert!(ins2.contains(&("cl1".into(), 0.0)) && ins2.contains(&("a0h".into(), 0.7)));
        let outs2 = expected_outputs(Family::Lal2, Cell::Buffer, &t, &pat, 4, 3.0 * tick);
        assert_eq!(outs2, [("q0h".into(), 0.7), ("q1h".into(), 0.0)]);
        // the null cycle 1: every output inactive
        let outs = expected_outputs(Family::S2lal, Cell::Buffer, &t, &pat, 4, (8.0 + 3.0) * tick);
        assert!(
            outs.iter()
                .all(|(n, v)| (n.ends_with('h') && *v == 0.0) || (n.ends_with('c') && *v == 0.7))
        );
    }
}
