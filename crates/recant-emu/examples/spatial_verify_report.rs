#![doc = "Run the spatial differential and fault matrix and write both reports to the supplied directory."]

#[path = "spatial_verify_report/cases.rs"]
mod cases;

use recant_emu::spatial_verify::run_suite;
use std::fs;
use std::path::PathBuf;

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let directory = std::env::args_os()
        .nth(1)
        .map(PathBuf::from)
        .ok_or("expected an output directory")?;
    let report = run_suite(cases::canonical())?;
    fs::create_dir_all(&directory)?;
    fs::write(directory.join("spatial_verify.json"), report.to_json())?;
    fs::write(directory.join("spatial_verify.md"), report.to_markdown())?;
    if !report.passed() {
        return Err("spatial verification failed".into());
    }
    Ok(())
}
