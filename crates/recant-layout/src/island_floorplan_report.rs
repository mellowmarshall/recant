//! Deterministic GALS die and optical extraction signoff in JSON, Markdown and SVG.

use std::fmt::Write;

use crate::island_floorplan::{Floorplan, Point};
use crate::island_floorplan_svg::render_floorplan_svg;
use crate::wdm_router::{Endpoint, PROVENANCE, WdmRouting};
use recant_spice::audit_report::escape_json_str;

/// One mutually consistent physical signoff pack.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FloorplanReport {
    /// Standalone XML drawing.
    pub svg: String,
    /// Strict RFC 8259 geometry, assumptions and optical loss.
    pub json: String,
    /// Human-readable signoff tables.
    pub markdown: String,
}

/// Audit the routed geometry and all reported metrics before serialization.
/// Clock timing failures remain visible separately from photonic DRC.
pub fn render_floorplan_report(
    name: &str,
    die: &Floorplan,
    bus: &WdmRouting,
) -> Result<FloorplanReport, String> {
    let svg = render_floorplan_svg(name, die, bus)?;
    Ok(FloorplanReport {
        svg,
        json: json(name, die, bus),
        markdown: markdown(name, die, bus),
    })
}

pub(crate) fn quote(text: &str) -> String {
    escape_json_str(text)
        .replace('<', "\\u003c")
        .replace('>', "\\u003e")
        .replace('&', "\\u0026")
}

fn points(out: &mut String, path: &[Point]) {
    out.push('[');
    for (i, (x, y)) in path.iter().enumerate() {
        if i > 0 {
            out.push(',');
        }
        let _ = write!(out, "[{x},{y}]");
    }
    out.push(']');
}

fn endpoint(p: &Endpoint) -> String {
    format!(
        r#"{{"island":{},"port":{}}}"#,
        quote(&p.island),
        quote(&p.port)
    )
}

pub(crate) fn json(name: &str, die: &Floorplan, bus: &WdmRouting) -> String {
    let r = die.rules;
    let mut out = format!(
        concat!(
            r#"{{"schema":"recant.layout.island_floorplan.v1","name":{},"provenance":{},"#,
            r#""width_um":{},"height_um":{},"photonic_drc":"pass","rules":{{"#,
            r#""channel_spacing_um":{},"routing_tracks":{},"track_pitch_um":{},"#,
            r#""min_bend_radius_um":{},"min_waveguide_spacing_um":{},"min_crossing_clearance_um":{},"#,
            r#""waveguide_loss_db_per_cm":{},"bend_loss_db":{},"crossing_loss_db":{},"coupler_loss_db":{}}},"#,
            r#""crossing_count":{},"crossings_um":"#
        ),
        quote(name),
        quote(PROVENANCE),
        die.width_um,
        die.height_um,
        r.channel_spacing_um,
        r.routing_tracks,
        r.track_pitch_um,
        r.min_bend_radius_um,
        r.min_waveguide_spacing_um,
        r.min_crossing_clearance_um,
        r.waveguide_loss_db_per_cm,
        r.bend_loss_db,
        r.crossing_loss_db,
        r.coupler_loss_db,
        bus.crossings.len()
    );
    points(&mut out, &bus.crossings);
    out.push_str(r#","islands":["#);
    for (i, site) in die.islands.iter().enumerate() {
        if i > 0 {
            out.push(',');
        }
        let s = &site.spec;
        let c = site.clock;
        let _ = write!(
            out,
            concat!(
                r#"{{"name":{},"x_um":{},"y_um":{},"width_um":{},"height_um":{},"guard_ring_um":{},"#,
                r#""phase_count":{},"clock_grid":[{},{}],"clock_skew_s":{},"#,
                r#""clock_drc_violations":{},"clock_status":"{}","ports":["#
            ),
            quote(&s.name),
            site.core.x0,
            site.core.y0,
            s.width_um,
            s.height_um,
            s.guard_ring_um,
            s.phase_count,
            s.clock_grid.0,
            s.clock_grid.1,
            c.skew_s,
            c.drc_violations,
            c.status.as_str()
        );
        for (j, port) in s.ports.iter().enumerate() {
            if j > 0 {
                out.push(',');
            }
            let (x, y) = port.position(site.core);
            let _ = write!(
                out,
                r#"{{"name":{},"kind":"{:?}","edge":"{:?}","x_um":{},"y_um":{}}}"#,
                quote(&port.name),
                port.kind,
                port.edge,
                x,
                y
            );
        }
        out.push_str("]}");
    }
    out.push_str(r#"],"links":["#);
    for (i, g) in bus.links.iter().enumerate() {
        if i > 0 {
            out.push(',');
        }
        let m = g.metrics;
        let _ = write!(
            out,
            concat!(
                r#"{{"name":{},"tx":{},"rx":{},"length_um":{},"length_mm":{},"#,
                r#""bends":{},"crossings":{},"loss_db":{},"points_um":"#
            ),
            quote(&g.link.name),
            endpoint(&g.link.tx),
            endpoint(&g.link.rx),
            m.length_um,
            m.length_mm,
            m.bends,
            m.crossings,
            m.loss_db
        );
        points(&mut out, &g.points);
        out.push('}');
    }
    out.push_str("]}");
    out
}

/// Encode table separators and Markdown syntax as character references.
/// Controls become visible escape sequences, never extra lines or cells.
pub(crate) fn cell(text: &str) -> String {
    let mut out = String::new();
    for ch in text.chars() {
        if ch.is_control() || matches!(ch, '\u{2028}' | '\u{2029}') {
            let _ = write!(out, "U+{:04X}", ch as u32);
        } else if ch.is_ascii_punctuation() && !matches!(ch, '-' | '.' | '_') {
            let _ = write!(out, "&#{};", ch as u32);
        } else {
            out.push(ch);
        }
    }
    out
}

fn markdown(name: &str, die: &Floorplan, bus: &WdmRouting) -> String {
    let mut out = format!(
        "# GALS floorplan · {}\n\n{PROVENANCE} · {} × {} µm · Photonic DRC pass · {} crossings\n\n",
        cell(name),
        die.width_um,
        die.height_um,
        bus.crossings.len()
    );
    out.push_str("## Islands\n\n| Island | Origin (µm) | Size (µm) | Guard (µm) | Phases | H-tree | Skew (s) | DRC errors | Clock |\n|---|---|---|---:|---:|---|---:|---:|---|\n");
    for site in &die.islands {
        let s = &site.spec;
        let c = site.clock;
        let _ = writeln!(
            out,
            "| {} | {}, {} | {} × {} | {} | {} | {} × {} | {:.6e} | {} | {} |",
            cell(&s.name),
            site.core.x0,
            site.core.y0,
            s.width_um,
            s.height_um,
            s.guard_ring_um,
            s.phase_count,
            s.clock_grid.0,
            s.clock_grid.1,
            c.skew_s,
            c.drc_violations,
            c.status.as_str()
        );
    }
    out.push_str("\n## WDM extraction\n\n| Bus | TX | RX | Length (mm) | Bends | Crossings | Loss (dB) |\n|---|---|---|---:|---:|---:|---:|\n");
    let pad = |p: &Endpoint| format!("{}.{}", cell(&p.island), cell(&p.port));
    for g in &bus.links {
        let m = g.metrics;
        let _ = writeln!(
            out,
            "| {} | {} | {} | {:.3} | {} | {} | {:.6} |",
            cell(&g.link.name),
            pad(&g.link.tx),
            pad(&g.link.rx),
            m.length_mm,
            m.bends,
            m.crossings,
            m.loss_db
        );
    }
    out
}
