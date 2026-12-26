//! Row-major GALS die placement. One database unit here is one integer
//! micrometre. The origin is the southwest die corner and north increases y.
//! Only the clock model converts dimensions to nanometres.

pub mod benchmarks;

use std::collections::BTreeSet;

use crate::clock_tree::{
    ClockFamily, ClockTreeSpec, SignoffStatus, route_clock_tree, verify_clock_tree,
};
use crate::rules::Rules;
use crate::shapes::Rect;
use crate::wdm_router::PhotonicDesignRules;

/// Integer (x, y) in µm.
pub type Point = (i64, i64);

/// Bound the die so squared Euclidean distances and clock conversion fit i64.
pub(crate) const MAX_UM: i64 = 1_000_000_000;

/// Edge of the island core carrying a coupler.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Edge {
    /// Top.
    North,
    /// Bottom.
    South,
    /// Right.
    East,
    /// Left.
    West,
}

impl Edge {
    pub(crate) fn outward(self, p: Point, q: Point) -> bool {
        match self {
            Self::North => p.0 == q.0 && p.1 < q.1,
            Self::South => p.0 == q.0 && p.1 > q.1,
            Self::East => p.1 == q.1 && p.0 < q.0,
            Self::West => p.1 == q.1 && p.0 > q.0,
        }
    }
}

/// Direction of a point-to-point WDM coupler.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum PortKind {
    /// Optical transmitter.
    Tx,
    /// Optical receiver.
    Rx,
}

/// A single attachment, strictly between the corners of its edge.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct PortSpec {
    /// Unique within this island.
    pub name: String,
    /// Transceiver direction.
    pub kind: PortKind,
    /// Perimeter side.
    pub edge: Edge,
    /// From the west on horizontal edges, south on vertical edges, in µm.
    pub offset_um: i64,
}

impl PortSpec {
    /// Exact coordinates on a placed footprint.
    pub fn position(&self, core: Rect) -> Point {
        let d = self.offset_um;
        match self.edge {
            Edge::North => (core.x0 + d, core.y1),
            Edge::South => (core.x0 + d, core.y0),
            Edge::East => (core.x1, core.y0 + d),
            Edge::West => (core.x0, core.y0 + d),
        }
    }
}

/// A locally synchronous island, exclusive of its guard ring.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct IslandSpec {
    /// Unique die-wide identifier.
    pub name: String,
    /// Core width in µm.
    pub width_um: i64,
    /// Core height in µm.
    pub height_um: i64,
    /// 4 for 2LAL or 8 for S2LAL.
    pub phase_count: usize,
    /// Power-of-two (rows, columns) of H-tree taps.
    pub clock_grid: (usize, usize),
    /// Thermal keepout on all four sides, in µm.
    pub guard_ring_um: i64,
    /// Optical pads.
    pub ports: Vec<PortSpec>,
}

/// Result of routing and verifying one ASAP7 H-tree at a 10 ns ramp.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ClockSummary {
    /// Global leaf-to-leaf Elmore skew in seconds.
    pub skew_s: f64,
    /// Upper-metal physical violations.
    pub drc_violations: usize,
    /// Combined timing and physical verdict.
    pub status: SignoffStatus,
}

/// Core rectangle and its clock signoff.
#[derive(Clone, Debug, PartialEq)]
pub struct PlacedIsland {
    /// Original declaration.
    pub spec: IslandSpec,
    /// Core in die coordinates, in µm.
    pub core: Rect,
    /// Island H-tree results.
    pub clock: ClockSummary,
}

impl PlacedIsland {
    /// Closed keepout in µm. Only this island's normal port stubs may enter.
    pub fn keepout(&self) -> Rect {
        let r = self.core;
        let g = self.spec.guard_ring_um;
        Rect::new(r.x0 - g, r.y0 - g, r.x1 + g, r.y1 + g)
    }
}

/// The die includes one routing channel around the outside of the array.
#[derive(Clone, Debug, PartialEq)]
pub struct Floorplan {
    /// Die width from x = 0.
    pub width_um: i64,
    /// Die height from y = 0.
    pub height_um: i64,
    /// Physical and optical assumptions used throughout routing and extraction.
    pub rules: PhotonicDesignRules,
    /// In declaration order.
    pub islands: Vec<PlacedIsland>,
}

impl Floorplan {
    pub(crate) fn contains(&self, (x, y): Point) -> bool {
        (0..=self.width_um).contains(&x) && (0..=self.height_um).contains(&y)
    }
}

impl IslandSpec {
    pub(crate) fn validate(&self, rules: &PhotonicDesignRules) -> Result<(), String> {
        let (rows, cols) = self.clock_grid;
        if self.name.trim().is_empty()
            || !matches!(self.phase_count, 4 | 8)
            || ![rows, cols]
                .into_iter()
                .all(|n| n.is_power_of_two() && n <= crate::clock_tree::MAX_HTREE_DIM)
            || ![self.width_um, self.height_um, self.guard_ring_um]
                .into_iter()
                .all(|n| (1..=MAX_UM).contains(&n))
        {
            return Err(format!("invalid island or clock grid on {}", self.name));
        }
        if rules.channel_spacing_um
            < 2 * self.guard_ring_um + rules.routing_tracks * rules.track_pitch_um
        {
            return Err(format!("insufficient channel spacing for {}", self.name));
        }
        let mut names = BTreeSet::new();
        let mut pads = BTreeSet::new();
        for p in &self.ports {
            let length = match p.edge {
                Edge::North | Edge::South => self.width_um,
                Edge::East | Edge::West => self.height_um,
            };
            if p.name.trim().is_empty()
                || !names.insert(&p.name)
                || !(1..length).contains(&p.offset_um)
                || !pads.insert(p.position(Rect::new(0, 0, self.width_um, self.height_um)))
            {
                return Err(format!(
                    "invalid or duplicate pad {} on {}",
                    p.name, self.name
                ));
            }
        }
        Ok(())
    }

    pub(crate) fn clock_spec(&self, rules: &Rules) -> ClockTreeSpec {
        let family = if self.phase_count == 4 {
            ClockFamily::Lal2
        } else {
            ClockFamily::S2lal
        };
        let (rows, cols) = self.clock_grid;
        ClockTreeSpec::asap7_grid(
            &self.name,
            family,
            rows,
            cols,
            self.width_um as f64 * 1000.0 / cols as f64,
            self.height_um as f64 * 1000.0 / rows as f64,
            10e-9,
            rules,
        )
    }

    fn clock(&self, rules: &Rules) -> Result<ClockSummary, String> {
        let spec = self.clock_spec(rules);
        let tree = route_clock_tree(&spec, rules).map_err(|e| e.to_string())?;
        let result = verify_clock_tree(&tree, &spec, rules).map_err(|e| e.to_string())?;
        Ok(ClockSummary {
            skew_s: result.delta_tau_max_s,
            drc_violations: result.drc_violations.len(),
            status: result.status,
        })
    }
}

/// Pack 1 to 16 islands left to right, starting a new row above the tallest
/// core in the previous row. The channel width includes both guard rings.
pub fn place_islands(
    specs: &[IslandSpec],
    columns: usize,
    rules: PhotonicDesignRules,
) -> Result<Floorplan, String> {
    rules.validate()?;
    if !(1..=16).contains(&specs.len()) || !(1..=specs.len()).contains(&columns) {
        return Err("expected 1..=16 islands and 1..=N columns".into());
    }
    let mut names = BTreeSet::new();
    for spec in specs {
        spec.validate(&rules)?;
        if !names.insert(&spec.name) {
            return Err(format!("duplicate island {}", spec.name));
        }
    }
    let metal = Rules::asap7();
    let gap = rules.channel_spacing_um;
    let mut islands = Vec::with_capacity(specs.len());
    let (mut width, mut y) = (0, gap);
    for row in specs.chunks(columns) {
        let (mut x, mut top) = (gap, y);
        for spec in row {
            let core = Rect::new(x, y, x + spec.width_um, y + spec.height_um);
            x = core.x1 + gap;
            top = top.max(core.y1);
            if x > MAX_UM || top + gap > MAX_UM {
                return Err("die dimensions exceed coordinate range".into());
            }
            islands.push(PlacedIsland {
                spec: spec.clone(),
                core,
                clock: spec.clock(&metal)?,
            });
        }
        width = width.max(x);
        y = top + gap;
    }
    Ok(Floorplan {
        width_um: width,
        height_um: y,
        rules,
        islands,
    })
}

#[cfg(test)]
mod tests;

#[cfg(test)]
mod report_tests;
