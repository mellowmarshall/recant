use super::schedule_svg::Score;
use super::{
    Atlas, MAX_PANELS, SignoffAtlasError as Error, reliability_svg, schedule_svg, thermal_svg,
};
use crate::markup::{Doc, Px, push_json_str};
use crate::palette;
use crate::panel::{BADGE, short};
use std::collections::BTreeMap;
use std::fmt::Write;

#[doc = "Standalone, deterministic documents for a single capture."]
#[derive(Debug, PartialEq, Eq)]
pub struct Bundle {
    #[doc = "Self-contained page with inline SVGs and inert telemetry."]
    pub html: String,
    #[doc = "Round-trip RFC 8259 manifest."]
    pub json: String,
    #[doc = "GitHub Markdown executive summary."]
    pub markdown: String,
    #[doc = "Standalone files indexed by fixed names."]
    pub svgs: BTreeMap<&'static str, String>,
}

pub(super) fn coordinate(v: f64, limit: f64) -> Result<Px, Error> {
    if v.is_finite() && (0.0..=limit).contains(&v) {
        Ok(Px(v))
    } else {
        Err(Error::Coordinate)
    }
}

fn quoted(s: &str) -> String {
    let mut out = String::new();
    push_json_str(&mut out, s);
    out
}

fn array<T>(items: &[T], row: impl Fn(usize, &T) -> String) -> String {
    let entries = items
        .iter()
        .enumerate()
        .map(|(i, item)| row(i, item))
        .collect::<Vec<_>>();
    format!("[{}]", entries.join(","))
}

fn manifest(atlas: &Atlas, scores: &[Score; 3], files: &[&str]) -> String {
    let d = &atlas.data;
    let thermal = array(&d.thermal, |i, r| {
        format!(
            concat!(
                r#"{{"workload":{},"fabric":"{}","depth":"{}","send_stalls":{},"recv_stalls":{},"#,
                r#""bit_rate_bps":{},"active":{},"stalled":{},"peak_c":{},"edp_j_s":{},"#,
                r#""edp_full_ratio":{},"verdict":"{:?}"}}"#,
            ),
            quoted(&r.workload),
            r.fabric.key(),
            r.depth.key(),
            r.send_stalls,
            r.recv_stalls,
            r.bit_rate_bps,
            r.active,
            r.stalled,
            r.peak_c,
            r.edp_j_s,
            atlas.ratios[i],
            r.verdict
        )
    });
    let aging = array(&d.aging, |_, r| {
        let eol = r
            .eol
            .map_or_else(|| "null".into(), |v| quoted(reliability_svg::status(v)));
        format!(
            concat!(
                r#"{{"name":{},"shift_v":{},"mttf_years":{},"margin_years":{},"peak_c":{},"#,
                r#""cutoff_c":{},"bol":"{}","eol":{},"bol_pass":{},"eol_pass":{}}}"#,
            ),
            quoted(&r.name),
            r.shift_v,
            r.mttf_years,
            r.mttf_years - d.mission_years,
            r.peak_c,
            r.cutoff_c,
            reliability_svg::status(r.bol),
            eol,
            r.bol_pass,
            r.eol_pass
        )
    });
    let cryo = array(&d.cryo, |_, c| {
        format!(
            r#"{{"temperature_k":{},"f_opt_hz":{},"min_energy_j":{},"tank_q":{}}}"#,
            c.temperature_k, c.f_opt_hz, c.min_energy_j, c.tank_q
        )
    });
    let schedules = array(&d.schedules, |_, s| {
        let load =
            |l: super::Load| format!(r#"{{"papr":{},"variance_f2":{}}}"#, l.papr, l.variance_f2);
        format!(
            r#"{{"name":{},"unbalanced":{},"phase_balanced":{}}}"#,
            quoted(&s.name),
            load(s.unbalanced),
            load(s.phase_balanced)
        )
    });
    let scorecard = array(scores, |_, s| {
        format!(
            r#"{{"name":{},"pass":{},"warn":{},"fail":{},"rule":{}}}"#,
            quoted(s.name),
            s.pass,
            s.warn,
            s.fail,
            quoted(s.rule)
        )
    });
    let svgs = array(files, |_, file| quoted(file));
    format!(
        concat!(
            r#"{{"schema":"recant.viz.spatial_signoff_atlas.v1","edition":"2028","provenance":"{}","#,
            r#""calibrated":false,"spice_executed":false,"mission_years":{},"samples":{},"#,
            r#""thermal":{},"aging":{},"cryo":{},"schedules":{},"scorecard":{},"svgs":{}}}"#,
        ),
        BADGE, d.mission_years, d.samples, thermal, aging, cryo, schedules, scorecard, svgs
    )
}

fn cell(s: &str) -> String {
    let mut out = String::new();
    for c in s.chars() {
        if c.is_ascii_punctuation() {
            write!(out, "&#{};", c as u32).unwrap();
        } else {
            out.push(c);
        }
    }
    out
}

fn markdown(atlas: &Atlas, scores: &[Score; 3]) -> String {
    let d = &atlas.data;
    let mut out = format!("# Edition 2028 spatial signoff\n\n**{BADGE}**\n\n");
    out.push_str("Each domain uses its own benchmarks. Schedule results use analytical models. Cooling costs are excluded.\n\n");
    out.push_str("| Domain | Pass | Warn | Fail | Screening rule |\n|---|---:|---:|---:|---|\n");
    for s in scores {
        writeln!(
            out,
            "| {} | {} | {} | {} | {} |",
            s.name, s.pass, s.warn, s.fail, s.rule
        )
        .unwrap();
    }
    let peak = d
        .thermal
        .iter()
        .max_by(|a, b| a.peak_c.total_cmp(&b.peak_c))
        .unwrap();
    let max_ratio = atlas.ratios.iter().copied().fold(0.0, f64::max);
    writeln!(
        out,
        concat!(
            "\nAcross {} timed runs, {} on {} reached the highest junction temperature of {} °C. ",
            "The largest EDP ratio to full depth was {}.\n"
        ),
        d.thermal.len(),
        cell(&peak.workload),
        cell(peak.fabric.key()),
        short(peak.peak_c),
        short(max_ratio)
    )
    .unwrap();
    writeln!(
        out,
        concat!(
            "## Aging over {} years\n\nEach case uses {} paired draws. ",
            "Runaway estimates use the accepted prefix only.\n"
        ),
        short(d.mission_years),
        d.samples
    )
    .unwrap();
    out.push_str("| Scenario | Initial | Aged | Lifetime margin (yr) | Paired passes |\n|---|---|---|---:|---:|\n");
    for a in &d.aging {
        writeln!(
            out,
            "| {} | {} | {} | {} | {} → {} |",
            cell(&a.name),
            reliability_svg::status(a.bol),
            a.eol.map_or("—", reliability_svg::status),
            short(a.mttf_years - d.mission_years),
            a.bol_pass,
            a.eol_pass
        )
        .unwrap();
    }
    out.push_str("\n## Isothermal extrapolations\n\n| Ambient (K) | Optimum (Hz) | Minimum energy (J / word) |\n|---:|---:|---:|\n");
    for c in &d.cryo {
        writeln!(
            out,
            "| {} | {} | {} |",
            short(c.temperature_k),
            short(c.f_opt_hz),
            short(c.min_energy_j)
        )
        .unwrap();
    }
    out.push_str("\n## Unbalanced to phase-balanced schedules\n\n| Benchmark | Ripple PAPR | Load variance (F²) |\n|---|---:|---:|\n");
    for s in &d.schedules {
        let (u, b) = (s.unbalanced, s.phase_balanced);
        writeln!(
            out,
            "| {} | {} → {} | {} → {} |",
            cell(&s.name),
            short(u.papr),
            short(b.papr),
            short(u.variance_f2),
            short(b.variance_f2)
        )
        .unwrap();
    }
    out
}

const CSS: &str = r#"
body.viz{margin:0;background:var(--surface);color:var(--ink);font:15px/1.5 system-ui,sans-serif}
main{max-width:1120px;margin:auto;padding:2.5rem 1rem}
strong{color:var(--flag);font:700 14px monospace}
h1{font-size:clamp(2rem,4vw,3rem);margin:.5rem 0;letter-spacing:-.035em;line-height:1.1}
p{color:var(--ink2);max-width:84ch;margin:.75rem 0}
header{padding-bottom:1rem;border-bottom:2px solid var(--ink)}
nav{display:flex;gap:1rem;flex-wrap:wrap;margin-top:1.5rem}
a{color:inherit;text-decoration:none;flex:1;min-width:14rem;padding:.75rem 1rem;border-left:3px solid var(--s0);background:var(--q0)}
a:hover,a:focus{outline:2px solid var(--s0)}
b{display:block;font-size:1.15rem}
figure{margin:1.5rem 0;border:1px solid var(--grid);border-radius:.6rem;overflow:auto}
svg{display:block;width:100%;min-width:960px;height:auto}
@media print{nav{display:none}figure{break-inside:avoid}svg{min-width:0;max-height:94vh}}
"#;

fn html(panels: &[(&str, String)], scores: &[Score; 3], json: &str) -> String {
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
    doc.text_el("title", &[], "Edition 2028 · Spatial signoff");
    doc.open("style", &[]);
    doc.raw(&palette::style());
    doc.raw(CSS);
    doc.close();
    doc.close();
    doc.open("body", &[("class", &"viz")]);
    doc.open("main", &[]);
    doc.open("header", &[]);
    doc.text_el("strong", &[], BADGE);
    doc.text_el("h1", &[], "Edition 2028 · Spatial signoff");
    doc.text_el("p", &[], "Compare timed GALS runs, device aging and phase balancing. Each domain uses its own benchmarks. All results are analytical projections.");
    doc.close();
    doc.open("nav", &[("aria-label", &"Signoff by domain")]);
    for s in scores {
        doc.open("a", &[("href", &format!("#{}", s.name))]);
        doc.text_el("b", &[], s.name);
        doc.text(&format!(
            "{} Pass  ·  {} Warn  ·  {} Fail",
            s.pass, s.warn, s.fail
        ));
        doc.close();
    }
    doc.close();
    for ((_, svg), s) in panels.iter().zip(scores) {
        doc.open("figure", &[("id", &s.name)]);
        doc.raw(svg);
        doc.close();
    }
    doc.text_el("template", &[("id", &"spatial-signoff-manifest")], json);
    doc.finish()
}

pub(super) fn render(atlas: &Atlas) -> Result<Bundle, Error> {
    let scores = schedule_svg::scorecard(atlas);
    let panels: [(&str, String); MAX_PANELS] = [
        ("thermal.svg", thermal_svg::render(atlas)?),
        ("reliability.svg", reliability_svg::render(atlas)?),
        ("schedule.svg", schedule_svg::render(atlas, &scores)?),
    ];
    let json = manifest(atlas, &scores, &panels.each_ref().map(|p| p.0));
    Ok(Bundle {
        html: html(&panels, &scores, &json),
        json,
        markdown: markdown(atlas, &scores),
        svgs: BTreeMap::from(panels),
    })
}
