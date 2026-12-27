#![doc = "Self-contained Edition 2028 spatial HTML5 dashboard combining topology, timeline, and JSON."]

mod demo;

use std::collections::BTreeMap;
use std::fmt::Write;

use recant_emu::spatial_cluster::ClusterProfile;

use crate::VizError;
use crate::markup::{Doc, exact, push_json_str};
use crate::panel::{bounded_label, canon_zero, invalid, short};
use crate::spatial_timeline_svg::{self as timeline, SpatialTimeline};
use crate::spatial_topo_svg::{
    self as topo, CanonicalTopology, MAX_SPATIAL_NOTE_LEN, SpatialTopology,
};

/// Inputs for one self-contained Edition 2028 spatial topology and timeline report.
#[derive(Clone, Debug, PartialEq)]
pub struct SpatialDashboard {
    /// Overview provenance and architecture note shown in the page header and JSON.
    pub note: String,
    /// Static spatial region and bounded channel topology.
    pub topology: SpatialTopology,
    /// Synchronized forward/reverse Kahn token-flow and FIFO occupancy timeline.
    pub timeline: SpatialTimeline,
}

/// Validated standalone SVG views, HTML5 report, and strict RFC 8259 JSON summary.
#[derive(Debug, PartialEq, Eq)]
pub struct SpatialDashboardOutput {
    /// Standalone spatial region and channel topology SVG.
    pub topo_svg: String,
    /// Standalone Kahn token-flow and bounded FIFO occupancy timeline SVG.
    pub timeline_svg: String,
    /// Self-contained HTML5 page embedding both SVGs and inert JSON telemetry.
    pub html: String,
    /// Exact RFC 8259 JSON summary (`allow_nan=False`, zero `-0.0`).
    pub json: String,
}

fn verify_alignment(topo: &CanonicalTopology, tl: &SpatialTimeline) -> Result<(), VizError> {
    if topo.provenance != tl.provenance {
        return Err(invalid(
            "timeline.provenance",
            "timeline provenance differs from topology",
        ));
    }
    let regions: BTreeMap<&str, _> = topo.regions.iter().map(|r| (r.id.as_str(), r)).collect();
    for tr in &tl.regions {
        let Some(node) = regions.get(tr.id.as_str()) else {
            return Err(invalid(
                "timeline.region",
                "timeline region does not exist in topology",
            ));
        };
        if node.arch != tr.arch {
            return Err(invalid(
                "timeline.region.arch",
                "timeline region architecture differs from topology",
            ));
        }
    }
    let channels: BTreeMap<&str, _> = topo.channels.iter().map(|c| (c.id.as_str(), c)).collect();
    for tc in &tl.channels {
        let Some(edge) = channels.get(tc.id.as_str()) else {
            return Err(invalid(
                "timeline.channel",
                "timeline channel does not exist in topology",
            ));
        };
        if edge.src != tc.src
            || edge.dst != tc.dst
            || edge.capacity != tc.capacity
            || edge.link != tc.link
        {
            return Err(invalid(
                "timeline.channel",
                "timeline channel endpoints, capacity, or link differ from topology",
            ));
        }
    }
    Ok(())
}

pub(crate) struct LiveRun<'a> {
    pub policy: &'a str,
    pub forward_ticks: usize,
    pub restored: bool,
    pub initial: Vec<(u32, usize)>,
    pub cluster: Option<(&'a ClusterProfile, &'a str)>,
}

impl LiveRun<'_> {
    fn append_json(&self, out: &mut String) {
        out.push_str(r#","execution":{"policy":"#);
        push_json_str(out, self.policy);
        let _ = write!(
            out,
            r#","forward_ticks":{},"restored":{},"initial_occupancies":{{"#,
            self.forward_ticks, self.restored
        );
        for (i, (id, level)) in self.initial.iter().enumerate() {
            if i > 0 {
                out.push(',');
            }
            let _ = write!(out, r#""{id}":{level}"#);
        }
        out.push_str("}}");
        if let Some((profile, _)) = self.cluster {
            out.push_str(r#","cluster_profile":"#);
            out.push_str(
                &profile
                    .to_json()
                    .replace('<', r"\u003c")
                    .replace('>', r"\u003e")
                    .replace('&', r"\u0026"),
            );
        }
    }
}

fn build_json(
    note: &str,
    topo: &CanonicalTopology,
    tl: &SpatialTimeline,
    live: Option<&LiveRun<'_>>,
) -> String {
    let mut out = String::from(r#"{"schema":"recant.viz.spatial.v1","provenance":"#);
    push_json_str(&mut out, topo.provenance.badge());
    out.push_str(r#","note":"#);
    push_json_str(&mut out, note);
    out.push_str(r#","topology":{"title":"#);
    push_json_str(&mut out, &topo.title);
    out.push_str(r#","regions":["#);
    for (i, r) in topo.regions.iter().enumerate() {
        if i > 0 {
            out.push(',');
        }
        out.push_str(r#"{"id":"#);
        push_json_str(&mut out, &r.id);
        out.push_str(r#","name":"#);
        push_json_str(&mut out, &r.name);
        out.push_str(r#","arch":"#);
        push_json_str(&mut out, r.arch.key());
        let _ = write!(
            out,
            r#","layer":{},"clock_ps":{},"local_words":{}}}"#,
            topo.layers[&r.id], r.clock_ps, r.local_words
        );
    }
    out.push_str(r#"],"channels":["#);
    for (i, c) in topo.channels.iter().enumerate() {
        if i > 0 {
            out.push(',');
        }
        out.push_str(r#"{"id":"#);
        push_json_str(&mut out, &c.id);
        out.push_str(r#","name":"#);
        push_json_str(&mut out, &c.name);
        out.push_str(r#","src":"#);
        push_json_str(&mut out, &c.src);
        out.push_str(r#","dst":"#);
        push_json_str(&mut out, &c.dst);
        out.push_str(r#","elem_type":"#);
        push_json_str(&mut out, &c.elem_type);
        out.push_str(r#","link":"#);
        push_json_str(&mut out, c.link.key());
        let _ = write!(
            out,
            r#","capacity":{},"eoe_conversions":{},"pj_per_word":{},"has_commit_horizon":{}}}"#,
            c.capacity,
            c.eoe_conversions,
            exact(canon_zero(c.pj_per_word)),
            c.has_commit_horizon
        );
    }
    out.push_str(r#"]},"timeline":{"title":"#);
    push_json_str(&mut out, &tl.title);
    out.push_str(r#","steps":["#);
    for (i, step) in tl.steps.iter().enumerate() {
        if i > 0 {
            out.push(',');
        }
        let _ = write!(
            out,
            r#"{{"tick":{},"time_ps":{},"direction":"#,
            step.tick,
            exact(canon_zero(step.time_ps))
        );
        push_json_str(&mut out, step.direction.key());
        out.push_str(r#","region_events":["#);
        for (j, ev) in step.region_events.iter().enumerate() {
            if j > 0 {
                out.push(',');
            }
            out.push_str(r#"{"region_id":"#);
            push_json_str(&mut out, &ev.region_id);
            out.push_str(r#","op":"#);
            push_json_str(&mut out, ev.op.key());
            out.push_str(r#","channel_id":"#);
            match &ev.channel_id {
                Some(cid) => push_json_str(&mut out, cid),
                None => out.push_str("null"),
            }
            out.push('}');
        }
        out.push_str(r#"],"channel_occupancies":["#);
        for (j, occ) in step.channel_occupancies.iter().enumerate() {
            if j > 0 {
                out.push(',');
            }
            out.push_str(r#"{"channel_id":"#);
            push_json_str(&mut out, &occ.channel_id);
            let _ = write!(
                out,
                r#","occupancy":{},"stalled":{}}}"#,
                occ.occupancy, occ.stalled
            );
        }
        out.push_str("]}");
    }
    let c = &tl.conservation;
    let _ = write!(
        out,
        r#"],"conservation":{{"forward_tokens":{},"reverse_tokens":{},"committed_tokens":{},"residual_words":{},"residual_pj":{},"bit_conserved":{},"zero_residual":{}}}}}"#,
        c.forward_tokens,
        c.reverse_tokens,
        c.committed_tokens,
        c.residual_words,
        exact(canon_zero(c.residual_pj)),
        c.bit_conserved,
        c.is_zero_residual()
    );
    if let Some(run) = live {
        run.append_json(&mut out);
    }
    out.push('}');
    out
}

const STYLE: &str = concat!(
    ":root{color-scheme:light dark}body{margin:0 auto;padding:2rem 1rem 4rem;",
    "max-width:1120px;font:15px/1.55 system-ui,sans-serif;background:#f4f6f9;color:#182635}",
    "h1{margin:.3rem 0;font-size:1.8rem;letter-spacing:-.03em}",
    ".badges{display:flex;gap:.75rem;align-items:center;flex-wrap:wrap}",
    "strong.prov{color:#ad3333;border:1.5px solid currentColor;border-radius:6px;padding:.12rem .55rem}",
    ".badges[data-calibrated=true] strong.prov{color:#086d40}",
    ".anchor{font:600 .85rem ui-monospace,monospace;color:#0f4a96;background:#dbeafe;border-radius:6px;padding:.2rem .55rem}",
    "p{max-width:96ch;margin:.6rem 0 1.3rem}dl{display:flex;flex-wrap:wrap;margin:0;",
    "gap:1rem;background:#132d46;color:#f7fbff;border-radius:10px;padding:1.2rem}",
    "dl div{flex:1 0 9rem}dt{font-size:.82rem;color:#c4d7ed}dd{margin:0;font-size:1.3rem;",
    "font-weight:600;font-variant-numeric:tabular-nums}section{margin-top:1.4rem;overflow:auto;",
    "border:1px solid #8593a444;border-radius:10px}svg{display:block;width:100%;min-width:920px;height:auto}",
    "@media(prefers-color-scheme:dark){body{background:#111820;color:#e9eef7}",
    ".badges[data-calibrated=true] strong.prov{color:#82e8ad}",
    "strong.prov{color:#ff9393}.anchor{background:#1e3a5f;color:#cfe4ff}}"
);

impl SpatialDashboard {
    /// Validate topology, timeline, and alignment, then emit standalone SVGs,
    /// strict RFC 8259 JSON, and a zero-external-resource HTML5 page.
    pub fn render(&self) -> Result<SpatialDashboardOutput, VizError> {
        self.render_with(None)
    }

    pub(crate) fn render_with(
        &self,
        live: Option<&LiveRun<'_>>,
    ) -> Result<SpatialDashboardOutput, VizError> {
        bounded_label(&self.note, "spatial note", MAX_SPATIAL_NOTE_LEN)?;
        let canon_topo = self.topology.canonical()?;
        let canon_tl = self.timeline.canonical()?;
        verify_alignment(&canon_topo, &canon_tl)?;
        let total_pj: f64 = canon_topo.channels.iter().map(|c| c.pj_per_word).sum();
        if !total_pj.is_finite() {
            return Err(invalid(
                "total_pj",
                "sum of channel energies must be finite",
            ));
        }
        let topo_svg = topo::draw(&canon_topo);
        let timeline_svg = timeline::draw(&canon_tl);
        let json = build_json(&self.note, &canon_topo, &canon_tl, live);

        let commits = canon_topo
            .channels
            .iter()
            .filter(|c| c.has_commit_horizon)
            .count();
        let verdict = if live.is_some_and(|run| !run.restored) {
            "FORWARD ONLY"
        } else if canon_tl.conservation.is_zero_residual() {
            "ZERO-RESIDUAL"
        } else {
            "RESIDUAL"
        };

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
        let title = "Recant · Edition 2028 Spatial Topology & Kahn Token-Flow";
        doc.text_el("title", &[], title);
        doc.text_el("style", &[], STYLE);
        doc.close();
        doc.open("body", &[]);
        doc.open("main", &[]);
        let calibrated = canon_topo.provenance.is_calibrated();
        doc.open(
            "div",
            &[("class", &"badges"), ("data-calibrated", &calibrated)],
        );
        doc.text_el(
            "strong",
            &[("class", &"prov")],
            canon_topo.provenance.badge(),
        );
        doc.text_el(
            "span",
            &[("class", &"anchor")],
            if calibrated {
                "[S] Calibrated Edition 2028 spatial model"
            } else {
                "[I] Analytical Edition 2028 spatial model"
            },
        );
        doc.close();
        doc.text_el("h1", &[], title);
        doc.text_el("p", &[], &self.note);
        doc.open("dl", &[]);
        for (key, value) in [
            ("Regions", canon_topo.regions.len().to_string()),
            ("Channels", canon_topo.channels.len().to_string()),
            ("Commit horizons", commits.to_string()),
            ("Link sum", format!("{} pJ/word", short(total_pj))),
            ("Ticks", canon_tl.steps.len().to_string()),
            ("Reversibility", verdict.to_string()),
        ] {
            doc.open("div", &[]);
            doc.text_el("dt", &[], key);
            doc.text_el("dd", &[], &value);
            doc.close();
        }
        doc.close();
        for (label, svg) in [
            ("Spatial region and channel topology", &topo_svg),
            ("Kahn-reversible token-flow timeline", &timeline_svg),
        ] {
            doc.open("section", &[("aria-label", &label)]);
            doc.raw(svg);
            doc.close();
        }
        if let Some((_, flamegraph)) = live.and_then(|run| run.cluster) {
            doc.open(
                "section",
                &[
                    ("aria-label", &"Spatial flamegraph"),
                    ("style", &"background:#fff"),
                ],
            );
            doc.raw(flamegraph);
            doc.close();
        }
        doc.text_el("template", &[("id", &"spatial-summary")], &json);
        Ok(SpatialDashboardOutput {
            topo_svg,
            timeline_svg,
            html: doc.finish(),
            json,
        })
    }
}
