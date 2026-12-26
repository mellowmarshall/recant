//! Deterministic, single-layer silicon-photonic WDM bus routing.
//! One waveguide carries all wavelengths of a directed link.

mod search;

use std::collections::BTreeSet;

use crate::island_floorplan::{Edge, Floorplan, MAX_UM, Point, PortKind};
use crate::wdm_drc::{check_placement, check_wdm_drc};

/// Provenance for the nominal silicon-photonic rules and loss model.
pub const PROVENANCE: &str = "[I] UNCALIBRATED";

/// Physical dimensions in µm and positive optical penalties in dB.
/// Defaults are illustrative, without foundry calibration.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct PhotonicDesignRules {
    /// Core-to-core channel width, including guard rings.
    pub channel_spacing_um: i64,
    /// Number of pitches reserved between rings.
    pub routing_tracks: i64,
    /// Grid pitch for bend locations.
    pub track_pitch_um: i64,
    /// Radius reserved on each arm of a right-angle turn.
    pub min_bend_radius_um: i64,
    /// Minimum parallel centreline separation.
    pub min_waveguide_spacing_um: i64,
    /// Euclidean clearance from every other crossing and bend.
    pub min_crossing_clearance_um: i64,
    /// Propagation loss in dB/cm.
    pub waveguide_loss_db_per_cm: f64,
    /// Loss per right angle.
    pub bend_loss_db: f64,
    /// Loss on each of the two guides at a crossing.
    pub crossing_loss_db: f64,
    /// Loss per optical pad.
    pub coupler_loss_db: f64,
}

impl Default for PhotonicDesignRules {
    fn default() -> Self {
        Self {
            channel_spacing_um: 160,
            routing_tracks: 6,
            track_pitch_um: 20,
            min_bend_radius_um: 10,
            min_waveguide_spacing_um: 5,
            min_crossing_clearance_um: 15,
            waveguide_loss_db_per_cm: 1.5,
            bend_loss_db: 0.02,
            crossing_loss_db: 0.05,
            coupler_loss_db: 0.5,
        }
    }
}

impl PhotonicDesignRules {
    pub(crate) fn validate(&self) -> Result<(), String> {
        if ![
            self.channel_spacing_um,
            self.routing_tracks,
            self.track_pitch_um,
            self.min_bend_radius_um,
            self.min_waveguide_spacing_um,
            self.min_crossing_clearance_um,
        ]
        .into_iter()
        .all(|x| (1..=MAX_UM).contains(&x))
            || self.track_pitch_um < self.min_waveguide_spacing_um
            || ![
                self.waveguide_loss_db_per_cm,
                self.bend_loss_db,
                self.crossing_loss_db,
                self.coupler_loss_db,
            ]
            .into_iter()
            .all(|x| x.is_finite() && x > 0.0)
        {
            return Err("invalid photonic pitch, dimensions or optical loss".into());
        }
        Ok(())
    }

    fn propagation(&self, length_um: i64) -> f64 {
        self.waveguide_loss_db_per_cm * (length_um as f64 / 1000.0 / 10.0)
    }
}

/// Named island and pad.
#[derive(Clone, Debug, Eq, Ord, PartialEq, PartialOrd)]
pub struct Endpoint {
    /// Island identifier.
    pub island: String,
    /// Coupler identifier.
    pub port: String,
}

/// One directed connection, with dedicated end couplers.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct WdmLink {
    /// Unique bus name.
    pub name: String,
    /// Transmitting pad.
    pub tx: Endpoint,
    /// Receiving pad.
    pub rx: Endpoint,
}

#[derive(Clone, Copy)]
pub(crate) struct Pad {
    pub island: usize,
    pub point: Point,
    pub edge: Edge,
}

impl Endpoint {
    fn locate(&self, die: &Floorplan, kind: PortKind) -> Result<Pad, String> {
        let (island, site) = die
            .islands
            .iter()
            .enumerate()
            .find(|(_, i)| i.spec.name == self.island)
            .ok_or_else(|| format!("unknown island {}", self.island))?;
        let p = site
            .spec
            .ports
            .iter()
            .find(|p| p.name == self.port && p.kind == kind)
            .ok_or_else(|| format!("missing {kind:?} port {} on {}", self.port, self.island))?;
        Ok(Pad {
            island,
            point: p.position(site.core),
            edge: p.edge,
        })
    }
}

pub(crate) fn resolve<'a>(
    die: &Floorplan,
    links: impl Iterator<Item = &'a WdmLink>,
) -> Result<Vec<[Pad; 2]>, String> {
    let mut names = BTreeSet::new();
    let mut used = BTreeSet::new();
    links
        .map(|link| {
            if link.name.trim().is_empty()
                || !names.insert(&link.name)
                || link.tx.island == link.rx.island
                || !used.insert(&link.tx)
                || !used.insert(&link.rx)
            {
                return Err(format!(
                    "duplicate name, self-loop or reused pad on {}",
                    link.name
                ));
            }
            Ok([
                link.tx.locate(die, PortKind::Tx)?,
                link.rx.locate(die, PortKind::Rx)?,
            ])
        })
        .collect()
}

/// Extracted values for one Manhattan centreline.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct OpticalMetrics {
    /// Exact length including port stubs.
    pub length_um: i64,
    /// Length in millimetres.
    pub length_mm: f64,
    /// Number of 90 degree turns.
    pub bends: usize,
    /// Crossings on this guide.
    pub crossings: usize,
    /// Insertion loss including two couplers, in dB.
    pub loss_db: f64,
}

impl OpticalMetrics {
    pub(crate) fn extract(
        r: &PhotonicDesignRules,
        length_um: i64,
        bends: usize,
        crossings: usize,
    ) -> Result<Self, String> {
        let length_mm = length_um as f64 / 1000.0;
        let loss_db = r.propagation(length_um)
            + bends as f64 * r.bend_loss_db
            + crossings as f64 * r.crossing_loss_db
            + 2.0 * r.coupler_loss_db;
        if !loss_db.is_finite() {
            return Err("non-finite optical loss".into());
        }
        Ok(Self {
            length_um,
            length_mm,
            bends,
            crossings,
            loss_db,
        })
    }
}

/// A routed connection and its physical extraction.
#[derive(Clone, Debug, PartialEq)]
pub struct RoutedLink {
    /// Original net declaration.
    pub link: WdmLink,
    /// TX, zero or more right-angle bends, RX.
    pub points: Vec<Point>,
    /// Optical extraction.
    pub metrics: OpticalMetrics,
}

/// A routed set of WDM links.
#[derive(Clone, Debug, PartialEq)]
pub struct WdmRouting {
    /// In input order.
    pub links: Vec<RoutedLink>,
    /// Each physical crossing once, in lexicographic order.
    pub crossings: Vec<Point>,
}

fn route_order(
    die: &Floorplan,
    links: &[WdmLink],
    pads: &[[Pad; 2]],
    order: impl Iterator<Item = usize>,
) -> Result<WdmRouting, String> {
    let mut board = search::Board::new(die);
    let mut paths = vec![Vec::new(); links.len()];
    let mut counts = vec![0; links.len()];
    for i in order {
        let path = board
            .find(pads[i])
            .map_err(|e| format!("{}: {e}", links[i].name))?;
        for &(other, p) in &path.hits {
            counts[other] += 1;
            counts[i] += 1;
            board.crossings.push(p);
        }
        board.add(i, &path.points);
        paths[i] = path.points;
    }
    let mut routed = Vec::new();
    for ((link, points), crossings) in links.iter().zip(paths).zip(counts) {
        let length = points
            .windows(2)
            .map(|p| search::distance(p[0], p[1]))
            .sum();
        let metrics = OpticalMetrics::extract(&die.rules, length, points.len() - 2, crossings)?;
        routed.push(RoutedLink {
            link: link.clone(),
            points,
            metrics,
        });
    }
    board.crossings.sort_unstable();
    let result = WdmRouting {
        links: routed,
        crossings: board.crossings,
    };
    check_wdm_drc(die, &result)?;
    Ok(result)
}

/// Route with loss-weighted Manhattan A*. Rip up and retry in reverse order
/// for competing nets, retaining the clean solution with lower aggregate loss.
/// A bounded heuristic search can return an error even on a routable die.
pub fn route_wdm(die: &Floorplan, links: &[WdmLink]) -> Result<WdmRouting, String> {
    check_placement(die)?;
    let pads = resolve(die, links.iter())?;
    let order = 0..links.len();
    let first = route_order(die, links, &pads, order.clone());
    if links.len() < 2
        || first
            .as_ref()
            .is_ok_and(|r| r.crossings.is_empty() && r.links.iter().all(|l| l.metrics.bends == 0))
    {
        return first;
    }
    let second = route_order(die, links, &pads, order.rev());
    let loss = |r: &WdmRouting| r.links.iter().map(|l| l.metrics.loss_db).sum::<f64>();
    match (first, second) {
        (Ok(a), Ok(b)) if loss(&b) < loss(&a) => Ok(b),
        (Ok(a), _) => Ok(a),
        (Err(_), b) => b,
    }
}
