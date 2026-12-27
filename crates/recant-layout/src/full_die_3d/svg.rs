#![doc = "Stack drawings reuse both routing layers in one micrometre coordinate system."]

use super::{FullDie3d, PROVENANCE};
use crate::island_floorplan_svg::label;
use crate::spatial_links::svg::LINK_STYLES;
use std::fmt::Write;

const WIDTH: usize = 1280;
const HEIGHT: usize = 720;

impl FullDie3d {
    /// One standalone floorplan with both tiers and all routed shapes.
    pub fn svg(&self) -> String {
        render_floorplans(std::slice::from_ref(self))
    }

    fn row(&self, out: &mut String, y: usize) {
        let r = self.spatial.rules();
        let (w, h) = (r.die_width_um, r.die_height_um);
        let scale = (570. / w).min(468. / h);
        let title = label(self.name());
        let size = (850. / self.name().chars().count() as f64).min(27.);
        let _ = writeln!(
            out,
            r##"<g class="stack" transform="translate(0 {y})">
<title>{title} · Full-die clock and interconnect signoff</title>
<text x="42" y="46" font-weight="bold" font-size="{size}">{title}</text>
<text x="1238" y="44" text-anchor="end" font-size="16">{PROVENANCE}</text>
<text x="42" y="75" font-size="16">{w} × {h} µm · {} islands · {} links · Co-DRC pass</text>"##,
            self.spatial.islands().len(),
            self.spatial.links().len()
        );
        for (t, plane) in self.tiers.iter().enumerate() {
            let center = 332. + t as f64 * 616.;
            let left = center - 0.5 * scale * w;
            let bottom = 364. + 0.5 * scale * h;
            let position = if t == 0 { "bottom" } else { "top" };
            let _ = writeln!(
                out,
                r#"<text x="{center}" y="111" text-anchor="middle" font-size="18" font-weight="bold">Tier {t} · {position}</text>
<g class="tier-panel" data-tier="{t}" transform="translate({left} {bottom}) scale({scale} -{scale})">
<rect class="die" width="{w}" height="{h}"/>"#
            );
            plane.draw_clock_islands(out);
            self.spatial.draw_links(t as u8, out);
            out.push_str("</g>\n");
        }
        for (i, (color, text)) in [
            ("#be395b", "Clock H-tree"),
            ("#b48940", "Guard ring"),
            ("#f7b997", "Hotspot"),
            ("#1d4ed8", "SyncWire bus"),
            ("#f59e0b", "HybridBond / TSV + RDL"),
            ("#7c3aed", "SerDes pair"),
            ("#0f766e", "OpticalWdm guide"),
            ("#be185d", "MRR keepout"),
        ]
        .iter()
        .enumerate()
        {
            let x = 50 + (i % 4) * 302;
            let y = 645 + (i / 4) * 34;
            let _ = writeln!(
                out,
                r#"<g class="legend" transform="translate({x} {y})"><rect width="20" height="12" y="-12" fill="{color}"/><text x="30" font-size="16">{text}</text></g>"#
            );
        }
        out.push_str("</g>\n");
    }
}

/// Render a vertical series of complete, independently scaled stack drawings.
pub fn render_floorplans(dies: &[FullDie3d]) -> String {
    let height = HEIGHT * dies.len().max(1);
    let mut out = format!(
        r##"<svg xmlns="http://www.w3.org/2000/svg" width="{WIDTH}" height="{height}" viewBox="0 0 {WIDTH} {height}">
<style>
text {{ font-family: sans-serif; fill: #142f44 }}
.die {{ fill: #f8fafc; stroke: #64748b; stroke-width: 2 }}
.guard {{ fill: #fff4d8; stroke: #b48940; stroke-width: 1.5; stroke-dasharray: 5 4 }}
.core {{ fill: #e3eff9; stroke: #6a89a8 }}
.hotspot {{ fill: #f7b997; fill-opacity: .6 }}
.clock {{ fill: #be395b; stroke: #be395b; stroke-width: 2 }}
{LINK_STYLES}
</style>
<rect width="100%" height="100%" fill="white"/>
"##
    );
    for (i, die) in dies.iter().enumerate() {
        die.row(&mut out, i * HEIGHT);
    }
    out.push_str("</svg>\n");
    out
}
