//! Self-contained HTML5 with a matching, inert RFC 8259 metadata block.

use std::fmt::Write;

use recant_engine::hybrid_partition::HybridPartitionReport;
use recant_sim::optical_yield::{YieldMetrics, YieldPoint};
use recant_sim::tank_transient::{TankSample, TankTransientReport};

use crate::gals_wdm_svg::{GalsTimeline, render_gals_wdm_svg};
use crate::markup::{Doc, push_json_str};
use crate::panel::BADGE;
use crate::yield_hybrid_svg::render_yield_hybrid_svg;
use crate::{VizError, tank_transient_svg};

/// Inputs for one dashboard. Supply the samples received with the
/// corresponding report from `simulate_with_samples` in callback order.
pub struct MultiarchDashboard<'a> {
    /// Verified FFT modes in display order.
    pub timeline: &'a GalsTimeline,
    /// Full-burst ledger.
    pub tank: &'a TankTransientReport,
    /// RK4 observations, possibly an empty or partial burst.
    pub samples: &'a [TankSample],
    /// Paired fabrication results in simulation order.
    pub yields: &'a [YieldPoint],
    /// Chosen stage placement and uniform baselines.
    pub partition: &'a HybridPartitionReport,
}

/// The same metadata is available separately and inside the page's template.
#[derive(Debug, PartialEq, Eq)]
pub struct DashboardOutput {
    /// HTML with three standalone inline SVGs. No active content.
    pub html: String,
    /// Exact numeric metadata, independent of plot dimensions and tick labels.
    pub json: String,
}

fn policy(out: &mut String, m: YieldMetrics) {
    let f = m.fidelity;
    let _ = write!(
        out,
        r#"{{"yield_99":{:?},"yield_95":{:?},"yield_90":{:?},"energy_per_op_j":{:?}}}"#,
        f.yield_99, f.yield_95, f.yield_90, m.energy_per_op_j
    );
}

/// Engine report serializers already quote JSON strings, but XML forbids
/// some legal JSON characters. Unicode escapes preserve their original values.
fn xml_safe_json(json: &str) -> String {
    let mut out = String::with_capacity(json.len());
    for c in json.chars() {
        if matches!(c, '<' | '>' | '&' | '\'' | '\u{fffe}' | '\u{ffff}') || c.is_control() {
            let _ = write!(out, "\\u{:04x}", c as u32);
        } else {
            out.push(c);
        }
    }
    out
}

impl MultiarchDashboard<'_> {
    fn summary(&self, charge: Option<f64>) -> String {
        let mut out = format!(
            r#"{{"schema":"recant.viz.multiarch.v1","provenance":"{BADGE}","exact_parity":{},"gals":{},"tank":{},"charge_residual_c":{},"sample_columns":["phase","cycle","time_s","voltage_v","current_a","jitter_s"],"samples":["#,
            !self.timeline.report().rows.is_empty(),
            self.timeline.report().to_json().trim(),
            self.tank.to_json().trim(),
            charge.map_or_else(|| "null".to_string(), |v| format!("{v:?}"))
        );
        for (i, s) in self.samples.iter().enumerate() {
            if i != 0 {
                out.push(',');
            }
            let _ = write!(
                out,
                "[{},{},{:?},{:?},{:?},{:?}]",
                s.phase, s.cycle, s.time_s, s.voltage_v, s.current_a, s.jitter_s
            );
        }
        out.push_str(r#"],"yield":["#);
        for (i, p) in self.yields.iter().enumerate() {
            if i != 0 {
                out.push(',');
            }
            let c = p.config;
            out.push_str(r#"{"tech":"#);
            push_json_str(&mut out, c.tech.key());
            let _ = write!(
                out,
                r#","seed":{},"samples":{},"sigma_phase_rad":{:?},"loss_db":{:?},"mzi_count":{},"untrimmed":"#,
                c.seed, c.samples, c.sigma_phase_rad, p.loss_db, p.mzi_count
            );
            policy(&mut out, p.untrimmed);
            out.push_str(r#","trimmed":"#);
            policy(&mut out, p.trimmed);
            out.push('}');
        }
        let _ = write!(out, r#"],"hybrid":{}}}"#, self.partition.to_json().trim());
        xml_safe_json(&out)
    }

    /// Validate and render all panels before emitting the summary. Every
    /// waveform row uses the field order declared in `sample_columns`.
    pub fn render(&self) -> Result<DashboardOutput, VizError> {
        let (tank, charge) = tank_transient_svg::render(self.tank, self.samples)?;
        let hybrid = render_yield_hybrid_svg(self.yields, self.partition)?;
        let gals = render_gals_wdm_svg(self.timeline);
        let json = self.summary(charge);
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
        doc.text_el("title", &[], "Recant · Multi-architecture report");
        doc.text_el(
            "style",
            &[],
            concat!(
                ":root{color-scheme:light dark}body{font:15px/1.5 system-ui,sans-serif;",
                "max-width:1080px;margin:2rem auto;padding:0 1rem}h1{font-size:1.6rem}",
                "section{margin:1.5rem 0;overflow:auto;border:1px solid #8886;border-radius:8px}",
                "svg{display:block;width:100%;min-width:880px;height:auto}"
            ),
        );
        doc.close();
        doc.open("body", &[]);
        doc.open("main", &[]);
        doc.text_el("h1", &[], "Recant · Multi-architecture report");
        doc.text_el("strong", &[], BADGE);
        doc.text_el("p", &[], "The link, resonator, fabrication and conversion models are analytical estimates. Digital costs use the simulated stage-2 ledger. No silicon measurements.");
        for svg in [&gals, &tank, &hybrid] {
            doc.open("section", &[]);
            doc.raw(svg);
            doc.close();
        }
        doc.text_el("template", &[("id", &"multiarch-summary")], &json);
        Ok(DashboardOutput {
            html: doc.finish(),
            json,
        })
    }
}
