#![doc = "Two-harmonic flat-top clock and sustainer PWL waveform generators for GF180MCU R4LAL."]

use std::f64::consts::PI;
use std::fmt::Write;

use super::Gf180Error;
use super::spec::R4lalSpec;
use super::tank::{TankSpec, pulse_edge_s};

fn flat_top_unit(phase_idx: usize, t_s: f64, w: f64, skew_rad: f64) -> f64 {
    let th = w * t_s - (phase_idx as f64) * (0.5 * PI) - (0.25 * PI) + skew_rad;
    (9.0 / 8.0) * (th.sin() + (3.0 * th).sin() / 9.0)
}

fn push_pwl_knot(knots: &mut Vec<(String, f64)>, t_s: f64, val: f64) -> Result<(), Gf180Error> {
    if !t_s.is_finite() || !val.is_finite() || t_s < 0.0 {
        return Err(Gf180Error::InvalidParameter("pwl knot"));
    }
    let key = format!("{t_s:.12e}");
    if let Some((prev_key, prev_val)) = knots.last() {
        if *prev_key == key {
            if (*prev_val - val).abs() <= 1e-9 {
                return Ok(());
            }
            return Err(Gf180Error::InvalidParameter("pwl knot collision"));
        }
        let prev_t: f64 = prev_key
            .parse()
            .map_err(|_| Gf180Error::InvalidParameter("pwl knot"))?;
        let cur_t: f64 = key
            .parse()
            .map_err(|_| Gf180Error::InvalidParameter("pwl knot"))?;
        if cur_t <= prev_t {
            return Err(Gf180Error::InvalidParameter("pwl monotonicity"));
        }
    }
    knots.push((key, val));
    Ok(())
}

fn write_pwl(out: &mut String, name: &str, node: &str, knots: &[(String, f64)]) {
    let _ = write!(out, "{name} {node} 0 PWL(");
    for (idx, (t_str, v)) in knots.iter().enumerate() {
        if idx > 0 {
            out.push(' ');
        }
        let _ = write!(out, "{t_str} {v:.6}");
    }
    out.push_str(")\n");
}

#[doc = "Append four ideal two-harmonic flat-top (w + 3w) PWL voltage sources and return stop time."]
pub fn append_ideal_clocks(
    out: &mut String,
    spec: &R4lalSpec,
    skew_frac: f64,
    reverse_at: Option<usize>,
    pause_at_s: Option<f64>,
    pause_dur_s: f64,
) -> Result<f64, Gf180Error> {
    let period = 1.0 / spec.freq_hz;
    let tick = 0.25 * period;
    let w = 2.0 * PI * spec.freq_hz;
    let spp: usize = 64;
    let t_end = (spec.total_cycles as f64) * period
        + if pause_at_s.is_some() {
            pause_dur_s
        } else {
            0.0
        };

    let mut ts_grid = Vec::with_capacity(spec.total_cycles * spp + 8);
    ts_grid.push(0.0);
    ts_grid.push(0.48 * tick);
    let mut t_cur = 0.5 * tick;
    let dt = period / spp as f64;
    while t_cur <= t_end + 1e-12 {
        if let Some(pt) = pause_at_s
            && t_cur > pt + 100e-9
            && t_cur < pt + pause_dur_s - 100e-9
        {
            ts_grid.push(pt + pause_dur_s - 50e-9);
            t_cur = pt + pause_dur_s;
            continue;
        }
        ts_grid.push(t_cur);
        t_cur += dt;
    }

    for k in 0..4 {
        let sign = if k % 2 == 1 { 1.0 } else { -1.0 };
        let skew_rad = skew_frac * (0.5 * PI) * sign;
        let mut knots = Vec::with_capacity(ts_grid.len());
        push_pwl_knot(&mut knots, 0.0, 0.0)?;
        for &ts in &ts_grid[1..] {
            let tc = if ts <= 0.49 * tick {
                0.5 * tick
            } else {
                let unpaused = match pause_at_s {
                    Some(pt) if ts <= pt => ts,
                    Some(pt) if ts <= pt + pause_dur_s => pt,
                    Some(_) => ts - pause_dur_s,
                    None => ts,
                };
                match reverse_at {
                    Some(rev) if unpaused > (rev as f64) * period => {
                        2.0 * (rev as f64) * period - unpaused
                    }
                    _ => unpaused,
                }
            };
            let v = 0.5 * spec.vdd_v * (1.0 + flat_top_unit(k, tc, w, skew_rad));
            push_pwl_knot(&mut knots, ts, v)?;
        }
        write_pwl(out, &format!("Vp{k}"), &format!("p{k}"), &knots);
    }
    Ok(t_end)
}

#[doc = "Append one periodic shoulder-pulse PWL command driving a sustainer gate inverter chain."]
pub fn append_pulse_pwl(
    out: &mut String,
    name: &str,
    node: &str,
    centers: &[f64],
    spec: &R4lalSpec,
    tank: TankSpec,
    active_low: bool,
) -> Result<(), Gf180Error> {
    let period = 1.0 / spec.freq_hz;
    let ramp_end = 1.10 * period;
    let pulse_guard = 1.12 * period;
    let (hi, lo) = if active_low {
        (0.0, spec.vdd_v)
    } else {
        (spec.vdd_v, 0.0)
    };
    let tr = pulse_edge_s(spec.freq_hz);
    let mut events: Vec<(f64, f64)> = Vec::new();
    for cyc in 1..=spec.total_cycles {
        for &tc in centers {
            let a = (cyc as f64) * period + tc - 0.5 * tank.pulse_width_s;
            let b = (cyc as f64) * period + tc + 0.5 * tank.pulse_width_s;
            if a - tr > pulse_guard && b + tr < ((spec.total_cycles as f64) + 0.5) * period {
                events.push((a, b));
            }
        }
    }
    events.sort_by(|x, y| x.0.total_cmp(&y.0));
    let mut merged: Vec<(f64, f64)> = Vec::with_capacity(events.len());
    for (a, b) in events {
        if let Some(last) = merged.last_mut()
            && a <= last.1 + 2.0 * tr
        {
            last.1 = last.1.max(b);
            continue;
        }
        merged.push((a, b));
    }

    let mut knots = Vec::with_capacity(merged.len() * 4 + 4);
    push_pwl_knot(&mut knots, 0.0, 0.0)?;
    push_pwl_knot(&mut knots, period, 0.0)?;
    push_pwl_knot(&mut knots, ramp_end, lo)?;
    let mut prev = ramp_end;
    for (a, b) in merged {
        if a - tr > prev + 1e-13 {
            push_pwl_knot(&mut knots, a - tr, lo)?;
        }
        push_pwl_knot(&mut knots, a, hi)?;
        push_pwl_knot(&mut knots, b, hi)?;
        push_pwl_knot(&mut knots, b + tr, lo)?;
        prev = b + tr;
    }
    push_pwl_knot(&mut knots, ((spec.total_cycles + 1) as f64) * period, lo)?;
    write_pwl(out, name, node, &knots);
    Ok(())
}
