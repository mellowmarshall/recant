mod emu;
mod mir;
#[path = "../../../examples/spatial_live_dashboard/networks.rs"]
mod networks;

use super::verify::strict_live;
use recant_viz::spatial_timeline_svg::{RegionStepEvent, TimelineStep};

const HOSTILE: &str = r#"</template><script>alert(1)</script>a&b"c'd\Ω"#;

fn issued(step: &TimelineStep) -> &RegionStepEvent {
    let mut events = step.region_events.iter().filter(|ev| !ev.op.is_stall());
    let ev = events.next().unwrap();
    assert!(events.next().is_none());
    ev
}
