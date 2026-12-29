use crate::{
    Result,
    case::Case,
    energy::Energy,
    metrology::{Cycle, Logic, quadrature},
    raw::Trace,
};
use serde_json::{Value, json};

fn extrema(t: &Trace, wave: &[f64], row: &Cycle) -> [f64; 2] {
    let lo = t.t.partition_point(|x| *x < row.a);
    let hi = t.t.partition_point(|x| *x < row.b);
    let a = t.at(row.a).get(wave);
    let b = t.at(row.b).get(wave);
    wave[lo..hi]
        .iter()
        .fold([a.max(b), a.min(b)], |[high, low], &v| {
            [high.max(v), low.min(v)]
        })
}

fn retention(t: &Trace, rows: &[Cycle], vdd: f64) -> Result<[Option<f64>; 4]> {
    let width = 6.min(rows.len() / 2);
    let mut changes = [0_f64; 4];
    for k in 0..4 {
        let wave = t.wave(&format!("d_ck{k}"))?;
        let levels: Vec<_> = rows.iter().map(|r| extrema(t, wave, r)).collect();
        for j in 0..2 {
            let mean = levels[..width].iter().map(|x| x[j]).sum::<f64>() / width as f64;
            let base = mean - vdd / 2.;
            if !base.is_finite() || (if j == 0 { base } else { -base }) <= 0. {
                return Ok([None; 4]);
            }
            for x in &levels[width..] {
                let diff = 100. * ((x[j] - vdd / 2.) - base) / base;
                if !diff.is_finite() {
                    return Ok([None; 4]);
                }
                changes[j] = changes[j].max(-diff);
                changes[j + 2] = changes[j + 2].max(diff);
            }
        }
    }
    Ok(changes.map(Some))
}

pub(crate) fn stability(
    t: &Trace,
    c: &Case,
    rows: &[Cycle],
    oscillating: bool,
    book: Option<&Energy>,
) -> Result<Value> {
    let minimum = c.min_cycles.max(if c.endurance_required { 100 } else { 3 });
    let period = 1. / c.freq_hz;
    let mut result = json!({"cycles":rows.len(),"min_cycles":minimum,"checks":{
        "min_cycles":rows.len()>=minimum,
        "trace_complete":t.end()>=c.enable_s+c.cycles*period-1e-6*period,
        "oscillation":oscillating,
        "phase_slips":rows.iter().all(|r|r.clean && r.peak.is_some())
    }});
    if rows.len() < 3 {
        return Ok(result);
    }
    let energy = book.ok_or("missing full-window ledger")?;
    let drain = energy
        .tank
        .filter(|_| energy.dissipated > 0.)
        .map(|x| 100. * x.abs() / energy.dissipated);
    let quad = quadrature(rows);
    for (name, value) in ["crest_droop", "trough_droop", "crest_rise", "trough_rise"]
        .into_iter()
        .zip(retention(t, rows, c.vdd)?)
    {
        result[format!("{name}_pct")] = json!(value);
        result["checks"][name] = json!(value.is_some_and(|v| v <= 2.));
    }
    result["tank_delta_J"] = json!(energy.tank);
    result["dissipated_J"] = json!(energy.dissipated);
    result["tank_drain_pct"] = json!(drain);
    result["residual_pct"] = json!(energy.residual_pct);
    result["residual_bat_pct"] = json!(energy.residual_bat_pct);
    result["quad_err_deg"] = json!(quad);
    result["checks"]["tank_drain"] = json!(drain.is_some_and(|v| v <= 1.));
    result["checks"]["steady_energy"] = json!(energy.closed());
    if c.gated() {
        result["checks"]["quadrature"] = json!(quad.is_some_and(|x| x <= c.quad_limit_deg));
    }
    Ok(result)
}

pub(crate) fn judge(out: &mut Value, c: &Case, logic: &Logic) {
    if c.gated() || out.get("stability").is_some() {
        let s = &out["stability"];
        let mut failed: Vec<_> = s["checks"]
            .as_object()
            .into_iter()
            .flatten()
            .filter_map(|(name, value)| (value != true).then_some(name.clone()))
            .collect();
        failed.sort();
        let n = s["cycles"].as_u64().unwrap_or(0);
        if n == 0 || n > logic.words as u64 || logic.word_errors != 0 {
            failed.push("words".into());
        }
        if logic.rail_checks == 0 || logic.bad_rails != 0 {
            failed.push("rails".into());
        }
        let stable = failed.is_empty() && s["checks"].is_object();
        out["stability_failures"] = json!(failed);
        out["tank_stable"] = json!(stable);
        if c.gated() {
            out["verdicts"]["tank_stable"] = json!(stable);
        }
    }
    let pass = out["verdicts"]
        .as_object()
        .is_some_and(|v| !v.is_empty() && v.values().all(|x| x == true));
    out["passed"] = json!(pass);
    out["endurance_verified"] = json!(c.endurance_required && pass);
}
