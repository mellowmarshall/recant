use crate::{Result, Run, circuit::Circuit, reference::Reference, shooting::Orbit};
use std::f64::consts::TAU;

pub struct Parity {
    pub core_pct: f64,
    pub battery_pct: f64,
    pub channel_pct: f64,
    pub gap_delta_pct: f64,
    pub recovery_pct: f64,
    pub spice_phase_diff_deg: f64,
    pub spice_quad_phase_err_deg: f64,
    pub peak_mv: f64,
    pub period_pct: f64,
    pub residual_pct: f64,
}

pub fn bits(c: &Circuit, trace: &[Vec<f64>]) -> Result<usize> {
    let steps = trace.len() / c.orbit;
    for b in &c.bits {
        for cycle in 0..c.orbit {
            let pos = cycle * steps + (b.phase + 1) * steps / 4 - 1;
            let [a, d] = b.pair.map(|i| trace[pos][i]);
            let expected = b.values[cycle % b.values.len()];
            if usize::from(d > a) != expected
                || !(a - d).abs().is_finite()
                || (a - d).abs() < c.vdd / 2.
            {
                return Err(format!(
                    "bad bit {} cycle {cycle}: {a} {d}, expected {expected}",
                    c.names[b.pair[0]]
                ));
            }
        }
    }
    for group in c.memory.as_chunks::<10>().0 {
        for row in trace {
            if (row[group[0]] - c.vdd).abs() > 0.12 * c.vdd || row[group[1]].abs() > 0.12 * c.vdd {
                return Err("lost SRAM state".into());
            }
        }
        for i in [4, 6, 8] {
            let b = c.bits.iter().find(|b| b.pair[1] == group[i]).unwrap();
            for cycle in 0..c.orbit {
                let v = &trace[cycle * steps + (b.phase + 1) * steps / 4 - 1];
                if (v[group[i]] - c.vdd).abs() > 0.12 * c.vdd
                    || v[group[i + 1]].abs() > 0.12 * c.vdd
                {
                    return Err("SRAM read failed".into());
                }
            }
        }
    }
    Ok(c.bits.len() * c.orbit)
}

pub(crate) fn fundamental(v: &[Vec<f64>], i: usize, orbit: usize) -> (f64, f64) {
    let n = v.len() as f64;
    let mut a = 0.;
    let mut b = 0.;
    for (k, row) in v.iter().enumerate() {
        let (s, c) = (-TAU * (k + 1) as f64 * orbit as f64 / n).sin_cos();
        a += row[i] * c;
        b += row[i] * s;
    }
    (2. * a / n, 2. * b / n)
}

pub fn quadrature(c: &Circuit, trace: &[Vec<f64>]) -> Result<f64> {
    let phases: [_; 4] = std::array::from_fn(|k| fundamental(trace, 12 + k, c.orbit));
    let mut error = 0_f64;
    for (k, &(a, b)) in phases.iter().enumerate() {
        let amplitude = a.hypot(b);
        if !amplitude.is_finite() || amplitude < 0.2 * c.vdd {
            return Err("insufficient clock amplitude".into());
        }
        let (x, y) = phases[(k + 1) % 4];
        let skew = (a * x + b * y).atan2(b * x - a * y);
        error = error.max(skew.to_degrees().abs());
    }
    Ok(error)
}

pub fn loads(c: &Circuit, r: &Orbit) -> [f64; 4] {
    std::array::from_fn(|k| {
        let (a, b) = fundamental(&r.trace, 12 + k, c.orbit);
        let (x, y) = fundamental(&r.trace, 4 + k, c.orbit);
        (a * y - b * x) * r.period / ((a * a + b * b) * TAU * c.r[k] * c.copies as f64)
    })
}

fn relative(x: f64, y: f64) -> f64 {
    100. * (x / y - 1.)
}

pub fn compare(o: &Run, r: &Orbit, g: &Reference) -> Result<Parity> {
    let c = &o.cell;
    bits(c, &g.trace)?;
    let mut phase = 0_f64;
    for k in 12..16 {
        let (a, b) = fundamental(&r.trace, k, c.orbit);
        let (x, y) = fundamental(&g.trace, k, c.orbit);
        phase = phase.max((b * x - a * y).atan2(a * x + b * y).to_degrees().abs());
    }
    let mut peak = 0_f64;
    for (fast, gold) in r.trace.iter().zip(&g.trace) {
        for (v, w) in fast.iter().zip(gold) {
            if !v.is_finite() || !w.is_finite() {
                return Err("nonfinite waveform".into());
            }
            peak = peak.max((v - w).abs());
        }
    }
    let (e, s) = (&r.ledger, &g.ledger);
    let channel_pct = relative(e.conduction(), s.conduction());
    let gap_delta_pct = 100. * (s.conduction() / s.core - e.conduction() / e.core);
    let residual_pct = [channel_pct, gap_delta_pct, e.tellegen(), e.network()]
        .into_iter()
        .map(f64::abs)
        .fold(0., f64::max);
    let p = Parity {
        core_pct: relative(e.core, s.core),
        battery_pct: relative(e.battery, s.battery),
        spice_phase_diff_deg: phase,
        spice_quad_phase_err_deg: quadrature(c, &g.trace)?,
        peak_mv: peak * 1000.,
        period_pct: relative(r.period, g.period),
        recovery_pct: relative(e.recovery(), s.recovery()),
        channel_pct,
        gap_delta_pct,
        residual_pct,
    };
    if !(s.core > 0.
        && s.battery > 0.
        && s.conduction() > 0.
        && s.network().abs() <= 1.
        && g.closure <= 0.01
        && p.battery_pct.abs() <= 5.
        && p.period_pct.abs() <= 0.2
        && p.channel_pct.abs() <= 1.
        && p.gap_delta_pct.abs() <= 1.
        && p.residual_pct <= 1.
        && p.recovery_pct.abs() <= 1.
        && p.peak_mv <= 25.)
    {
        return Err(format!(
            "reference mismatch: closure {:.4} mV, network {:.4}%, battery {:.4}%, channel {:.4}%, gap {:.4} pp, peak {:.4} mV, recovery {:.4}%, period {:.4}%",
            g.closure * 1000.,
            s.network(),
            p.battery_pct,
            p.channel_pct,
            p.gap_delta_pct,
            p.peak_mv,
            p.recovery_pct,
            p.period_pct
        ));
    }
    let baseline = matches!(o.kind.as_str(), "fredkin" | "sram");
    let limit = if baseline { 0.5 } else { 1. };
    if !(p.core_pct.abs() <= limit && p.spice_phase_diff_deg <= if baseline { 0.01 } else { 0.5 }) {
        return Err(format!(
            "core deviation {}%, phase {} degrees",
            p.core_pct, p.spice_phase_diff_deg
        ));
    }
    if o.kind == "xor" && peak > 0.01 * c.vdd {
        return Err("XOR waveform exceeds 1% of VDD".into());
    }
    if c.mos.iter().any(|m| m.weak)
        && !(s.weak > 0.
            && relative(e.weak, s.weak).abs() <= 1.
            && (c.low == 0. || (e.reverse - s.reverse).abs() <= 0.01 * s.reverse))
    {
        return Err(format!(
            "weak ground mismatch: {} vs {} J, reverse {} vs {} J",
            e.weak, s.weak, e.reverse, s.reverse
        ));
    }
    Ok(p)
}
