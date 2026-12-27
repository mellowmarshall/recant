#![doc = "Deterministic strict RFC 8259 JSON and escaped Markdown signoff reports for 4-link spatial interconnects."]

use std::fmt::Write;

use super::geometry::RoutedGeometry;
use super::{PROVENANCE, SCHEMA_VERSION, SpatialLinkAssembly, SpatialLinkType};
use crate::island_floorplan_report::{cell, quote};

pub(crate) fn number(n: f64) -> String {
    if n == 0.0 {
        "0.0".into()
    } else {
        n.to_string()
    }
}

pub(crate) fn fixed(n: f64, decimals: usize) -> String {
    let thresh = 0.5 * 10.0_f64.powi(-(decimals as i32));
    let clean = if n == 0.0 || n.abs() <= thresh {
        0.0
    } else {
        n
    };
    format!("{clean:.decimals$}")
}

fn points_json(out: &mut String, pts: &[(f64, f64)]) {
    out.push('[');
    for (i, &(x, y)) in pts.iter().enumerate() {
        if i > 0 {
            out.push(',');
        }
        let _ = write!(out, "[{},{}]", number(x), number(y));
    }
    out.push(']');
}

impl SpatialLinkAssembly {
    /// Emit deterministic strict RFC 8259 JSON (`allow_nan=False`, canonical zero).
    pub fn json(&self) -> String {
        let r = self.rules;
        let mut out = format!(
            concat!(
                r#"{{"schema":{},"provenance":{},"co_drc":"pass","name":{},"#,
                r#""die_width_um":{},"die_height_um":{},"tier_count":{},"#,
                r#""rules":{{"wire_max_elmore_ps":{},"wire_min_spacing_um":{},"#,
                r#""hybrid_min_pitch_um":{},"hybrid_tsv_diameter_um":{},"hybrid_koz_um":{},"#,
                r#""serdes_max_skew_um":{},"serdes_shield_spacing_um":{},"#,
                r#""wdm_min_bend_radius_um":{},"wdm_min_waveguide_spacing_um":{},"#,
                r#""wdm_metal_keepout_um":{},"wdm_mrr_keepout_um":{}}},"summary":["#
            ),
            quote(SCHEMA_VERSION),
            quote(PROVENANCE),
            quote(&self.name),
            number(r.die_width_um),
            number(r.die_height_um),
            r.tier_count,
            number(r.wire_max_elmore_ps),
            number(r.wire_min_spacing_um),
            number(r.hybrid_min_pitch_um),
            number(r.hybrid_tsv_diameter_um),
            number(r.hybrid_koz_um),
            number(r.serdes_max_skew_um),
            number(r.serdes_shield_spacing_um),
            number(r.wdm_min_bend_radius_um),
            number(r.wdm_min_waveguide_spacing_um),
            number(r.wdm_metal_keepout_um),
            number(r.wdm_mrr_keepout_um),
        );
        for (idx, kind) in SpatialLinkType::ALL.iter().enumerate() {
            if idx > 0 {
                out.push(',');
            }
            let matching: Vec<_> = self.links.iter().filter(|l| l.spec.kind == *kind).collect();
            let count = matching.len();
            let worst_elmore = matching
                .iter()
                .map(|l| l.parasitics.elmore_ps)
                .fold(0.0_f64, f64::max);
            let worst_flight = matching
                .iter()
                .map(|l| l.parasitics.flight_latency_ps)
                .fold(0.0_f64, f64::max);
            let worst_loss = matching
                .iter()
                .map(|l| l.parasitics.insertion_loss_db)
                .fold(0.0_f64, f64::max);
            let worst_energy = matching
                .iter()
                .map(|l| l.parasitics.energy_pj_per_word)
                .fold(0.0_f64, f64::max);
            let _ = write!(
                out,
                concat!(
                    r#"{{"kind":{},"label":{},"count":{},"worst_elmore_ps":{},"#,
                    r#""worst_flight_latency_ps":{},"worst_insertion_loss_db":{},"#,
                    r#""worst_energy_pj_per_word":{}}}"#
                ),
                quote(kind.as_str()),
                quote(kind.label()),
                count,
                number(worst_elmore),
                number(worst_flight),
                number(worst_loss),
                number(worst_energy),
            );
        }
        out.push_str(r#"],"islands":["#);
        for (i, island) in self.islands.iter().enumerate() {
            if i > 0 {
                out.push(',');
            }
            let b = island.bounds;
            let _ = write!(
                out,
                r#"{{"name":{},"tier":{},"bounds_um":[{},{},{},{}]}}"#,
                quote(&island.name),
                b.tier,
                number(b.x0_um),
                number(b.y0_um),
                number(b.x1_um),
                number(b.y1_um),
            );
        }
        out.push_str(r#"],"links":["#);
        for (i, link) in self.links.iter().enumerate() {
            if i > 0 {
                out.push(',');
            }
            let s = &link.spec;
            let p = &link.parasitics;
            let _ = write!(
                out,
                concat!(
                    r#"{{"name":{},"kind":{},"lanes":{},"word_bits":{},"#,
                    r#""src":{{"tier":{},"x_um":{},"y_um":{}}},"#,
                    r#""dst":{{"tier":{},"x_um":{},"y_um":{}}},"#,
                    r#""parasitics":{{"total_length_um":{},"r_total_ohm":{},"c_total_ff":{},"#,
                    r#""load_cap_ff":{},"elmore_ps":{},"flight_latency_ps":{},"#,
                    r#""insertion_loss_db":{},"energy_pj_per_word":{},"pi_segments":{}}},"geometry":"#
                ),
                quote(&s.name),
                quote(s.kind.as_str()),
                s.lanes,
                s.word_bits,
                s.src.tier,
                number(s.src.x_um),
                number(s.src.y_um),
                s.dst.tier,
                number(s.dst.x_um),
                number(s.dst.y_um),
                number(p.total_length_um),
                number(p.r_total_ohm),
                number(p.c_total_ff),
                number(p.load_cap_ff),
                number(p.elmore_ps),
                number(p.flight_latency_ps),
                number(p.insertion_loss_db),
                number(p.energy_pj_per_word),
                p.pi_segments.len(),
            );
            match &link.geometry {
                RoutedGeometry::SyncWire(g) => {
                    let _ = write!(
                        out,
                        r#"{{"tier":{},"len_um":{},"wire_width_um":{},"bus_width_um":{},"via_count":{},"points_um":"#,
                        g.tier,
                        number(g.len_um),
                        number(g.wire_width_um),
                        number(g.bus_width_um),
                        g.via_count,
                    );
                    points_json(&mut out, &g.points_um);
                    out.push('}');
                }
                RoutedGeometry::HybridBond(g) => {
                    let b = g.array_bbox_um;
                    let k = g.koz_bbox_um;
                    let _ = write!(
                        out,
                        concat!(
                            r#"{{"tier_low":{},"tier_high":{},"tier_span":{},"#,
                            r#""bump_pitch_um":{},"tsv_diameter_um":{},"koz_um":{},"#,
                            r#""rows":{},"cols":{},"rdl_len_um":{},"#,
                            r#""array_bbox_um":[{},{},{},{}],"koz_bbox_um":[{},{},{},{}],"bump_centers_um":"#
                        ),
                        g.tier_low,
                        g.tier_high,
                        g.tier_span,
                        number(g.bump_pitch_um),
                        number(g.tsv_diameter_um),
                        number(g.koz_um),
                        g.rows,
                        g.cols,
                        number(g.rdl_len_um),
                        number(b.x0_um),
                        number(b.y0_um),
                        number(b.x1_um),
                        number(b.y1_um),
                        number(k.x0_um),
                        number(k.y0_um),
                        number(k.x1_um),
                        number(k.y1_um),
                    );
                    points_json(&mut out, &g.bump_centers_um);
                    out.push_str(r#","rdl_points_um":"#);
                    points_json(&mut out, &g.rdl_points_um);
                    out.push('}');
                }
                RoutedGeometry::SerDes(g) => {
                    let _ = write!(
                        out,
                        concat!(
                            r#"{{"tier":{},"len_um":{},"lane_pitch_um":{},"#,
                            r#""shield_spacing_um":{},"max_intra_pair_skew_um":{},"centerline_um":"#
                        ),
                        g.tier,
                        number(g.len_um),
                        number(g.lane_pitch_um),
                        number(g.shield_spacing_um),
                        number(g.max_intra_pair_skew_um),
                    );
                    points_json(&mut out, &g.centerline_um);
                    out.push('}');
                }
                RoutedGeometry::OpticalWdm(g) => {
                    let _ = write!(
                        out,
                        concat!(
                            r#"{{"tier":{},"len_um":{},"bend_radius_um":{},"#,
                            r#""bend_count":{},"crossing_count":{},"mrr_keepout_um":{},"points_um":"#
                        ),
                        g.tier,
                        number(g.len_um),
                        number(g.bend_radius_um),
                        g.bend_count,
                        g.crossing_count,
                        number(g.mrr_keepout_um),
                    );
                    points_json(&mut out, &g.points_um);
                    out.push_str(r#","crossing_points_um":"#);
                    points_json(&mut out, &g.crossing_points_um);
                    out.push('}');
                }
            }
            out.push('}');
        }
        out.push_str("]}");
        out
    }

    /// Emit deterministic, cell-escaped Markdown signoff tables for all 4 interconnect classes.
    pub fn markdown(&self) -> String {
        let mut out = format!(
            "# Spatial Interconnect Signoff · {}\n\n{PROVENANCE} · Co-DRC pass · {} × {} µm · {} tiers · {} links\n\n",
            cell(&self.name),
            fixed(self.rules.die_width_um, 1),
            fixed(self.rules.die_height_um, 1),
            self.rules.tier_count,
            self.links.len(),
        );
        out.push_str("## Class Summary\n\n| Class | Links | Worst Elmore (ps) | Worst Flight (ps) | Worst Loss (dB) | Worst Energy (pJ/word) |\n|---|---:|---:|---:|---:|---:|\n");
        for kind in SpatialLinkType::ALL {
            let matching: Vec<_> = self.links.iter().filter(|l| l.spec.kind == kind).collect();
            let worst_elmore = matching
                .iter()
                .map(|l| l.parasitics.elmore_ps)
                .fold(0.0_f64, f64::max);
            let worst_flight = matching
                .iter()
                .map(|l| l.parasitics.flight_latency_ps)
                .fold(0.0_f64, f64::max);
            let worst_loss = matching
                .iter()
                .map(|l| l.parasitics.insertion_loss_db)
                .fold(0.0_f64, f64::max);
            let worst_energy = matching
                .iter()
                .map(|l| l.parasitics.energy_pj_per_word)
                .fold(0.0_f64, f64::max);
            let _ = writeln!(
                out,
                "| {} | {} | {} | {} | {} | {} |",
                kind.label(),
                matching.len(),
                fixed(worst_elmore, 4),
                fixed(worst_flight, 4),
                fixed(worst_loss, 4),
                fixed(worst_energy, 4),
            );
        }
        out.push_str("\n## Geometry and Co-DRC\n\n| Link | Class | Tiers | Lanes | Length (µm) | Geometry Detail | Co-DRC |\n|---|---|---|---:|---:|---|---|\n");
        for link in &self.links {
            let tiers = if link.spec.src.tier == link.spec.dst.tier {
                format!("T{}", link.spec.src.tier)
            } else {
                format!("T{}-T{}", link.spec.src.tier, link.spec.dst.tier)
            };
            let detail = match &link.geometry {
                RoutedGeometry::SyncWire(g) => {
                    format!(
                        "M5/M6 w={} um · {} vias",
                        fixed(g.wire_width_um, 3),
                        g.via_count
                    )
                }
                RoutedGeometry::HybridBond(g) => format!(
                    "{}x{} pitch={} um · TSV={} um · KOZ={} um",
                    g.rows,
                    g.cols,
                    fixed(g.bump_pitch_um, 2),
                    fixed(g.tsv_diameter_um, 2),
                    fixed(g.koz_um, 2)
                ),
                RoutedGeometry::SerDes(g) => format!(
                    "longest trace · mean={} um · skew={} um · shield={} um",
                    fixed(g.len_um, 3),
                    fixed(g.max_intra_pair_skew_um, 4),
                    fixed(g.shield_spacing_um, 2)
                ),
                RoutedGeometry::OpticalWdm(g) => format!(
                    "R={} um · {} bends · {} crossings",
                    fixed(g.bend_radius_um, 1),
                    g.bend_count,
                    g.crossing_count
                ),
            };
            let _ = writeln!(
                out,
                "| {} | {} | {} | {} | {} | {} | pass |",
                cell(&link.spec.name),
                link.spec.kind.as_str(),
                tiers,
                link.spec.lanes,
                fixed(link.parasitics.total_length_um, 3),
                detail,
            );
        }
        out.push_str("\n## Parasitic Extraction\n\n| Link | Class | R (Ω) | C (fF) | Elmore (ps) | Flight (ps) | Loss (dB) | Energy (pJ/word) |\n|---|---|---:|---:|---:|---:|---:|---:|\n");
        for link in &self.links {
            let p = &link.parasitics;
            let _ = writeln!(
                out,
                "| {} | {} | {} | {} | {} | {} | {} | {} |",
                cell(&link.spec.name),
                link.spec.kind.as_str(),
                fixed(p.r_total_ohm, 4),
                fixed(p.c_total_ff, 4),
                fixed(p.elmore_ps, 4),
                fixed(p.flight_latency_ps, 4),
                fixed(p.insertion_loss_db, 4),
                fixed(p.energy_pj_per_word, 4),
            );
        }
        out
    }
}

#[cfg(test)]
#[test]
fn signed_zero_is_canonical() {
    assert_eq!(number(-0.0), "0.0");
    assert_eq!(number(0.0), "0.0");
    assert_eq!(fixed(-0.0, 4), "0.0000");
    assert_eq!(fixed(-1e-9, 4), "0.0000");
}
