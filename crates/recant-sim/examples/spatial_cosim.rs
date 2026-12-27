#![doc = "Write [I] UNCALIBRATED spatial signoff tables to the supplied output directory."]

use recant_sim::spatial_cosim::report::canonical_report;
use std::{env, fs, path::PathBuf};

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let directory = env::args_os()
        .nth(1)
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from("."));
    let report = canonical_report()?;
    fs::create_dir_all(&directory)?;
    fs::write(directory.join("spatial_cosim.json"), report.json)?;
    fs::write(directory.join("spatial_cosim.md"), report.markdown)?;
    Ok(())
}
