//! Standalone GALS die drawing. All routed geometry uses native integer
//! micrometre coordinates, flipped vertically for the SVG viewport.

use std::fmt::Write;

use crate::island_floorplan::{Floorplan, PlacedIsland, PortKind};
use crate::macro_svg::xml_escape;
use crate::shapes::Rect;
use crate::wdm_drc::check_wdm_drc;
use crate::wdm_router::{PROVENANCE, WdmRouting};

const COLORS: [&str; 12] = [
    "#087e8b", "#ca4e24", "#475fc0", "#9b438b", "#398054", "#9f5b00", "#814ebb", "#126599",
    "#45751b", "#783d25", "#32289d", "#b02d53",
];

pub(crate) fn label(s: &str) -> String {
    xml_escape(&s.replace(
        |c: char| c.is_control() || matches!(c, '\u{fffe}' | '\u{ffff}'),
        "�",
    ))
}

fn footprint(out: &mut String, die: &Floorplan, site: &PlacedIsland) {
    let mut rect = |class: &str, r: Rect| {
        let _ = writeln!(
            out,
            r#"<rect class="{class}" x="{}" y="{}" width="{}" height="{}"/>"#,
            r.x0,
            die.height_um - r.y1,
            r.w(),
            r.h()
        );
    };
    rect("guard", site.keepout());
    rect("core", site.core);
    let s = &site.spec;
    let x = (site.core.x0 + site.core.x1) / 2;
    let y = die.height_um - (site.core.y0 + site.core.y1) / 2;
    let size = (s.width_um as f64 / 12.0).min(s.height_um as f64 / 6.0);
    let _ = writeln!(
        out,
        r#"<g text-anchor="middle" transform="translate({x} {y})" font-size="{size}">"#
    );
    let _ = writeln!(
        out,
        r#"<text y="-1.15em" font-weight="bold" font-size="1.2em">{}</text>"#,
        label(&s.name)
    );
    let _ = writeln!(
        out,
        r#"<text y="0.3em">{}φ · H-tree {} × {}</text>"#,
        s.phase_count, s.clock_grid.0, s.clock_grid.1
    );
    let c = site.clock;
    let _ = writeln!(
        out,
        r#"<text y="2.1em" font-size="0.8em">Skew {:.2e} s · DRC {}</text>"#,
        c.skew_s, c.drc_violations
    );
    let _ = writeln!(
        out,
        r#"<text y="3.5em" font-size="0.8em">Clock {}</text></g>"#,
        c.status.as_str()
    );
}

/// Render an audited, colour-coded die with the origin at bottom left.
/// Dynamic text is XML-escaped and never used for element or attribute names.
pub fn render_floorplan_svg(
    name: &str,
    die: &Floorplan,
    bus: &WdmRouting,
) -> Result<String, String> {
    check_wdm_drc(die, bus)?;
    if die
        .islands
        .iter()
        .any(|i| !i.clock.skew_s.is_finite() || i.clock.skew_s < 0.0)
    {
        return Err("invalid clock skew".into());
    }
    let (w, h) = (die.width_um, die.height_um);
    let scale = (1120.0 / w as f64).min(820.0 / h as f64);
    let left = (1200.0 - w as f64 * scale) / 2.0;
    let bottom = 112.0 + h as f64 * scale;
    let height = bottom + 88.0 + 28.0 * bus.links.len().div_ceil(4) as f64;
    let mut out = format!(
        r##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 1200 {height}" width="1200" height="{height}">
<title>{} · GALS die</title>
<style>
text {{ font-family: sans-serif; fill: #173044 }}
.die {{ fill: #f8fafc; stroke: #52697a; stroke-width: 2 }}
.core {{ fill: #e1edf7; stroke: #375675 }}
.guard, .guard-key {{ fill: #fff0d4; stroke: #a16826; stroke-dasharray: 5 3 }}
.wdm {{ fill: none; stroke-width: 3 }}
.crossing, .crossing-key {{ fill: white; stroke: #16283b; stroke-width: 2 }}
</style>
<rect width="100%" height="100%" fill="white"/>
<text x="40" y="44" font-weight="bold" font-size="26">{}</text>
<text x="1160" y="44" text-anchor="end" font-size="17">{PROVENANCE}</text>
<text x="40" y="77" font-size="16">{w} × {h} µm · {} islands · {} WDM links · {} crossings · Photonic DRC pass</text>
<g transform="translate({left} 112) scale({scale})">
<rect class="die" width="{w}" height="{h}"/>
"##,
        label(name),
        label(name),
        die.islands.len(),
        bus.links.len(),
        bus.crossings.len()
    );
    for site in &die.islands {
        footprint(&mut out, die, site);
    }
    for (i, guide) in bus.links.iter().enumerate() {
        let color = COLORS[i % COLORS.len()];
        let _ = write!(out, r#"<polyline class="wdm" stroke="{color}" points=""#);
        for &(x, y) in &guide.points {
            let _ = write!(out, "{x},{} ", h - y);
        }
        let _ = writeln!(
            out,
            r#""><title>{} · {:.3} mm · {:.4} dB</title></polyline>"#,
            label(&guide.link.name),
            guide.metrics.length_mm,
            guide.metrics.loss_db
        );
    }
    for site in &die.islands {
        for p in &site.spec.ports {
            let (x, y) = p.position(site.core);
            let color = if p.kind == PortKind::Tx {
                "#00614b"
            } else {
                "#a84210"
            };
            let _ = writeln!(
                out,
                r#"<circle cx="{x}" cy="{}" r="4" fill="{color}"><title>{:?} {}</title></circle>"#,
                h - y,
                p.kind,
                label(&p.name)
            );
        }
    }
    for &(x, y) in &bus.crossings {
        let _ = writeln!(
            out,
            r#"<circle class="crossing" cx="{x}" cy="{}" r="5"/>"#,
            h - y
        );
    }
    let bar = (w / 8).max(1);
    let pixels = bar as f64 * scale;
    let _ = writeln!(
        out,
        r##"</g>
<g transform="translate(40 {})" font-size="15">
<path d="M0 -5V5M0 0h{pixels}m0 -5V5" stroke="#173044" stroke-width="2"/>
<text x="{}" y="5">{bar} µm</text>
<rect x="320" y="-8" class="guard-key" width="25" height="16"/>
<text x="354" y="5">Guard ring</text>
<circle class="crossing-key" cx="520" cy="0" r="5"/><text x="535" y="5">Crossing</text>
<circle cx="690" cy="0" r="4" fill="#00614b"/><text x="704" y="5">TX</text>
<circle cx="790" cy="0" r="4" fill="#a84210"/><text x="804" y="5">RX</text>"##,
        bottom + 34.0,
        pixels + 12.0
    );
    for (i, g) in bus.links.iter().enumerate() {
        let x = (i % 4) * 280;
        let y = 40 + (i / 4) * 28;
        let _ = writeln!(
            out,
            r#"<path d="M{x} {y}h24" stroke="{}" stroke-width="3"/><text x="{}" y="{}">{} · {:.3} dB</text>"#,
            COLORS[i % COLORS.len()],
            x + 32,
            y + 5,
            label(&g.link.name),
            g.metrics.loss_db
        );
    }
    out.push_str("</g>\n</svg>\n");
    Ok(out)
}
