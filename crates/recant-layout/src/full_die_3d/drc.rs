#![doc = "Tier-local keepouts against drawn clock metal, via pads and guarded footprints."]

use super::{FullDie3d, Schedule};
use crate::full_die::{ClockIsland, FullDie, IslandExtraction};
use crate::spatial_links::{
    CoDrcViolation, KeepoutBox, RoutedGeometry, SpatialLinkError, SpatialLinkRules,
    check_spatial_co_drc,
};

type Point = (f64, f64);

fn drawn(tier: u8, clock: &ClockIsland) -> impl Iterator<Item = KeepoutBox> {
    clock.phases.iter().flat_map(move |phase| {
        phase.metal.iter().map(move |shape| {
            let b = shape.bounds;
            KeepoutBox::new(tier, b.x0, b.y0, b.x1, b.y1)
        })
    })
}

pub(super) fn check_bounds(
    planes: &[FullDie; 2],
    r: &SpatialLinkRules,
) -> Result<(), SpatialLinkError> {
    r.validate()?;
    for (t, plane) in planes.iter().enumerate() {
        let tier = t as u8;
        for (site, clock) in plane.floorplan().islands.iter().zip(plane.clocks()) {
            if let Some(b) = drawn(tier, clock)
                .find(|b| !b.is_valid_in(r.die_width_um, r.die_height_um, r.tier_count))
            {
                return Err(SpatialLinkError::Violations(vec![CoDrcViolation {
                    rule_id: "CLOCK.DIE.BOUNDS",
                    tier,
                    link_name: site.spec.name.clone(),
                    x_um: b.x1_um,
                    y_um: b.y1_um,
                    required: 0.,
                    actual: b
                        .x0_um
                        .min(b.y0_um)
                        .min(r.die_width_um - b.x1_um)
                        .min(r.die_height_um - b.y1_um),
                    detail: "drawn clock metal outside common die outline".into(),
                }]));
            }
        }
    }
    Ok(())
}

fn improved(a: &IslandExtraction, b: &IslandExtraction) -> bool {
    let total = |e: &IslandExtraction| e.phases.iter().map(|p| p.tap_ff).sum::<f64>();
    a.timing.is_pass()
        && b.timing.is_pass()
        && (total(a) - total(b)).abs() <= 1e-12 * total(a)
        && b.variance_ff2 < a.variance_ff2
        && b.variance_ff2 <= 1e-18
        && b.skew_ps <= a.skew_ps
        && b.worst_elmore_ps <= a.worst_elmore_ps
}

struct Obstacle<'a> {
    link: &'a str,
    rule: &'static str,
    bounds: KeepoutBox,
    half_width: f64,
    clearance: f64,
}

fn obstacles(die: &FullDie3d, tier: u8) -> Vec<Obstacle<'_>> {
    let rules = die.spatial.rules();
    let mut out = Vec::new();
    for link in die.spatial.links() {
        let name = link.spec.name.as_str();
        let mut add = |rule, a: Point, b: Point, half_width, clearance| {
            out.push(Obstacle {
                link: name,
                rule,
                half_width,
                clearance,
                bounds: KeepoutBox::new(
                    tier,
                    a.0.min(b.0),
                    a.1.min(b.1),
                    a.0.max(b.0),
                    a.1.max(b.1),
                ),
            });
        };
        let mut wire = |points: &[Point], width, spacing| {
            for pair in points.windows(2) {
                add(
                    "CLOCK.WIRE.CLEARANCE",
                    pair[0],
                    pair[1],
                    0.5 * width,
                    spacing,
                );
            }
        };
        match &link.geometry {
            RoutedGeometry::SyncWire(g) if tier == g.tier => {
                wire(&g.points_um, g.bus_width_um, rules.wire_min_spacing_um);
            }
            RoutedGeometry::SerDes(g) if tier == g.tier => {
                let shield = g.shield_spacing_um.max(rules.serdes_shield_spacing_um);
                for lane in &g.lanes_geom {
                    for path in [&lane.p_points_um, &lane.n_points_um] {
                        wire(
                            path,
                            rules.wire_width_um,
                            shield.max(rules.wire_min_spacing_um),
                        );
                    }
                }
            }
            RoutedGeometry::HybridBond(g) if (g.tier_low..=g.tier_high).contains(&tier) => {
                if link.spec.src.tier == tier {
                    wire(
                        &g.rdl_points_um,
                        rules.wire_width_um,
                        rules.wire_min_spacing_um,
                    );
                }
                let k = g.koz_bbox_um;
                add(
                    "CLOCK.TSV.KEEPOUT",
                    (k.x0_um, k.y0_um),
                    (k.x1_um, k.y1_um),
                    0.,
                    0.,
                );
            }
            RoutedGeometry::OpticalWdm(g) if tier == g.tier => {
                let rule = "CLOCK.WDM.KEEPOUT";
                let pts = &g.points_um;
                for pair in pts.windows(2) {
                    add(rule, pair[0], pair[1], 0., rules.wdm_metal_keepout_um);
                }
                for turn in pts.windows(3) {
                    let (x, y) = turn[1];
                    let r = g.bend_radius_um;
                    let tangent = |(u, v): Point| (u.clamp(x - r, x + r), v.clamp(y - r, y + r));
                    add(
                        rule,
                        tangent(turn[0]),
                        tangent(turn[2]),
                        0.,
                        rules.wdm_metal_keepout_um,
                    );
                }
                for &end in [pts.first().unwrap(), pts.last().unwrap()] {
                    add(rule, end, end, 0., g.mrr_keepout_um);
                }
            }
            _ => {}
        }
    }
    out
}

impl Obstacle<'_> {
    /// Drawn bounds already include half the local clock width on each
    /// edge and the end caps. Only the other trace needs expansion.
    fn check(&self, metal: KeepoutBox, island: &str, guard: bool) -> Option<CoDrcViolation> {
        let (distance, x_um, y_um) = metal.distance_to_box(self.bounds);
        let actual = distance - self.half_width;
        if actual >= self.clearance && distance > 0. {
            return None;
        }
        Some(CoDrcViolation {
            rule_id: if guard {
                "CLOCK.GUARD.CLEARANCE"
            } else {
                self.rule
            },
            link_name: self.link.into(),
            tier: metal.tier,
            x_um,
            y_um,
            required: self.clearance,
            actual,
            detail: format!("{} at {island}", self.rule),
        })
    }
}

/// Repeat the spatial signoff, then collect clock witnesses even when a
/// collision also failed an island rule. An invalid route stops immediately.
pub fn check_co_drc(die: &FullDie3d) -> Result<(), SpatialLinkError> {
    check_bounds(&die.tiers, die.spatial.rules())?;
    let mut failures = match check_spatial_co_drc(&die.spatial) {
        Ok(()) => Vec::new(),
        Err(SpatialLinkError::Violations(items)) => items,
        Err(e) => return Err(e),
    };
    let mut regions = die.spatial.islands().iter();
    for (t, plane) in die.tiers.iter().enumerate() {
        let tier = t as u8;
        let obstacles = obstacles(die, tier);
        for clock in plane.clocks() {
            let region = regions
                .next()
                .ok_or_else(|| SpatialLinkError::Invalid("missing island".into()))?;
            let a = clock.extraction(Schedule::Unbalanced);
            let b = clock.extraction(Schedule::PhaseBalanced);
            if !improved(a, b) {
                failures.push(CoDrcViolation {
                    rule_id: "CLOCK.SKEW.IMPROVEMENT",
                    link_name: region.name.clone(),
                    tier,
                    x_um: region.bounds.x0_um,
                    y_um: region.bounds.y0_um,
                    required: a.skew_ps,
                    actual: b.skew_ps,
                    detail: format!(
                        "check timing, conserved load and phase variance {} -> {} fF²",
                        a.variance_ff2, b.variance_ff2
                    ),
                });
            }
            for obstacle in &obstacles {
                if let Some(guard) = obstacle.check(region.bounds, &region.name, true) {
                    failures.push(guard);
                    if let Some(hit) = drawn(tier, clock)
                        .filter_map(|b| obstacle.check(b, &region.name, false))
                        .min_by(|a, b| a.actual.total_cmp(&b.actual))
                    {
                        failures.push(hit);
                    }
                }
            }
        }
    }
    if failures.is_empty() {
        Ok(())
    } else {
        Err(SpatialLinkError::Violations(failures))
    }
}
