#![doc = "Zero-dependency SVG renderer for Edition 2028 spatial region and channel topologies."]

mod layout;
mod render;

use std::collections::{BTreeMap, BTreeSet};

use crate::panel::{bounded_label, canon_zero, invalid, limit};
use crate::{ProvenanceTag, VizError};

/// Maximum number of regions permitted in one spatial topology graph.
pub const MAX_SPATIAL_REGIONS: usize = 64;
/// Maximum number of directed SPSC channels permitted in one topology graph.
pub const MAX_SPATIAL_CHANNELS: usize = 256;
/// Maximum byte length for region, channel, type, and title labels.
pub const MAX_SPATIAL_LABEL_LEN: usize = 128;
/// Maximum byte length for topology and dashboard notes.
pub const MAX_SPATIAL_NOTE_LEN: usize = 512;

/// Edition 2028 spatial execution architecture family assigned to a region.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum SpatialArch {
    /// Reversible PISA-T core island.
    Pisa,
    /// Two-level adiabatic logic island (`2lal`).
    Lal2,
    /// Split-level adiabatic logic island (`s2lal`).
    S2Lal,
    /// Rotary traveling-wave oscillator island (`rtwo`).
    Rtwo,
    /// Photonic interferometer island (`optical`).
    Optical,
    /// Native host or conventional CMOS island (`native`).
    Native,
}

impl SpatialArch {
    /// All six Edition 2028 spatial architecture variants in legend order.
    pub const ALL: [Self; 6] = [
        Self::Pisa,
        Self::Lal2,
        Self::S2Lal,
        Self::Rtwo,
        Self::Optical,
        Self::Native,
    ];

    /// Canonical lowercase key used in attributes and JSON telemetry.
    pub const fn key(self) -> &'static str {
        match self {
            Self::Pisa => "pisa",
            Self::Lal2 => "2lal",
            Self::S2Lal => "s2lal",
            Self::Rtwo => "rtwo",
            Self::Optical => "optical",
            Self::Native => "native",
        }
    }

    /// Short display label rendered on region cards and legends.
    pub const fn label(self) -> &'static str {
        match self {
            Self::Pisa => "PISA-T",
            Self::Lal2 => "2LAL",
            Self::S2Lal => "S2LAL",
            Self::Rtwo => "RTWO",
            Self::Optical => "Optical",
            Self::Native => "Native",
        }
    }

    /// Deterministic palette slot (`--s{slot}`) for this architecture family.
    pub const fn slot(self) -> usize {
        match self {
            Self::Pisa => 0,
            Self::Lal2 => 5,
            Self::S2Lal => 6,
            Self::Rtwo => 1,
            Self::Optical => 2,
            Self::Native => 3,
        }
    }
}

/// Physical interconnect fabric linking two spatial regions.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum SpatialLink {
    /// Synchronous on-die or interposer wire (`wire`).
    SyncWire,
    /// 3D vertical hybrid-bonded die-to-die pillar link (`hybrid_bond`).
    HybridBond,
    /// High-speed serialized chiplet link (`serdes`).
    SerDes,
    /// Wavelength-division multiplexed photonic link (`wdm`).
    OpticalWdm,
}

impl SpatialLink {
    /// All four interconnect fabrics in legend order.
    pub const ALL: [Self; 4] = [
        Self::SyncWire,
        Self::HybridBond,
        Self::SerDes,
        Self::OpticalWdm,
    ];

    /// Canonical fabric token used in SVG attributes, edge tags, and JSON.
    pub const fn key(self) -> &'static str {
        match self {
            Self::SyncWire => "wire",
            Self::HybridBond => "hybrid_bond",
            Self::SerDes => "serdes",
            Self::OpticalWdm => "wdm",
        }
    }

    /// Deterministic palette slot (`--s{slot}`) for this interconnect fabric.
    pub const fn slot(self) -> usize {
        match self {
            Self::SyncWire => 0,
            Self::HybridBond => 5,
            Self::SerDes => 1,
            Self::OpticalWdm => 2,
        }
    }
}

/// One spatial execution region island in an Edition 2028 topology.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SpatialRegionNode {
    /// Unique stable identifier referenced by channels and timelines.
    pub id: String,
    /// Unique human-readable region name displayed on the card.
    pub name: String,
    /// Hardware architecture family of this island.
    pub arch: SpatialArch,
    /// Clock period in picoseconds (must be strictly positive).
    pub clock_ps: u64,
    /// Local register or scratchpad words owned by this region.
    pub local_words: u64,
}

/// One directed bounded SPSC `Stream<T, N>` channel connecting two regions.
#[derive(Clone, Debug, PartialEq)]
pub struct SpatialChannelEdge {
    /// Unique stable channel identifier.
    pub id: String,
    /// Unique human-readable channel name.
    pub name: String,
    /// Source region identifier.
    pub src: String,
    /// Destination region identifier (must differ from `src`).
    pub dst: String,
    /// Element type `T` carried in `Stream<T, N>`.
    pub elem_type: String,
    /// Bounded FIFO depth `N` (must be strictly positive).
    pub capacity: u32,
    /// Interconnect fabric carrying this channel.
    pub link: SpatialLink,
    /// Number of electrical-optical-electrical conversions on this link.
    pub eoe_conversions: u32,
    /// Energy per transferred word in picojoules (finite, non-negative).
    pub pj_per_word: f64,
    /// Whether this channel terminates at an explicit `COMMIT` horizon sink.
    pub has_commit_horizon: bool,
}

/// Complete specification for a spatial region and channel topology SVG.
#[derive(Clone, Debug, PartialEq)]
pub struct SpatialTopology {
    /// Graph title rendered in the SVG header.
    pub title: String,
    /// Modeling note rendered under the title.
    pub note: String,
    /// Calibration provenance classification.
    pub provenance: ProvenanceTag,
    /// Spatial region nodes in any order.
    pub regions: Vec<SpatialRegionNode>,
    /// Directed bounded SPSC channels in any order.
    pub channels: Vec<SpatialChannelEdge>,
}

#[derive(Clone, Debug)]
pub(crate) struct CanonicalTopology {
    pub(crate) title: String,
    pub(crate) note: String,
    pub(crate) provenance: ProvenanceTag,
    pub(crate) regions: Vec<SpatialRegionNode>,
    pub(crate) channels: Vec<SpatialChannelEdge>,
    pub(crate) layers: BTreeMap<String, usize>,
}

impl SpatialTopology {
    pub(crate) fn canonical(&self) -> Result<CanonicalTopology, VizError> {
        bounded_label(&self.title, "topology title", MAX_SPATIAL_LABEL_LEN)?;
        bounded_label(&self.note, "topology note", MAX_SPATIAL_NOTE_LEN)?;
        if self.regions.is_empty() {
            return Err(VizError::EmptySeries("regions"));
        }
        limit(self.regions.len(), MAX_SPATIAL_REGIONS)?;
        limit(self.channels.len(), MAX_SPATIAL_CHANNELS)?;

        let mut region_ids = BTreeSet::new();
        let mut region_names = BTreeSet::new();
        for r in &self.regions {
            bounded_label(&r.id, "region.id", MAX_SPATIAL_LABEL_LEN)?;
            bounded_label(&r.name, "region.name", MAX_SPATIAL_LABEL_LEN)?;
            if r.clock_ps == 0 {
                return Err(invalid("region.clock_ps", "must be greater than zero"));
            }
            if !region_ids.insert(r.id.clone()) {
                return Err(invalid("region.id", "duplicate region identifier"));
            }
            if !region_names.insert(r.name.clone()) {
                return Err(invalid("region.name", "duplicate region name"));
            }
        }

        let mut chan_ids = BTreeSet::new();
        let mut chan_names = BTreeSet::new();
        let mut channels = Vec::with_capacity(self.channels.len());
        let mut in_deg: BTreeMap<&str, usize> =
            self.regions.iter().map(|r| (r.id.as_str(), 0)).collect();
        let mut adj: BTreeMap<&str, Vec<&str>> = BTreeMap::new();

        for c in &self.channels {
            bounded_label(&c.id, "channel.id", MAX_SPATIAL_LABEL_LEN)?;
            bounded_label(&c.name, "channel.name", MAX_SPATIAL_LABEL_LEN)?;
            bounded_label(&c.elem_type, "channel.elem_type", MAX_SPATIAL_LABEL_LEN)?;
            if !chan_ids.insert(c.id.clone()) {
                return Err(invalid("channel.id", "duplicate channel identifier"));
            }
            if !chan_names.insert(c.name.clone()) {
                return Err(invalid("channel.name", "duplicate channel name"));
            }
            if !region_ids.contains(&c.src) {
                return Err(invalid("channel.src", "unknown source region"));
            }
            if !region_ids.contains(&c.dst) {
                return Err(invalid("channel.dst", "unknown destination region"));
            }
            if c.src == c.dst {
                return Err(invalid("channel", "self-loop channel is forbidden"));
            }
            if c.capacity == 0 {
                return Err(invalid("channel.capacity", "must be greater than zero"));
            }
            if !c.pj_per_word.is_finite() || c.pj_per_word < 0.0 {
                return Err(invalid(
                    "channel.pj_per_word",
                    "must be finite and non-negative",
                ));
            }
            let mut clean_c = c.clone();
            clean_c.pj_per_word = canon_zero(clean_c.pj_per_word);
            channels.push(clean_c);
            *in_deg.get_mut(c.dst.as_str()).expect("validated dst") += 1;
            adj.entry(c.src.as_str()).or_default().push(c.dst.as_str());
        }
        for neighbors in adj.values_mut() {
            neighbors.sort_unstable();
        }

        let mut layers: BTreeMap<String, usize> = BTreeMap::new();
        let mut ready: BTreeSet<&str> = in_deg
            .iter()
            .filter_map(|(&id, &deg)| (deg == 0).then_some(id))
            .collect();
        let mut visited = BTreeSet::new();
        while let Some(u) = ready.pop_first() {
            visited.insert(u);
            let lu = *layers.entry(u.to_string()).or_insert(0);
            if let Some(nexts) = adj.get(u) {
                for &v in nexts {
                    let entry = layers.entry(v.to_string()).or_insert(0);
                    *entry = (*entry).max(lu + 1);
                    let deg = in_deg.get_mut(v).expect("validated node");
                    *deg = deg.saturating_sub(1);
                    if *deg == 0 {
                        ready.insert(v);
                    }
                }
            }
        }
        let fallback_layer =
            layers.values().copied().max().unwrap_or(0) + usize::from(!visited.is_empty());
        for id in &region_ids {
            if !visited.contains(id.as_str()) {
                layers.entry(id.clone()).or_insert(fallback_layer);
            }
        }

        let mut regions = self.regions.clone();
        regions.sort_by(|a, b| layers[&a.id].cmp(&layers[&b.id]).then(a.id.cmp(&b.id)));
        channels.sort_by(|a, b| {
            layers[&a.src]
                .cmp(&layers[&b.src])
                .then(layers[&a.dst].cmp(&layers[&b.dst]))
                .then(a.src.cmp(&b.src))
                .then(a.dst.cmp(&b.dst))
                .then(a.id.cmp(&b.id))
        });

        Ok(CanonicalTopology {
            title: self.title.clone(),
            note: self.note.clone(),
            provenance: self.provenance,
            regions,
            channels,
            layers,
        })
    }
}

pub(crate) fn draw(topo: &CanonicalTopology) -> String {
    render::draw(topo)
}

/// Validate and render a deterministic zero-dependency SVG topology graph for
/// Edition 2028 spatial regions and bounded SPSC channels.
pub fn render_spatial_topo_svg(topology: &SpatialTopology) -> Result<String, VizError> {
    Ok(draw(&topology.canonical()?))
}
