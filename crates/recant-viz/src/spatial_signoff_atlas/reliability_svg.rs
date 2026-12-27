use super::{Atlas, SignoffAtlasError as Error, svg::Panel};
use crate::panel::text;
use recant_sim::spatial_transient::TransientVerdict;

pub(super) fn status(v: TransientVerdict) -> &'static str {
    match v {
        TransientVerdict::Pass => "Pass",
        TransientVerdict::ThermalCapViolation => "Junction",
        TransientVerdict::ClockQViolation => "Clock Q",
        TransientVerdict::LinkMarginViolation => "Link",
        TransientVerdict::ThermalRunaway { .. } => "Runaway",
    }
}

pub(super) fn render(atlas: &Atlas) -> Result<String, Error> {
    let d = &atlas.data;
    let end = 116.0 + d.aging.len() as f64 * 58.0;
    let height = end + 116.0 + d.cryo.len() as f64 * 36.0;
    let mut p = Panel::new(
        "reliability",
        height,
        "Aging · junction limits and lifetime",
        "Red marks cutoff. Runaway uses only accepted steps. A dash means no aged replay.",
    )?;
    let note = format!(
        "{} year mission   ·   {} paired draws per scenario   ·   Margin = shortest channel MTTF less mission duration",
        crate::panel::short(d.mission_years),
        d.samples
    );
    text(&mut p.doc, 28.0, 68.0, "ink", &note);
    p.headings(
        94.0,
        &[
            (28.0, "Scenario"),
            (270.0, "Peak / cutoff °C"),
            (500.0, "Max ΔVth (V)"),
            (616.0, "MTTF (yr)"),
            (726.0, "Margin (yr)"),
            (850.0, "Initial / aged"),
        ],
    );
    let max = d
        .aging
        .iter()
        .flat_map(|r| [r.peak_c, r.cutoff_c])
        .fold(0.0, f64::max);
    for (i, r) in d.aging.iter().enumerate() {
        let y = 123.0 + i as f64 * 58.0;
        p.divider(y - 18.0);
        p.row("aging", i, &r.name);
        p.label(28.0, y, "name", &r.name, 30);
        p.metric(270.0, y, "peak_c", r.peak_c);
        p.metric(375.0, y, "cutoff_c", r.cutoff_c);
        p.bar(270.0, y + 21.0, 194.0, "track", "thermal_scale")?;
        p.bar(270.0, y + 21.0, 194.0 * (r.peak_c / max), "m1", "peak_c")?;
        p.marker(
            270.0 + 194.0 * (r.cutoff_c / max),
            y + 21.0,
            "cutoff_c",
            r.cutoff_c,
        )?;
        p.metric(500.0, y, "shift_v", r.shift_v);
        p.metric(616.0, y, "mttf_years", r.mttf_years);
        p.metric(726.0, y, "margin_years", r.mttf_years - d.mission_years);
        p.label(850.0, y, "bol", status(r.bol), 8);
        p.label(930.0, y, "eol", r.eol.map_or("—", status), 8);
        let passes = format!("Paired passes   {} → {}", r.bol_pass, r.eol_pass);
        text(&mut p.doc, 28.0, y + 21.0, "", &passes);
        p.doc.close();
    }
    text(
        &mut p.doc,
        28.0,
        end + 14.0,
        "title",
        "Isothermal operating points",
    );
    text(
        &mut p.doc,
        28.0,
        end + 35.0,
        "",
        "The low-temperature extrapolation excludes cooling costs, freeze-out and slope saturation. Energy bars use a common linear scale.",
    );
    p.headings(
        end + 66.0,
        &[
            (28.0, "Ambient (K)"),
            (202.0, "Optimum (Hz)"),
            (412.0, "Tank Q"),
            (556.0, "Minimum energy (J / word)"),
        ],
    );
    let max_j = d.cryo.iter().map(|r| r.min_energy_j).fold(0.0, f64::max);
    for (i, c) in d.cryo.iter().enumerate() {
        let y = end + 96.0 + i as f64 * 36.0;
        p.row("cryo", i, "Isothermal");
        p.metric(28.0, y, "temperature_k", c.temperature_k);
        p.metric(202.0, y, "f_opt_hz", c.f_opt_hz);
        p.metric(412.0, y, "tank_q", c.tank_q);
        p.metric(556.0, y, "min_energy_j", c.min_energy_j);
        p.bar(676.0, y, 312.0, "track", "energy_scale")?;
        p.bar(
            676.0,
            y,
            312.0 * (c.min_energy_j / max_j),
            "m0",
            "min_energy_j",
        )?;
        p.doc.close();
    }
    Ok(p.doc.finish())
}
