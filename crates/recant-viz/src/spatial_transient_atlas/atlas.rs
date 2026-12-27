use super::{Atlas, AtlasError, Scenario, diagnostics_svg, manifest, panels, temperature_svg};
use crate::markup::Doc;
use crate::palette;
use crate::panel::{BADGE, invalid, short};

/// A static HTML page, its independent SVG assets and the exact JSON summary.
#[derive(Debug, PartialEq, Eq)]
pub struct AtlasOutput {
    /// Self-contained page with inline plots and an inert copy of the manifest.
    pub html: String,
    /// Deterministic RFC 8259 data in solver order.
    pub json: String,
    /// Trusted output names and standalone documents in reading order.
    pub svgs: Vec<(&'static str, String)>,
}

const CSS: &str = r#"
body.viz{margin:0;background:var(--surface);color:var(--ink);font:15px/1.55 system-ui,sans-serif}
main{max-width:1024px;margin:auto;padding:3rem 1rem}
header{border-bottom:2px solid var(--ink);padding-bottom:1rem}
strong{color:var(--flag)}
h1{font-size:clamp(1.8rem,4vw,2.7rem);line-height:1.1;margin:.65rem 0}
h2{font-size:1.35rem;margin:.75rem 0 .25rem;overflow-wrap:anywhere}
p{color:var(--ink2);max-width:84ch;margin:.35rem 0 1rem}
section{margin:2.2rem 0}
figure{margin:1rem 0;border:1px solid var(--grid);border-radius:8px;overflow:auto}
svg{display:block;width:100%;min-width:780px;height:auto}
summary{cursor:pointer;font-weight:600}
@media print{section,figure{break-inside:avoid}svg{min-width:0}}
"#;

fn section(doc: &mut Doc, title: &str, note: &str) {
    doc.open("section", &[]);
    doc.text_el("h2", &[], title);
    doc.text_el("p", &[], note);
}

fn figure(doc: &mut Doc, svg: &str) {
    doc.open("figure", &[]);
    doc.raw(svg);
    doc.close();
}

fn trajectory(doc: &mut Doc, run: &Scenario, plots: &[(&str, String)]) {
    let info = format!(
        "{}  ·  Peak {} °C  ·  {} of {} steps  ·  Time step {} µs",
        run.verdict(),
        short(run.peak()),
        run.result.completed_steps,
        run.config.steps,
        short(run.config.dt_s * 1e6)
    );
    section(doc, &run.name, &info);
    figure(doc, &plots[0].1);
    doc.open("details", &[]);
    doc.text_el(
        "summary",
        &[],
        "Energy residual, instantaneous power, clock Q and channel margins",
    );
    figure(doc, &plots[1].1);
    doc.close();
    doc.close();
}

impl Atlas {
    /// Validate every trajectory before producing any public artifact.
    pub fn render(&self) -> Result<AtlasOutput, AtlasError> {
        let names = [
            ("scenario_1_temperature.svg", "scenario_1_diagnostics.svg"),
            ("scenario_2_temperature.svg", "scenario_2_diagnostics.svg"),
            ("scenario_3_temperature.svg", "scenario_3_diagnostics.svg"),
            ("scenario_4_temperature.svg", "scenario_4_diagnostics.svg"),
        ];
        if self.scenarios.len() != names.len() || self.signoff.is_empty() {
            return Err(invalid("atlas", "incomplete benchmark suite"));
        }
        for run in &self.scenarios {
            run.validate()?;
        }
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
        doc.text_el("title", &[], "Edition 2028 · Spatial thermal atlas");
        doc.open("style", &[]);
        doc.raw(&palette::style());
        doc.raw(CSS);
        doc.close();
        doc.close();
        doc.open("body", &[("class", &"viz")]);
        doc.open("main", &[]);
        doc.open("header", &[]);
        doc.text_el("strong", &[], BADGE);
        doc.text_el("h1", &[], "Spatial thermal atlas");
        doc.text_el("p", &[], "Edition 2028 · Four backward Euler simulations show how junctions respond to step loads, bursts and leakage feedback. All results are analytical projections.");
        doc.close();
        let mut svgs = vec![("excursions.svg", panels::excursions(&self.scenarios))];
        figure(&mut doc, &svgs[0].1);
        for (run, (temp, diagnostics)) in self.scenarios.iter().zip(names) {
            let pair = [
                (temp, temperature_svg(run)?),
                (diagnostics, diagnostics_svg(run)?),
            ];
            trajectory(&mut doc, run, &pair);
            svgs.extend(pair);
        }
        section(
            &mut doc,
            "Multi-fabric signoff",
            "The independent steady-state yield suite includes a stressed stack. Runaway takes precedence over junction limits, then channel and clock failures.",
        );
        for (name, plot) in [
            ("signoff.svg", panels::signoff(&self.signoff)),
            ("sobol.svg", panels::sobol(&self.signoff)),
        ] {
            figure(&mut doc, &plot);
            svgs.push((name, plot));
        }
        doc.text_el("p", &[], "For Sobol sensitivity, a runaway draw uses the solver cutoff for peak temperature and zero for usable headroom and pass. Constant responses have zero sensitivity.");
        doc.close();
        let json = manifest::summary(self, &svgs);
        doc.text_el("template", &[("id", &"spatial-transient-manifest")], &json);
        Ok(AtlasOutput {
            html: doc.finish(),
            json,
            svgs,
        })
    }
}
