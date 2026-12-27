#![doc = "Zero-dependency SVG renderer for Kahn-reversible token-flow and bounded FIFO timelines."]

mod render;

use std::collections::{BTreeMap, BTreeSet};

use crate::panel::{bounded_label, canon_zero, invalid, limit};
use crate::spatial_topo_svg::{
    MAX_SPATIAL_LABEL_LEN, MAX_SPATIAL_NOTE_LEN, SpatialArch, SpatialLink,
};
use crate::{ProvenanceTag, VizError};

/// Maximum number of region swimlane rows permitted in one timeline.
pub const MAX_TIMELINE_REGIONS: usize = 64;
/// Maximum number of bounded FIFO occupancy tracks permitted in one timeline.
pub const MAX_TIMELINE_CHANNELS: usize = 128;
/// Maximum number of synchronized ticks permitted in one timeline.
pub const MAX_TIMELINE_STEPS: usize = 4096;

/// Execution direction of a synchronized Kahn-reversible step.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum FlowDirection {
    /// Forward computation (`send`, `recv`, `commit`).
    Forward,
    /// Reverse uncomputation (`unrecv`, `unsend`).
    Reverse,
}

impl FlowDirection {
    /// Canonical lowercase attribute token.
    pub const fn key(self) -> &'static str {
        match self {
            Self::Forward => "forward",
            Self::Reverse => "reverse",
        }
    }
}

/// Per-region spatial operation recorded at one timeline tick.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum RegionOp {
    /// No spatial token activity during this tick.
    Idle,
    /// Local reversible compute step.
    Compute,
    /// Forward bounded channel `send`.
    Send,
    /// Forward bounded channel `recv`.
    Recv,
    /// Forward irreversible `commit` horizon release.
    Commit,
    /// Reverse channel `unrecv` step.
    Unrecv,
    /// Reverse channel `unsend` step.
    Unsend,
    /// Backpressure stall while sending to a full FIFO.
    SendStall,
    /// Backpressure stall while receiving from an empty FIFO.
    RecvStall,
}

impl RegionOp {
    /// Canonical lowercase operation token.
    pub const fn key(self) -> &'static str {
        match self {
            Self::Idle => "idle",
            Self::Compute => "compute",
            Self::Send => "send",
            Self::Recv => "recv",
            Self::Commit => "commit",
            Self::Unrecv => "unrecv",
            Self::Unsend => "unsend",
            Self::SendStall => "send_stall",
            Self::RecvStall => "recv_stall",
        }
    }

    /// Compact tile label displayed inside execution cells.
    pub const fn short_tag(self) -> &'static str {
        match self {
            Self::Idle => "·",
            Self::Compute => "op",
            Self::Send => "S",
            Self::Recv => "R",
            Self::Commit => "C",
            Self::Unrecv => "uR",
            Self::Unsend => "uS",
            Self::SendStall => "!S",
            Self::RecvStall => "!R",
        }
    }

    /// Exact numeric operation code carried in `data-source`.
    pub const fn code(self) -> u8 {
        match self {
            Self::Idle => 0,
            Self::Compute => 1,
            Self::Send => 2,
            Self::Recv => 3,
            Self::Commit => 4,
            Self::Unrecv => 5,
            Self::Unsend => 6,
            Self::SendStall => 7,
            Self::RecvStall => 8,
        }
    }

    /// True when this operation represents a backpressure stall.
    pub const fn is_stall(self) -> bool {
        matches!(self, Self::SendStall | Self::RecvStall)
    }

    /// True when `self` is valid during `direction`.
    pub const fn valid_for(self, direction: FlowDirection) -> bool {
        match direction {
            FlowDirection::Forward => !matches!(self, Self::Unrecv | Self::Unsend),
            FlowDirection::Reverse => !matches!(self, Self::Send | Self::Recv | Self::Commit),
        }
    }

    pub(super) const fn fill(self) -> &'static str {
        match self {
            Self::Idle => "var(--q0)",
            Self::Compute => "var(--q2)",
            Self::Send => "var(--s0)",
            Self::Recv => "var(--s2)",
            Self::Commit => "var(--s3)",
            Self::Unrecv => "var(--s6)",
            Self::Unsend => "var(--s4)",
            Self::SendStall => "var(--s1)",
            Self::RecvStall => "var(--s7)",
        }
    }
}

/// Region swimlane declaration for a spatial timeline.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TimelineRegion {
    /// Unique stable region identifier.
    pub id: String,
    /// Unique human-readable region name.
    pub name: String,
    /// Region architecture family.
    pub arch: SpatialArch,
}

/// Bounded channel track declaration for a spatial timeline.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TimelineChannel {
    /// Unique stable channel identifier.
    pub id: String,
    /// Unique human-readable channel name.
    pub name: String,
    /// Source region identifier.
    pub src: String,
    /// Destination region identifier.
    pub dst: String,
    /// Bounded FIFO capacity `N` (must be strictly positive).
    pub capacity: u32,
    /// Interconnect fabric carrying this channel.
    pub link: SpatialLink,
}

/// One region's execution event at a synchronized tick.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RegionStepEvent {
    /// Target region identifier.
    pub region_id: String,
    /// Operation executed at this tick.
    pub op: RegionOp,
    /// Optional channel identifier associated with the operation.
    pub channel_id: Option<String>,
}

/// Bounded FIFO occupancy observation for one channel at one tick.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ChannelOccupancy {
    /// Target channel identifier.
    pub channel_id: String,
    /// Token count stored in the FIFO (`0..=capacity`).
    pub occupancy: u32,
    /// True when this channel is backpressure-stalled on this tick.
    pub stalled: bool,
}

/// One synchronized forward or reverse execution tick across regions and channels.
#[derive(Clone, Debug, PartialEq)]
pub struct TimelineStep {
    /// Strictly increasing discrete tick index.
    pub tick: u64,
    /// Elapsed time in picoseconds (finite, non-negative, non-decreasing).
    pub time_ps: f64,
    /// Execution direction of this tick.
    pub direction: FlowDirection,
    /// Per-region events recorded on this tick.
    pub region_events: Vec<RegionStepEvent>,
    /// Per-channel FIFO occupancy samples recorded on this tick.
    pub channel_occupancies: Vec<ChannelOccupancy>,
}

/// Zero-residual and bit-conservation check result for a timeline run.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ConservationCheck {
    /// Total tokens pushed forward across channels.
    pub forward_tokens: u64,
    /// Total tokens uncomputed in reverse across channels.
    pub reverse_tokens: u64,
    /// Total tokens released across explicit `commit` horizons.
    pub committed_tokens: u64,
    /// Live residual words remaining after uncomputation (`0` for zero-residual).
    pub residual_words: u64,
    /// Residual energy discrepancy in picojoules (finite, non-negative).
    pub residual_pj: f64,
    /// True when exact bit conservation held across forward and reverse execution.
    pub bit_conserved: bool,
}

impl ConservationCheck {
    /// True iff zero residual words, zero residual energy, and exact bit conservation hold.
    pub fn is_zero_residual(&self) -> bool {
        self.residual_words == 0
            && self.residual_pj == 0.0
            && self.bit_conserved
            && self.reverse_tokens.checked_add(self.committed_tokens) == Some(self.forward_tokens)
    }
}

/// Complete specification for a Kahn-reversible token-flow and FIFO timeline SVG.
#[derive(Clone, Debug, PartialEq)]
pub struct SpatialTimeline {
    /// Timeline title rendered in the SVG header.
    pub title: String,
    /// Subtitle or context note rendered under the title.
    pub note: String,
    /// Calibration provenance classification.
    pub provenance: ProvenanceTag,
    /// Region swimlanes in display order.
    pub regions: Vec<TimelineRegion>,
    /// Bounded FIFO channel tracks in display order.
    pub channels: Vec<TimelineChannel>,
    /// Strictly increasing synchronized timeline ticks.
    pub steps: Vec<TimelineStep>,
    /// Zero-residual and bit-conservation verification summary.
    pub conservation: ConservationCheck,
}

impl SpatialTimeline {
    pub(crate) fn canonical(&self) -> Result<Self, VizError> {
        bounded_label(&self.title, "timeline title", MAX_SPATIAL_LABEL_LEN)?;
        bounded_label(&self.note, "timeline note", MAX_SPATIAL_NOTE_LEN)?;
        if self.regions.is_empty() {
            return Err(VizError::EmptySeries("regions"));
        }
        if self.channels.is_empty() {
            return Err(VizError::EmptySeries("channels"));
        }
        if self.steps.is_empty() {
            return Err(VizError::EmptySeries("steps"));
        }
        limit(self.regions.len(), MAX_TIMELINE_REGIONS)?;
        limit(self.channels.len(), MAX_TIMELINE_CHANNELS)?;
        limit(self.steps.len(), MAX_TIMELINE_STEPS)?;

        let mut region_index = BTreeMap::new();
        let mut region_names = BTreeSet::new();
        for (i, r) in self.regions.iter().enumerate() {
            bounded_label(&r.id, "region.id", MAX_SPATIAL_LABEL_LEN)?;
            bounded_label(&r.name, "region.name", MAX_SPATIAL_LABEL_LEN)?;
            if region_index.insert(r.id.as_str(), i).is_some() {
                return Err(invalid("region.id", "duplicate region identifier"));
            }
            if !region_names.insert(r.name.as_str()) {
                return Err(invalid("region.name", "duplicate region name"));
            }
        }

        let mut chan_index = BTreeMap::new();
        let mut chan_names = BTreeSet::new();
        for (i, c) in self.channels.iter().enumerate() {
            bounded_label(&c.id, "channel.id", MAX_SPATIAL_LABEL_LEN)?;
            bounded_label(&c.name, "channel.name", MAX_SPATIAL_LABEL_LEN)?;
            if chan_index.insert(c.id.as_str(), i).is_some() {
                return Err(invalid("channel.id", "duplicate channel identifier"));
            }
            if !chan_names.insert(c.name.as_str()) {
                return Err(invalid("channel.name", "duplicate channel name"));
            }
            if !region_index.contains_key(c.src.as_str()) {
                return Err(invalid("channel.src", "unknown source region"));
            }
            if !region_index.contains_key(c.dst.as_str()) {
                return Err(invalid("channel.dst", "unknown destination region"));
            }
            if c.src == c.dst {
                return Err(invalid("channel", "self-loop channel is forbidden"));
            }
            if c.capacity == 0 {
                return Err(invalid("channel.capacity", "must be greater than zero"));
            }
        }

        if !self.conservation.residual_pj.is_finite() || self.conservation.residual_pj < 0.0 {
            return Err(invalid(
                "conservation.residual_pj",
                "must be finite and non-negative",
            ));
        }

        let mut out = self.clone();
        out.conservation.residual_pj = canon_zero(out.conservation.residual_pj);
        let mut prev_tick: Option<u64> = None;
        let mut prev_time = 0.0;
        for step in &mut out.steps {
            if let Some(prev) = prev_tick
                && step.tick <= prev
            {
                return Err(invalid(
                    "step.tick",
                    "ticks must be strictly increasing without duplicates",
                ));
            }
            prev_tick = Some(step.tick);
            if !step.time_ps.is_finite() || step.time_ps < 0.0 {
                return Err(invalid("step.time_ps", "must be finite and non-negative"));
            }
            step.time_ps = canon_zero(step.time_ps);
            if step.time_ps < prev_time {
                return Err(invalid(
                    "step.time_ps",
                    "elapsed time must be monotonically non-decreasing",
                ));
            }
            prev_time = step.time_ps;

            let mut seen_r = BTreeSet::new();
            for ev in &step.region_events {
                if !region_index.contains_key(ev.region_id.as_str()) {
                    return Err(invalid("region_event.region_id", "unknown region"));
                }
                if !seen_r.insert(ev.region_id.as_str()) {
                    return Err(invalid(
                        "region_event.region_id",
                        "duplicate region event in step",
                    ));
                }
                if !ev.op.valid_for(step.direction) {
                    return Err(invalid(
                        "region_event.op",
                        "operation does not match step direction",
                    ));
                }
                if let Some(cid) = &ev.channel_id {
                    let Some(&idx) = chan_index.get(cid.as_str()) else {
                        return Err(invalid("region_event.channel_id", "unknown channel"));
                    };
                    let channel = &self.channels[idx];
                    let owns_endpoint = match ev.op {
                        RegionOp::Send | RegionOp::SendStall | RegionOp::Unsend => {
                            ev.region_id == channel.src
                        }
                        RegionOp::Recv
                        | RegionOp::RecvStall
                        | RegionOp::Unrecv
                        | RegionOp::Commit => ev.region_id == channel.dst,
                        RegionOp::Idle | RegionOp::Compute => false,
                    };
                    if !owns_endpoint {
                        return Err(invalid(
                            "region_event.channel_id",
                            "region does not own the channel endpoint for this operation",
                        ));
                    }
                }
            }
            step.region_events
                .sort_by_key(|ev| region_index[ev.region_id.as_str()]);

            let mut seen_c = BTreeSet::new();
            for occ in &step.channel_occupancies {
                let Some(&c_idx) = chan_index.get(occ.channel_id.as_str()) else {
                    return Err(invalid("channel_occupancy.channel_id", "unknown channel"));
                };
                if !seen_c.insert(occ.channel_id.as_str()) {
                    return Err(invalid(
                        "channel_occupancy.channel_id",
                        "duplicate channel occupancy in step",
                    ));
                }
                if occ.occupancy > self.channels[c_idx].capacity {
                    return Err(invalid(
                        "channel_occupancy.occupancy",
                        "occupancy exceeds bounded FIFO capacity",
                    ));
                }
            }
            step.channel_occupancies
                .sort_by_key(|occ| chan_index[occ.channel_id.as_str()]);
        }
        Ok(out)
    }
}

pub(crate) fn draw(tl: &SpatialTimeline) -> String {
    render::draw(tl)
}

/// Validate and render a deterministic zero-dependency SVG showing synchronized
/// forward/reverse region execution tracks and bounded FIFO occupancy curves.
pub fn render_spatial_timeline_svg(timeline: &SpatialTimeline) -> Result<String, VizError> {
    Ok(draw(&timeline.canonical()?))
}
