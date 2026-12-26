#![doc = "A static signoff report with the same validated data in SVG and RFC 8259 JSON."]

mod demo;

use std::fmt::Write;

use crate::VizError;
use crate::markup::{Doc, push_json_str};
use crate::panel::{BADGE, label, short};
use crate::sobol_tornado_svg::{self as sobol, ARCHITECTURES, SobolWorkload};
use crate::thermal_bifurcation_svg::{self as thermal, ThermalBifurcation};

/// Analytical inputs. The note describes assumptions and source precision.
#[derive(Clone, Debug, PartialEq)]
pub struct SignoffDashboard {
    /// Experiment assumptions and source precision.
    pub note: String,
    /// Energy sensitivity and win rates by workload.
    pub workloads: Vec<SobolWorkload>,
    /// Stack limits and equilibrium samples.
    pub thermal: ThermalBifurcation,
}

/// Each standalone asset is also embedded verbatim or as escaped text in the page.
#[derive(Debug, PartialEq, Eq)]
pub struct SignoffOutput {
    /// Standalone sensitivity chart.
    pub sobol_svg: String,
    /// Standalone stability chart.
    pub thermal_svg: String,
    /// Self-contained report including an inert summary template.
    pub html: String,
    /// Exact values in chart order, before formatting for display.
    pub json: String,
}

fn rates(out: &mut String, values: &[f64; 5]) {
    out.push('[');
    for (j, rate) in values.iter().enumerate() {
        if j > 0 {
            out.push(',');
        }
        let _ = write!(out, "{rate}");
    }
    out.push(']');
}

fn summary(note: &str, workloads: &[SobolWorkload], data: &ThermalBifurcation) -> String {
    let mut out = format!(r#"{{"schema":"recant.viz.signoff.v1","provenance":"{BADGE}","note":"#);
    push_json_str(&mut out, note);
    out.push_str(r#","architectures":["#);
    for (i, name) in ARCHITECTURES.iter().enumerate() {
        if i > 0 {
            out.push(',');
        }
        push_json_str(&mut out, name);
    }
    out.push_str(r#"],"mean_win_rates":"#);
    rates(&mut out, &sobol::mean_shares(workloads));
    out.push_str(r#","workloads":["#);
    for (i, row) in workloads.iter().enumerate() {
        if i > 0 {
            out.push(',');
        }
        out.push_str(r#"{"name":"#);
        push_json_str(&mut out, &row.name);
        out.push_str(r#","win_rates":"#);
        rates(&mut out, &row.win_rates);
        out.push_str(r#","factors":["#);
        for (j, f) in row.factors.iter().enumerate() {
            if j > 0 {
                out.push(',');
            }
            let _ = write!(
                out,
                r#"{{"factor":"{}","s_i":{},"s_ti":{}}}"#,
                f.factor.label(),
                f.s_i,
                f.s_ti
            );
        }
        out.push_str("]}");
    }
    out.push_str(r#"],"thermal":{"label":"#);
    push_json_str(&mut out, &data.label);
    let nominal = data.nominal_r_th_k_per_w;
    let _ = write!(
        out,
        r#","t_max_k":{},"r_crit_k_per_w":{},"nominal_r_th_k_per_w":{nominal},"curves":["#,
        data.t_max_k, data.r_crit_k_per_w
    );
    for (i, curve) in data.curves.iter().enumerate() {
        if i > 0 {
            out.push(',');
        }
        let margin = 1.0
            - curve
                .nominal(nominal)
                .expect("validated nominal sample")
                .loop_gain;
        let _ = write!(
            out,
            r#"{{"tiers":{},"stability_margin":{margin},"points":["#,
            curve.tiers
        );
        for (j, point) in curve.points.iter().enumerate() {
            if j > 0 {
                out.push(',');
            }
            let _ = write!(
                out,
                r#"{{"r_th_k_per_w":{},"junction_k":{},"loop_gain":{},"state":"{:?}"}}"#,
                point.r_th_k_per_w, point.junction_k, point.loop_gain, point.state
            );
        }
        out.push_str("]}");
    }
    out.push_str("]}}");
    out
}

const STYLE: &str = concat!(
    ":root{color-scheme:light dark}body{margin:0 auto;padding:2rem 1rem 4rem;",
    "max-width:1080px;font:15px/1.55 system-ui,sans-serif;background:#f4f6f9;color:#182635}",
    "h1{margin:.3rem 0;font-size:1.8rem;letter-spacing:-.03em}strong{color:#ad3333}",
    "p{max-width:94ch;margin:.6rem 0 1.3rem}dl{display:flex;flex-wrap:wrap;margin:0;",
    "gap:1rem;background:#132d46;color:#f7fbff;border-radius:10px;padding:1.2rem}",
    "dl div{flex:1 0 10rem}dt{font-size:.82rem;color:#c4d7ed}dd{margin:0;font-size:1.35rem;",
    "font-weight:600;font-variant-numeric:tabular-nums}section{margin-top:1.4rem;overflow:auto;",
    "border:1px solid #8593a444;border-radius:10px}svg{display:block;width:100%;min-width:920px;height:auto}",
    "@media(prefers-color-scheme:dark){body{background:#111820;color:#e9eef7}strong{color:#ff9393}}"
);

impl SignoffDashboard {
    /// Validate first, then use one canonical ordering and precision for every output.
    pub fn render(&self) -> Result<SignoffOutput, VizError> {
        label(&self.note, "signoff note")?;
        let rows = sobol::canonical(&self.workloads)?;
        let data = self.thermal.canonical()?;
        let sobol_svg = sobol::draw(&rows);
        let thermal_svg = thermal::draw(&data);
        let json = summary(&self.note, &rows, &data);
        let mut doc = Doc::new();
        doc.raw("<!DOCTYPE html>\n");
        doc.open("html", &[("lang", &"en")]);
        doc.open("head", &[]);
        doc.leaf("meta", &[("charset", &"utf-8")]);
        doc.leaf(
            "meta",
            &[
                ("name", &"viewport"),
                ("content", &"width=device-width, initial-scale=1"),
            ],
        );
        let title = "Recant · Multi-architecture signoff";
        doc.text_el("title", &[], title);
        doc.text_el("style", &[], STYLE);
        doc.close();
        doc.open("body", &[]);
        doc.open("main", &[]);
        doc.text_el("strong", &[], BADGE);
        doc.text_el("h1", &[], title);
        doc.text_el("p", &[], &self.note);
        let r = data.nominal_r_th_k_per_w;
        let margin = data
            .curves
            .iter()
            .filter_map(|c| c.nominal(r))
            .map(|p| 1.0 - p.loop_gain)
            .fold(1.0, f64::min);
        doc.open("dl", &[]);
        for (key, value) in [
            ("Workloads", rows.len().to_string()),
            ("Nominal R_th", format!("{} K/W", short(r))),
            ("Minimum nominal 1 − G", short(margin)),
            (
                "Runaway reference",
                format!("{} K/W", short(data.r_crit_k_per_w)),
            ),
        ] {
            doc.open("div", &[]);
            doc.text_el("dt", &[], key);
            doc.text_el("dd", &[], &value);
            doc.close();
        }
        doc.close();
        for (name, svg) in [
            ("PVT sensitivity", &sobol_svg),
            ("Stack stability", &thermal_svg),
        ] {
            doc.open("section", &[("aria-label", &name)]);
            doc.raw(svg);
            doc.close();
        }
        doc.text_el("template", &[("id", &"signoff-summary")], &json);
        Ok(SignoffOutput {
            sobol_svg,
            thermal_svg,
            html: doc.finish(),
            json,
        })
    }
}
