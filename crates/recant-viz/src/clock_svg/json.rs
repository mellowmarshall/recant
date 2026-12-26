//! Deterministic RFC 8259 JSON timeline serializer for resonant power-clock diagrams.

use std::fmt::Write;

use super::{CLOCK_SVG_JSON_SCHEMA, ClockSvgError, ClockTimelineData};
use crate::markup::push_json_str;

fn push_json_f64(out: &mut String, v: f64) -> Result<(), ClockSvgError> {
    if !v.is_finite() {
        return Err(ClockSvgError::NonFiniteOrInvalidMetric(format!(
            "non-finite JSON float {v}"
        )));
    }
    if v.abs() < 5e-18 {
        out.push_str("0.0");
    } else if v.abs() < 1e-4 || v.abs() >= 1e7 {
        let _ = write!(out, "{v:.9e}");
    } else {
        let _ = write!(out, "{v:.9}");
    }
    Ok(())
}

/// Serialize `data` into deterministic RFC 8259 JSON.
pub fn render_clock_json(data: &ClockTimelineData) -> Result<String, ClockSvgError> {
    data.validate()?;
    let s = &data.spec;
    let sw = &s.sweep;
    let mut out = String::with_capacity(
        2048 + data.phases.len() * (s.samples_per_cycle * 14 + 64) + sw.points.len() * 240,
    );
    out.push_str("{\"schema\":");
    push_json_str(&mut out, CLOCK_SVG_JSON_SCHEMA);
    out.push_str(",\"title\":");
    push_json_str(&mut out, &s.title);
    out.push_str(",\"protocol\":");
    push_json_str(&mut out, s.protocol.as_str());
    out.push_str(",\"waveform\":");
    push_json_str(&mut out, s.shape.as_str());
    out.push_str(",\"provenance\":");
    push_json_str(&mut out, &s.provenance.banner_tag());
    out.push_str(",\"calibrated\":");
    out.push_str(if s.provenance.is_calibrated() {
        "true"
    } else {
        "false"
    });
    out.push_str(",\"provenance_source\":");
    push_json_str(&mut out, s.provenance.source());
    out.push_str(",\"vdd_v\":");
    push_json_f64(&mut out, s.config.vdd_v)?;
    out.push_str(",\"nominal_frequency_hz\":");
    push_json_f64(&mut out, s.config.nominal_frequency_hz)?;
    let _ = write!(
        out,
        ",\"phase_count\":{},\"samples_per_cycle\":{},\"reference_droop_5deg\":",
        s.protocol.phase_count(),
        s.samples_per_cycle
    );
    push_json_f64(&mut out, data.reference_droop_5deg)?;
    out.push_str(",\"slope_ratio\":");
    push_json_f64(&mut out, data.slope_ratio)?;

    out.push_str(",\"windows\":[");
    for (i, w) in data.windows.iter().enumerate() {
        if i > 0 {
            out.push(',');
        }
        let _ = write!(out, "{{\"phase\":{},\"kind\":", w.phase);
        push_json_str(&mut out, w.kind.as_str());
        out.push_str(",\"tick_start\":");
        push_json_f64(&mut out, w.tick_start)?;
        out.push_str(",\"tick_end\":");
        push_json_f64(&mut out, w.tick_end)?;
        out.push('}');
    }

    out.push_str("],\"phases\":[");
    for (i, ph) in data.phases.iter().enumerate() {
        if i > 0 {
            out.push(',');
        }
        let peak_v = ph.volts.iter().copied().fold(f64::NEG_INFINITY, f64::max);
        let min_v = ph.volts.iter().copied().fold(f64::INFINITY, f64::min);
        let _ = write!(out, "{{\"index\":{},\"name\":", ph.index);
        push_json_str(&mut out, &ph.name);
        out.push_str(",\"peak_v\":");
        push_json_f64(&mut out, peak_v)?;
        out.push_str(",\"min_v\":");
        push_json_f64(&mut out, min_v)?;
        out.push_str(",\"volts\":[");
        for (j, &v) in ph.volts.iter().enumerate() {
            if j > 0 {
                out.push(',');
            }
            push_json_f64(&mut out, v)?;
        }
        out.push_str("]}");
    }

    out.push_str("],\"tank_sweep\":{\"nominal_recovery_efficiency\":");
    push_json_f64(&mut out, sw.nominal_recovery_efficiency)?;
    out.push_str(",\"min_recovery_efficiency\":");
    push_json_f64(&mut out, sw.min_recovery_efficiency)?;
    out.push_str(",\"max_recovery_degradation\":");
    push_json_f64(&mut out, sw.max_recovery_degradation)?;
    out.push_str(",\"worst_recovery_margin\":");
    push_json_f64(&mut out, sw.worst_recovery_margin)?;
    out.push_str(",\"max_non_adiabatic_loss_j\":");
    push_json_f64(&mut out, sw.max_non_adiabatic_loss_j)?;
    let _ = write!(
        out,
        ",\"lock_violations\":{},\"margin_violations\":{},\"points\":[",
        sw.lock_violations, sw.margin_violations
    );
    for (i, pt) in sw.points.iter().enumerate() {
        if i > 0 {
            out.push(',');
        }
        out.push_str("{\"frequency_hz\":");
        push_json_f64(&mut out, pt.frequency_hz)?;
        out.push_str(",\"phase_skew_rad\":");
        push_json_f64(&mut out, pt.phase_skew_rad)?;
        out.push_str(",\"load_mismatch_frac\":");
        push_json_f64(&mut out, pt.load_mismatch_frac)?;
        out.push_str(",\"charge_recovery_efficiency\":");
        push_json_f64(&mut out, pt.charge_recovery_efficiency)?;
        out.push_str(",\"total_loss_j\":");
        push_json_f64(&mut out, pt.total_loss_j)?;
        out.push_str(",\"non_adiabatic_loss_j\":");
        push_json_f64(&mut out, pt.non_adiabatic_loss_j)?;
        let _ = write!(
            out,
            ",\"within_adler_lock\":{},\"within_recovery_margin\":{}}}",
            pt.within_adler_lock, pt.within_recovery_margin
        );
    }
    out.push_str("]}}");
    Ok(out)
}
