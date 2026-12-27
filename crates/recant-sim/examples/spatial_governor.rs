#![doc = "Write [I] UNCALIBRATED governor summaries to the supplied directory."]

use recant_sim::spatial_governor::report::canonical_report;
use std::{env, fs, path::PathBuf};

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let directory = env::args_os()
        .nth(1)
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from("."));
    let report = canonical_report()?;
    fs::create_dir_all(&directory)?;
    fs::write(directory.join("spatial_governor.json"), report.json)?;
    fs::write(directory.join("spatial_governor.md"), report.markdown)?;
    Ok(())
}
