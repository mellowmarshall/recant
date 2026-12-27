use super::drc_pairwise::seg_box_distance;
use super::{
    CoDrcViolation, KeepoutBox, OpticalWdmGeometry, RoutedGeometry, RoutedSpatialLink,
    SpatialLinkAssembly, SpatialLinkRules,
};

#[derive(Clone, Copy)]
struct Obstacle<'a> {
    name: &'a str,
    bounds: KeepoutBox,
    half_width: f64,
    shield: f64,
}

impl Obstacle<'_> {
    fn check(
        self,
        other: &str,
        rule_id: &'static str,
        required: f64,
        (actual, x_um, y_um): (f64, f64, f64),
        out: &mut Vec<CoDrcViolation>,
    ) {
        if actual < required - 1e-9 {
            out.push(CoDrcViolation {
                rule_id,
                link_name: self.name.into(),
                tier: self.bounds.tier,
                x_um,
                y_um,
                required,
                actual,
                detail: format!("insufficient clearance to {other}"),
            });
        }
    }
}

fn metal_segments<'a>(link: &'a RoutedSpatialLink, rules: &SpatialLinkRules) -> Vec<Obstacle<'a>> {
    let mut segments = Vec::new();
    let mut add = |path: &[(f64, f64)], width: f64, shield: f64| {
        for w in path.windows(2) {
            let (a, b) = (w[0], w[1]);
            segments.push(Obstacle {
                name: &link.spec.name,
                bounds: KeepoutBox::new(
                    link.spec.src.tier,
                    a.0.min(b.0),
                    a.1.min(b.1),
                    a.0.max(b.0),
                    a.1.max(b.1),
                ),
                half_width: 0.5 * width,
                shield,
            });
        }
    };
    match &link.geometry {
        RoutedGeometry::SyncWire(g) => add(&g.points_um, g.bus_width_um, 0.0),
        RoutedGeometry::HybridBond(g) => add(&g.rdl_points_um, rules.wire_width_um, 0.0),
        RoutedGeometry::SerDes(g) => {
            let shield = g.shield_spacing_um.max(rules.serdes_shield_spacing_um);
            for lane in &g.lanes_geom {
                add(&lane.p_points_um, rules.wire_width_um, shield);
                add(&lane.n_points_um, rules.wire_width_um, shield);
            }
        }
        RoutedGeometry::OpticalWdm(_) => {}
    }
    segments
}

fn optical_clearance(
    name: &str,
    guide: &OpticalWdmGeometry,
    obstacle: Obstacle<'_>,
    island: bool,
    rules: &SpatialLinkRules,
    out: &mut Vec<CoDrcViolation>,
) {
    if guide.tier != obstacle.bounds.tier {
        return;
    }
    let source = Obstacle { name, ..obstacle };
    let pts = &guide.points_um;
    let rule = if island {
        "WDM.ISLAND.KEEPOUT"
    } else {
        "WDM.METAL.KEEPOUT"
    };
    for w in pts.windows(2) {
        let (d, x, y) = seg_box_distance(w[0], w[1], obstacle.bounds);
        source.check(
            obstacle.name,
            rule,
            rules.wdm_metal_keepout_um,
            (d - obstacle.half_width, x, y),
            out,
        );
    }
    for end in [pts[0], pts[pts.len() - 1]] {
        let (d, x, y) = seg_box_distance(end, end, obstacle.bounds);
        source.check(
            obstacle.name,
            "WDM.MRR.KEEPOUT",
            guide.mrr_keepout_um,
            (d - obstacle.half_width, x, y),
            out,
        );
    }
}

pub(super) fn check_cross_domain(assembly: &SpatialLinkAssembly, out: &mut Vec<CoDrcViolation>) {
    let rules = &assembly.rules;
    let metals: Vec<_> = assembly
        .links
        .iter()
        .map(|link| metal_segments(link, rules))
        .collect();
    for (i, traces) in metals.iter().enumerate() {
        for &a in traces {
            for &b in metals[i + 1..].iter().flatten() {
                if a.bounds.tier != b.bounds.tier {
                    continue;
                }
                let (d, x, y) = a.bounds.distance_to_box(b.bounds);
                let gap = d - a.half_width - b.half_width;
                let shield = a.shield.max(b.shield);
                let (rule, required) = if a.shield > 0.0 && b.shield > 0.0 {
                    ("SERDES.SHIELD", shield)
                } else {
                    ("WIRE.CLEARANCE", rules.wire_min_spacing_um.max(shield))
                };
                a.check(b.name, rule, required, (gap, x, y), out);
            }
        }
    }
    for (i, link) in assembly.links.iter().enumerate() {
        match &link.geometry {
            RoutedGeometry::HybridBond(g) => {
                for (j, traces) in metals.iter().enumerate() {
                    if i == j {
                        continue;
                    }
                    for &m in traces {
                        if (g.tier_low..=g.tier_high).contains(&m.bounds.tier) {
                            let (d, x, y) = m.bounds.distance_to_box(g.array_bbox_um);
                            let required = g
                                .koz_um
                                .max(rules.hybrid_koz_um)
                                .max(rules.wire_min_spacing_um)
                                .max(m.shield);
                            m.check(
                                &link.spec.name,
                                "HYBRID.TSV.KOZ.METAL",
                                required,
                                (d - m.half_width, x, y),
                                out,
                            );
                        }
                    }
                }
            }
            RoutedGeometry::OpticalWdm(g) => {
                let check = |obstacle, island, out: &mut Vec<CoDrcViolation>| {
                    optical_clearance(&link.spec.name, g, obstacle, island, rules, out);
                };
                for &m in metals.iter().flatten() {
                    check(m, false, out);
                }
                for other in &assembly.links {
                    if let RoutedGeometry::HybridBond(h) = &other.geometry
                        && (h.tier_low..=h.tier_high).contains(&g.tier)
                    {
                        check(
                            Obstacle {
                                name: &other.spec.name,
                                bounds: KeepoutBox {
                                    tier: g.tier,
                                    ..h.array_bbox_um
                                },
                                half_width: 0.0,
                                shield: 0.0,
                            },
                            false,
                            out,
                        );
                    }
                }
                for island in &assembly.islands {
                    check(
                        Obstacle {
                            name: &island.name,
                            bounds: island.bounds,
                            half_width: 0.0,
                            shield: 0.0,
                        },
                        true,
                        out,
                    );
                }
            }
            _ => {}
        }
    }
}
