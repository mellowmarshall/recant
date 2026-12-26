#![doc = "Independent clearance checks on final metal, hot regions, pads and routed bends."]

use super::{FullDie, FullDieError, UmRect};
use crate::wdm_drc::check_wdm_drc;

/// Assumed optical keepouts around each perimeter port. The bank centre
/// and coupler centre coincide. Limits are inclusive, in µm.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct CoDrcRules {
    /// Radial metal clearance from the microring bank centre.
    pub mrr_keepout_um: f64,
    /// Half-side of the square coupler exclusion zone.
    pub coupler_keepout_um: f64,
    /// Radial hot-region clearance to limit thermo-optic detuning.
    pub thermal_keepout_um: f64,
}

impl Default for CoDrcRules {
    fn default() -> Self {
        Self {
            mrr_keepout_um: 15.,
            coupler_keepout_um: 12.,
            thermal_keepout_um: 40.,
        }
    }
}

impl CoDrcRules {
    pub(super) fn validate(&self) -> Result<(), FullDieError> {
        for d in [
            self.mrr_keepout_um,
            self.coupler_keepout_um,
            self.thermal_keepout_um,
        ] {
            if !d.is_finite() || d <= 0.0 {
                return Err(FullDieError::Invalid(
                    "invalid cross-domain clearance".into(),
                ));
            }
        }
        Ok(())
    }
}

/// Closest drawn point or offending bend vertex and the measured shortfall.
#[derive(Clone, Debug, PartialEq)]
pub struct Violation {
    /// Stable clearance identifier.
    pub rule_id: &'static str,
    /// Global horizontal coordinate.
    pub x_um: f64,
    /// Global vertical coordinate.
    pub y_um: f64,
    /// Minimum allowed clearance.
    pub required_um: f64,
    /// Measured clearance in the same metric.
    pub actual_um: f64,
    /// Affected route or region and optical endpoint.
    pub detail: String,
}

impl UmRect {
    fn nearest(self, x: f64, y: f64) -> (f64, f64) {
        (x.clamp(self.x0, self.x1), y.clamp(self.y0, self.y1))
    }
}

fn check_bends(die: &FullDie, out: &mut Vec<Violation>) {
    let radius = die.floorplan.rules.min_bend_radius_um;
    for guide in &die.routing.links {
        for turn in guide.points.windows(3) {
            let (x, y) = turn[1];
            for site in &die.floorplan.islands {
                let c = site.core;
                let dx = (x - x.clamp(c.x0, c.x1)).abs();
                let dy = (y - y.clamp(c.y0, c.y1)).abs();
                let actual = dx.max(dy);
                let required = site.spec.guard_ring_um + radius;
                if actual < required {
                    out.push(Violation {
                        rule_id: "WDM.BEND.GUARD",
                        x_um: x as f64,
                        y_um: y as f64,
                        required_um: required as f64,
                        actual_um: actual as f64,
                        detail: format!("{} bend beside {}", guide.link.name, site.spec.name),
                    });
                }
            }
        }
    }
}

/// Recheck a routed die under the supplied limits, independent of routing
/// costs and occupancy. The square around each turn reserves both tangent
/// arms, including on the first and last stubs. Straight links have no turn.
/// All pads, including unused ones, are sensitive to every clock domain.
pub fn check_co_drc(die: &FullDie, rules: &CoDrcRules) -> Result<(), FullDieError> {
    rules.validate()?;
    check_wdm_drc(&die.floorplan, &die.routing)?;
    let sites = &die.floorplan.islands;
    if sites.len() != die.clocks.len() {
        return Err(FullDieError::Invalid("missing clock domain".into()));
    }
    let mut out = Vec::new();
    check_bends(die, &mut out);
    for (site, clock) in sites.iter().zip(&die.clocks) {
        let core = site.core;
        let inside = |r: UmRect| {
            r.inside(core.x1 as f64, core.y1 as f64)
                && r.x0 >= core.x0 as f64
                && r.y0 >= core.y0 as f64
        };
        let point_inside = |&(x, y): &(f64, f64)| {
            (core.x0 as f64..=core.x1 as f64).contains(&x)
                && (core.y0 as f64..=core.y1 as f64).contains(&y)
        };
        if clock.phases.len() != site.spec.phase_count
            || clock.phases.iter().any(|p| {
                p.metal.is_empty()
                    || p.metal.iter().any(|m| !inside(m.bounds))
                    || p.nodes_um.is_empty()
                    || !p.nodes_um.iter().all(point_inside)
            })
            || clock.hotspots_um.iter().any(|&h| !inside(h))
        {
            return Err(FullDieError::Invalid(format!(
                "invalid geometry on {}",
                site.spec.name
            )));
        }
        for target in sites {
            for port in &target.spec.ports {
                let (px, py) = port.position(target.core);
                let (x, y) = (px as f64, py as f64);
                let mut check = |r: UmRect,
                                 rule_id,
                                 required_um,
                                 square: bool,
                                 source: std::fmt::Arguments<'_>| {
                    let (x_um, y_um) = r.nearest(x, y);
                    let (dx, dy) = ((x_um - x).abs(), (y_um - y).abs());
                    let actual_um = if square { dx.max(dy) } else { dx.hypot(dy) };
                    if actual_um < required_um {
                        out.push(Violation {
                            rule_id,
                            x_um,
                            y_um,
                            required_um,
                            actual_um,
                            detail: format!(
                                "{} {} near {}.{}",
                                site.spec.name, source, target.spec.name, port.name
                            ),
                        });
                    }
                };
                for hot in &clock.hotspots_um {
                    check(
                        *hot,
                        "THERMAL.MRR",
                        rules.thermal_keepout_um,
                        false,
                        format_args!("hotspot"),
                    );
                }
                for phase in &clock.phases {
                    for m in &phase.metal {
                        let source = format_args!("{} {}", phase.name, m.layer);
                        check(m.bounds, "CLOCK.MRR", rules.mrr_keepout_um, false, source);
                        check(
                            m.bounds,
                            "CLOCK.COUPLER",
                            rules.coupler_keepout_um,
                            true,
                            source,
                        );
                    }
                }
            }
        }
    }
    if out.is_empty() {
        Ok(())
    } else {
        Err(FullDieError::Violations(out))
    }
}
