#![doc = "Independent multi-domain Co-DRC verifier across SyncWire, 3D HybridBond, SerDes, and OpticalWdm."]

use super::SpatialLinkAssembly;
use super::drc_pairwise::{
    check_pairwise_links, ortho_seg_distance, seg_box_distance, verify_manhattan_polyline,
};
use super::extract::extract_link;
use super::geometry::{
    HybridBondGeometry, OpticalWdmGeometry, RoutedGeometry, SerDesGeometry, SyncWireGeometry,
    polyline_length,
};
use super::rules::SpatialLinkRules;
use super::types::{KeepoutBox, SpatialLinkError};

/// Independent geometric or timing Co-DRC violation witness.
#[derive(Clone, Debug, PartialEq)]
pub struct CoDrcViolation {
    /// Stable Co-DRC rule identifier.
    pub rule_id: &'static str,
    /// Offending link name.
    pub link_name: String,
    /// Silicon tier on which the violation occurs.
    pub tier: u8,
    /// Witness X coordinate in µm.
    pub x_um: f64,
    /// Witness Y coordinate in µm.
    pub y_um: f64,
    /// Required rule bound (µm for spacing/pitch/skew/radius, ps for Elmore).
    pub required: f64,
    /// Measured actual value in the same units.
    pub actual: f64,
    /// Human-readable witness explanation.
    pub detail: String,
}

fn check_hybrid_bond(
    link_name: &str,
    g: &HybridBondGeometry,
    assembly: &SpatialLinkAssembly,
    out: &mut Vec<CoDrcViolation>,
) {
    let rules = &assembly.rules;
    if g.bump_pitch_um < rules.hybrid_min_pitch_um - 1e-12 {
        let (x, y) = g.bump_centers_um[0];
        out.push(CoDrcViolation {
            rule_id: "HYBRID.PITCH",
            link_name: link_name.into(),
            tier: g.tier_low,
            x_um: x,
            y_um: y,
            required: rules.hybrid_min_pitch_um,
            actual: g.bump_pitch_um,
            detail: format!(
                "Cu-Cu bump pitch {} < {}",
                g.bump_pitch_um, rules.hybrid_min_pitch_um
            ),
        });
    }
    for (i, &a) in g.bump_centers_um.iter().enumerate() {
        for &b in &g.bump_centers_um[i + 1..] {
            let d = (a.0 - b.0).hypot(a.1 - b.1);
            if d < rules.hybrid_min_pitch_um - 1e-9 || d <= g.tsv_diameter_um + 1e-9 {
                out.push(CoDrcViolation {
                    rule_id: "HYBRID.PITCH",
                    link_name: link_name.into(),
                    tier: g.tier_low,
                    x_um: 0.5 * (a.0 + b.0),
                    y_um: 0.5 * (a.1 + b.1),
                    required: rules.hybrid_min_pitch_um.max(g.tsv_diameter_um),
                    actual: d,
                    detail: format!("adjacent Cu-Cu micro-bump spacing {d:.4} um too small"),
                });
                break;
            }
        }
    }
    let required_koz = g.koz_um.max(rules.hybrid_koz_um);
    if g.koz_um < rules.hybrid_koz_um - 1e-12 {
        let (x, y) = g.bump_centers_um[0];
        out.push(CoDrcViolation {
            rule_id: "HYBRID.TSV.KOZ.SPEC",
            link_name: link_name.into(),
            tier: g.tier_low,
            x_um: x,
            y_um: y,
            required: rules.hybrid_koz_um,
            actual: g.koz_um,
            detail: format!(
                "declared TSV KOZ {} < rule {}",
                g.koz_um, rules.hybrid_koz_um
            ),
        });
    }
    for tier in g.tier_low..=g.tier_high {
        let tier_box = KeepoutBox::new(
            tier,
            g.array_bbox_um.x0_um,
            g.array_bbox_um.y0_um,
            g.array_bbox_um.x1_um,
            g.array_bbox_um.y1_um,
        );
        for island in &assembly.islands {
            if island.bounds.tier != tier {
                continue;
            }
            let (dist, wx, wy) = tier_box.distance_to_box(island.bounds);
            if dist < required_koz - 1e-9 {
                out.push(CoDrcViolation {
                    rule_id: "HYBRID.TSV.KOZ.ISLAND",
                    link_name: link_name.into(),
                    tier,
                    x_um: wx,
                    y_um: wy,
                    required: required_koz,
                    actual: dist,
                    detail: format!(
                        "TSV array KOZ infringes active island {} on tier {tier}",
                        island.name
                    ),
                });
            }
        }
        for other in &assembly.links {
            let RoutedGeometry::OpticalWdm(wdm) = &other.geometry else {
                continue;
            };
            if wdm.tier != tier {
                continue;
            }
            for seg in wdm.points_um.windows(2) {
                let (dist, wx, wy) = seg_box_distance(seg[0], seg[1], tier_box);
                if dist < required_koz - 1e-9 {
                    out.push(CoDrcViolation {
                        rule_id: "HYBRID.TSV.KOZ.WDM",
                        link_name: link_name.into(),
                        tier,
                        x_um: wx,
                        y_um: wy,
                        required: required_koz,
                        actual: dist,
                        detail: format!(
                            "TSV array KOZ infringes optical waveguide {} on tier {tier}",
                            other.spec.name
                        ),
                    });
                }
            }
        }
    }
}

fn check_serdes(
    link_name: &str,
    g: &SerDesGeometry,
    rules: &SpatialLinkRules,
    out: &mut Vec<CoDrcViolation>,
) -> Result<(), SpatialLinkError> {
    let required_shield = g.shield_spacing_um.max(rules.serdes_shield_spacing_um);
    if g.shield_spacing_um < rules.serdes_shield_spacing_um - 1e-12 {
        let (x, y) = g.centerline_um[0];
        out.push(CoDrcViolation {
            rule_id: "SERDES.SHIELD",
            link_name: link_name.into(),
            tier: g.tier,
            x_um: x,
            y_um: y,
            required: rules.serdes_shield_spacing_um,
            actual: g.shield_spacing_um,
            detail: format!(
                "SerDes shield clearance {} < {}",
                g.shield_spacing_um, rules.serdes_shield_spacing_um
            ),
        });
    }
    for lane in &g.lanes_geom {
        verify_manhattan_polyline(&lane.p_points_um, rules, link_name)?;
        verify_manhattan_polyline(&lane.n_points_um, rules, link_name)?;
        for p in lane.p_points_um.windows(2) {
            for n in lane.n_points_um.windows(2) {
                let (d, x_um, y_um) = ortho_seg_distance(p[0], p[1], n[0], n[1]);
                if d <= rules.wire_width_um + 1e-9 {
                    out.push(CoDrcViolation {
                        rule_id: "SERDES.PAIR.CLEARANCE",
                        link_name: link_name.into(),
                        tier: g.tier,
                        x_um,
                        y_um,
                        required: rules.wire_width_um,
                        actual: d,
                        detail: format!("lane {} P and N touch or overlap", lane.lane_index),
                    });
                }
            }
        }
        let actual_p = polyline_length(&lane.p_points_um);
        let actual_n = polyline_length(&lane.n_points_um);
        let skew = (actual_p - actual_n).abs();
        if skew > rules.serdes_max_skew_um + 1e-9 {
            let (x, y) = lane.p_points_um[lane.p_points_um.len() - 1];
            out.push(CoDrcViolation {
                rule_id: "SERDES.SKEW",
                link_name: link_name.into(),
                tier: g.tier,
                x_um: x,
                y_um: y,
                required: rules.serdes_max_skew_um,
                actual: skew,
                detail: format!(
                    "lane {} intra-pair skew {skew:.4} um exceeds {}",
                    lane.lane_index, rules.serdes_max_skew_um
                ),
            });
        }
    }
    for i in 0..g.lanes_geom.len() {
        for j in (i + 1)..g.lanes_geom.len() {
            let mut min_d = f64::INFINITY;
            let mut witness = (0.0, 0.0);
            for wa in g.lanes_geom[i]
                .p_points_um
                .windows(2)
                .chain(g.lanes_geom[i].n_points_um.windows(2))
            {
                for wb in g.lanes_geom[j]
                    .p_points_um
                    .windows(2)
                    .chain(g.lanes_geom[j].n_points_um.windows(2))
                {
                    let (d, wx, wy) = ortho_seg_distance(wa[0], wa[1], wb[0], wb[1]);
                    if d < min_d {
                        min_d = d;
                        witness = (wx, wy);
                    }
                }
            }
            let gap = min_d - rules.wire_width_um;
            if gap < required_shield - 1e-9 {
                out.push(CoDrcViolation {
                    rule_id: "SERDES.SHIELD",
                    link_name: link_name.into(),
                    tier: g.tier,
                    x_um: witness.0,
                    y_um: witness.1,
                    required: required_shield,
                    actual: gap,
                    detail: format!(
                        "inter-lane shield clearance between lanes {i} and {j} violated"
                    ),
                });
            }
        }
    }
    Ok(())
}

fn check_sync_wire(
    link_name: &str,
    g: &SyncWireGeometry,
    elmore_ps: f64,
    rules: &SpatialLinkRules,
    out: &mut Vec<CoDrcViolation>,
) {
    if elmore_ps > rules.wire_max_elmore_ps + 1e-9 {
        let (x, y) = g.points_um[g.points_um.len() - 1];
        out.push(CoDrcViolation {
            rule_id: "WIRE.ELMORE",
            link_name: link_name.into(),
            tier: g.tier,
            x_um: x,
            y_um: y,
            required: rules.wire_max_elmore_ps,
            actual: elmore_ps,
            detail: format!(
                "SyncWire Elmore delay {elmore_ps:.4} ps exceeds budget {} ps",
                rules.wire_max_elmore_ps
            ),
        });
    }
}

fn check_optical_wdm(
    link_name: &str,
    g: &OpticalWdmGeometry,
    assembly: &SpatialLinkAssembly,
    out: &mut Vec<CoDrcViolation>,
) {
    let rules = &assembly.rules;
    if g.bend_radius_um < rules.wdm_min_bend_radius_um - 1e-12 {
        let (x, y) = g.points_um[0];
        out.push(CoDrcViolation {
            rule_id: "WDM.BEND.RADIUS",
            link_name: link_name.into(),
            tier: g.tier,
            x_um: x,
            y_um: y,
            required: rules.wdm_min_bend_radius_um,
            actual: g.bend_radius_um,
            detail: format!(
                "bend radius {} < minimum {}",
                g.bend_radius_um, rules.wdm_min_bend_radius_um
            ),
        });
    }
    if g.points_um.len() > 2 {
        let required_run = 2.0 * g.bend_radius_um.max(rules.wdm_min_bend_radius_um);
        for seg in g.points_um.windows(2) {
            let run = (seg[1].0 - seg[0].0).abs() + (seg[1].1 - seg[0].1).abs();
            if run < required_run - 1e-9 {
                out.push(CoDrcViolation {
                    rule_id: "WDM.BEND.RADIUS",
                    link_name: link_name.into(),
                    tier: g.tier,
                    x_um: 0.5 * (seg[0].0 + seg[1].0),
                    y_um: 0.5 * (seg[0].1 + seg[1].1),
                    required: required_run,
                    actual: run,
                    detail: format!(
                        "straight waveguide run {run:.4} um shorter than 2x bend radius"
                    ),
                });
            }
        }
    }
}

/// Independently verify all multi-domain Co-DRC rules and recomputed parasitics.
pub fn check_spatial_co_drc(assembly: &SpatialLinkAssembly) -> Result<(), SpatialLinkError> {
    super::validate_inputs(
        &assembly.name,
        &assembly.rules,
        &assembly.islands,
        assembly.links.iter().map(|l| &l.spec),
    )?;
    let mut violations = Vec::new();
    for (idx, link) in assembly.links.iter().enumerate() {
        super::drc_geometry::verify_route(assembly, idx)?;
        let recomputed = extract_link(&link.spec, &link.geometry, &assembly.rules)?;
        if recomputed != link.parasitics {
            return Err(SpatialLinkError::Invalid(format!(
                "stale or inconsistent extracted parasitics on {}",
                link.spec.name
            )));
        }
        match &link.geometry {
            RoutedGeometry::SyncWire(g) => {
                check_sync_wire(
                    &link.spec.name,
                    g,
                    recomputed.elmore_ps,
                    &assembly.rules,
                    &mut violations,
                );
            }
            RoutedGeometry::HybridBond(g) => {
                check_hybrid_bond(&link.spec.name, g, assembly, &mut violations);
            }
            RoutedGeometry::SerDes(g) => {
                check_serdes(&link.spec.name, g, &assembly.rules, &mut violations)?;
            }
            RoutedGeometry::OpticalWdm(g) => {
                check_optical_wdm(&link.spec.name, g, assembly, &mut violations);
            }
        }
    }
    check_pairwise_links(assembly, &mut violations);
    super::drc_cross_domain::check_cross_domain(assembly, &mut violations);
    if violations.is_empty() {
        Ok(())
    } else {
        Err(SpatialLinkError::Violations(violations))
    }
}
