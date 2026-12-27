#![doc = "Execute a pipeline, its commit variant, and two reversible diamonds. Pass an output directory for the two diamond reports."]

#[path = "spatial_live_dashboard/networks.rs"]
mod networks;

use recant_mir::spatial::{SchedulePolicy, SpatialProgram, SpatialState};
use recant_viz::spatial_live::{
    ClusterPolicy, LiveSpatialCapture, capture_emu_cluster, capture_mir_spatial,
};
use std::{env, error::Error, fs, path::PathBuf};

fn run(program: SpatialProgram) -> Result<LiveSpatialCapture, Box<dyn Error>> {
    let initial = SpatialState::zeroed(&program.topology)?;
    let capture = capture_mir_spatial(&program, &initial, SchedulePolicy::ClockDriven, true)?;
    let c = capture.timeline.conservation;
    println!(
        "MIR {} ticks, {} sends, {} unsends, {} commits, restored={}",
        capture.timeline.steps.len(),
        c.forward_tokens,
        c.reverse_tokens,
        c.committed_tokens,
        capture.restored
    );
    Ok(capture)
}

fn main() -> Result<(), Box<dyn Error>> {
    let dir = PathBuf::from(env::args_os().nth(1).unwrap_or_else(|| ".".into()));
    assert!(run(networks::pipeline(false))?.restored);
    let committed = run(networks::pipeline(true))?;
    assert!(!committed.restored);
    assert_eq!(committed.timeline.conservation.committed_tokens, 2);
    let mir = run(networks::diamond())?;
    let emu = capture_emu_cluster(&networks::cluster(), ClusterPolicy::ConsumerFirst, true)?;
    assert!(mir.restored && emu.capture.restored);
    println!(
        "PISA-T {} ticks, restored={}",
        emu.capture.timeline.steps.len(),
        emu.capture.restored
    );
    fs::create_dir_all(&dir)?;
    for (name, report) in [("mir_live", mir), ("emu_cluster", emu.capture)] {
        fs::write(
            dir.join(format!("{name}_dashboard.html")),
            report.dashboard_html,
        )?;
        fs::write(
            dir.join(format!("{name}_summary.json")),
            report.summary_json,
        )?;
    }
    Ok(())
}
