#![doc = "Checked, deterministic dashboards from live MIR and PISA-T spatial executions."]

pub mod emu;
pub mod mir;
mod topology;
mod trace;

use crate::VizError;
use crate::panel::limit;
use crate::spatial_dashboard::{LiveRun, SpatialDashboard};
pub use crate::spatial_timeline_svg::SpatialTimeline as KahnTimelineSpec;
use crate::spatial_timeline_svg::{
    MAX_TIMELINE_CHANNELS, MAX_TIMELINE_REGIONS, MAX_TIMELINE_STEPS,
};
pub use crate::spatial_topo_svg::SpatialTopology as SpatialTopologySpec;

pub use emu::{ClusterPolicy, LiveClusterDashboard, capture_emu_cluster};
pub use mir::capture_mir_spatial;

/// The checked inputs and rendered artifacts for one execution.
/// Numeric IDs retain their decimal spelling independently of declaration order.
#[derive(Debug, PartialEq)]
pub struct LiveSpatialCapture {
    /// Regions and links with [I] UNCALIBRATED MIR link estimates.
    pub topology: SpatialTopologySpec,
    /// One tick per completed instruction or channel operation. Time is the
    /// maximum local finish time observed so far, with a fresh clock origin
    /// at the start of the inverse. A send stall identifies a blocked source
    /// (send or unsend), a receive stall a blocked destination.
    pub timeline: KahnTimelineSpec,
    /// True only after the executor restored the complete initial state.
    pub restored: bool,
    /// Standalone region and channel diagram.
    pub topology_svg: String,
    /// Standalone Kahn timeline.
    pub timeline_svg: String,
    /// Self-contained HTML5 report with inert embedded telemetry.
    pub dashboard_html: String,
    /// RFC 8259 telemetry, including starting FIFO levels and verification status.
    pub summary_json: String,
}

fn bounds(regions: usize, channels: usize, ticks: usize) -> Result<(), VizError> {
    limit(regions, MAX_TIMELINE_REGIONS)?;
    limit(channels, MAX_TIMELINE_CHANNELS)?;
    limit(ticks, MAX_TIMELINE_STEPS)
}

fn render(
    topology: SpatialTopologySpec,
    timeline: KahnTimelineSpec,
    run: LiveRun<'_>,
) -> Result<LiveSpatialCapture, VizError> {
    let outcome = if run.restored {
        "The inverse restored the full initial state."
    } else if timeline.conservation.committed_tokens != 0 {
        "Forward only. COMMIT prevents reversal."
    } else {
        "Forward only. Restoration was not requested."
    };
    let source = if run.cluster.is_some() {
        "PISA-T cluster. The profile and flamegraph cover forward execution in relative cost units."
    } else {
        "Spatial MIR."
    };
    let dashboard = SpatialDashboard {
        note: format!(
            "{source} {}. {outcome} Each tick shows one instruction or FIFO operation. Stalls show blocked endpoints before issue. Time tracks the latest local finish. [I] UNCALIBRATED link estimates use the MIR model.",
            run.policy
        ),
        topology,
        timeline,
    };
    let output = dashboard.render_with(Some(&run))?;
    Ok(LiveSpatialCapture {
        topology: dashboard.topology,
        timeline: dashboard.timeline,
        restored: run.restored,
        topology_svg: output.topo_svg,
        timeline_svg: output.timeline_svg,
        dashboard_html: output.html,
        summary_json: output.json,
    })
}
