//! Write deterministic [I] UNCALIBRATED spatial thermal signoff reports.

use recant_engine::spatial_thermal::{report, run_suite};
use std::{env, fs, path::PathBuf};

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let dir = env::args_os()
        .nth(1)
        .map(PathBuf::from)
        .unwrap_or_else(|| env::temp_dir().join("scratch-engine-thermal-bridge"));
    let suite = run_suite()?;
    fs::create_dir_all(&dir)?;
    fs::write(
        dir.join("spatial_thermal_signoff.json"),
        report::to_json(&suite),
    )?;
    fs::write(
        dir.join("spatial_thermal_signoff.md"),
        report::to_markdown(&suite),
    )?;
    Ok(())
}
