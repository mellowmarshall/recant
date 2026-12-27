#![doc = "Full-die GALS placement, electrical and optical signoff, and schedule comparisons."]

pub mod benchmarks;
mod drc;
mod extract;
mod report;
mod spice;
mod svg;

use std::collections::BTreeMap;
use std::fmt;

use crate::clock_tree::{ClockTreeError, route_clock_tree};
use crate::island_floorplan::benchmarks::Benchmark;
use crate::island_floorplan::{Floorplan, place_islands};
use crate::rules::Rules;
use crate::wdm_router::{PhotonicDesignRules, WdmRouting, route_wdm};

pub use drc::{CoDrcRules, Violation, check_co_drc};
pub use extract::{IslandExtraction, PhaseExtraction, PhaseNetwork, PiSegment};

/// Both schedules use exactly the same wires, vias, taps and optical paths.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Schedule {
    /// Original phase assignment.
    Unbalanced,
    /// Load redistributed across phases.
    PhaseBalanced,
}

impl Schedule {
    /// Stable comparison order.
    pub const BOTH: [Self; 2] = [Self::Unbalanced, Self::PhaseBalanced];
}

/// Closed rectangle with micrometre coordinates, including metal width.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct UmRect {
    /// West edge.
    pub x0: f64,
    /// South edge.
    pub y0: f64,
    /// East edge.
    pub x1: f64,
    /// North edge.
    pub y1: f64,
}

impl UmRect {
    fn inside(&self, width: f64, height: f64) -> bool {
        self.x0 >= 0.0
            && self.x0 < self.x1
            && self.x1 <= width
            && self.y0 >= 0.0
            && self.y0 < self.y1
            && self.y1 <= height
    }

    fn translate(self, x: f64, y: f64) -> Self {
        Self {
            x0: self.x0 + x,
            x1: self.x1 + x,
            y0: self.y0 + y,
            y1: self.y1 + y,
        }
    }
}

/// Electrical and thermal inputs for one island.
#[derive(Clone, Debug)]
pub struct IslandProfile {
    /// Load at each leaf, indexed by phase, in fF.
    pub unbalanced_ff: Vec<f64>,
    /// Redistributed load at each leaf, indexed by phase, in fF.
    pub phase_balanced_ff: Vec<f64>,
    /// Hot regions relative to the southwest core corner. Use the entire
    /// footprint to classify a whole high-power island as a heat source.
    pub hotspots_um: Vec<UmRect>,
}

/// Inputs to the same placement and routing for both schedule variants.
#[derive(Clone, Debug)]
pub struct FullDieSpec {
    /// Island declarations, placement order and directed connections.
    pub design: Benchmark,
    /// Exactly one profile per named island.
    pub profiles: BTreeMap<String, IslandProfile>,
    /// Optical pitch, bend, crossing and loss parameters.
    pub photonic: PhotonicDesignRules,
    /// Independent cross-domain clearance requirements.
    pub clearances: CoDrcRules,
}

/// A physical wire, landing pad or via in global die coordinates.
#[derive(Clone, Debug, PartialEq)]
pub struct MetalShape {
    /// M4, M5 or V4.
    pub layer: &'static str,
    /// Actual drawn bounds, including end caps.
    pub bounds: UmRect,
}

/// Routing and signoff for one clock domain.
#[derive(Clone, Debug, PartialEq)]
pub struct ClockIsland {
    /// Global hot regions in µm.
    pub hotspots_um: Vec<UmRect>,
    /// Shared physical networks in phase order.
    pub phases: Vec<PhaseNetwork>,
    unbalanced: IslandExtraction,
    balanced: IslandExtraction,
}

impl ClockIsland {
    /// Extracted loads and timing for this assignment.
    pub fn extraction(&self, schedule: Schedule) -> &IslandExtraction {
        match schedule {
            Schedule::Unbalanced => &self.unbalanced,
            Schedule::PhaseBalanced => &self.balanced,
        }
    }
}

/// A checked assembly. Geometry and metrics stay together through export.
#[derive(Clone, Debug, PartialEq)]
pub struct FullDie {
    name: String,
    floorplan: Floorplan,
    routing: WdmRouting,
    clocks: Vec<ClockIsland>,
    clearances: CoDrcRules,
}

impl FullDie {
    /// Placed cores, guards and optical endpoints, in µm.
    pub fn floorplan(&self) -> &Floorplan {
        &self.floorplan
    }

    /// Directed guides with verified loss and crossings.
    pub fn routing(&self) -> &WdmRouting {
        &self.routing
    }

    /// Domains in the same order as the floorplan.
    pub fn clocks(&self) -> &[ClockIsland] {
        &self.clocks
    }

    /// Largest insertion loss, including both couplers.
    pub fn worst_loss_db(&self) -> f64 {
        self.routing
            .links
            .iter()
            .map(|g| g.metrics.loss_db)
            .fold(0.0, f64::max)
    }
}

/// Invalid inputs or an independently witnessed cross-domain failure.
#[derive(Debug, PartialEq)]
pub enum FullDieError {
    /// Input, placement, routing or extraction failure.
    Invalid(String),
    /// Every failing cross-domain clearance.
    Violations(Vec<Violation>),
}

impl fmt::Display for FullDieError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Invalid(reason) => f.write_str(reason),
            Self::Violations(items) => {
                write!(f, "{} cross-domain violations: {items:?}", items.len())
            }
        }
    }
}

impl std::error::Error for FullDieError {}

impl From<String> for FullDieError {
    fn from(reason: String) -> Self {
        Self::Invalid(reason)
    }
}

impl From<ClockTreeError> for FullDieError {
    fn from(error: ClockTreeError) -> Self {
        Self::Invalid(error.to_string())
    }
}

/// Place, route and extract both schedules. No exportable assembly is
/// returned on a placement, metal, optical or cross-domain DRC failure.
pub fn assemble_full_die(spec: &FullDieSpec) -> Result<FullDie, FullDieError> {
    if spec.design.links.is_empty() {
        return Err(FullDieError::Invalid("expected optical links".into()));
    }
    assemble_plane(spec)
}

/// A stack supplies its optical links through the spatial router.
pub(crate) fn assemble_plane(spec: &FullDieSpec) -> Result<FullDie, FullDieError> {
    let b = &spec.design;
    spec.clearances.validate()?;
    if b.name.trim().is_empty() || b.islands.len() < 2 || spec.profiles.len() != b.islands.len() {
        return Err(FullDieError::Invalid(
            "expected a named multi-island design with profiles and links".into(),
        ));
    }
    let floorplan = place_islands(&b.islands, b.columns, spec.photonic)?;
    let routing = route_wdm(&floorplan, &b.links)?;
    let rules = Rules::asap7();
    let mut clocks = Vec::new();
    for site in &floorplan.islands {
        let s = &site.spec;
        let profile = spec
            .profiles
            .get(&s.name)
            .ok_or_else(|| format!("missing profile for {}", s.name))?;
        let mut hotspots_um = Vec::new();
        for hot in &profile.hotspots_um {
            if !hot.inside(s.width_um as f64, s.height_um as f64) {
                return Err(FullDieError::Invalid(format!(
                    "invalid hotspot on {}",
                    s.name
                )));
            }
            hotspots_um.push(hot.translate(site.core.x0 as f64, site.core.y0 as f64));
        }
        let clock = s.clock_spec(&rules);
        let mut tree = route_clock_tree(&clock, &rules)?;
        let phases = extract::networks(&tree, &clock, &rules, site.core)?;
        let unbalanced = extract::schedule(&mut tree, &clock, &rules, &profile.unbalanced_ff)?;
        let balanced = extract::schedule(&mut tree, &clock, &rules, &profile.phase_balanced_ff)?;
        clocks.push(ClockIsland {
            hotspots_um,
            phases,
            unbalanced,
            balanced,
        });
    }
    let die = FullDie {
        name: b.name.into(),
        floorplan,
        routing,
        clocks,
        clearances: spec.clearances,
    };
    check_co_drc(&die, &spec.clearances)?;
    Ok(die)
}

#[cfg(test)]
mod report_tests;
#[cfg(test)]
mod spice_tests;
#[cfg(test)]
mod tests;
