#![doc = "Write verified spatial register allocation measurements to a directory."]

#[path = "spatial_alloc/cases.rs"]
mod cases;
#[path = "spatial_pisa/networks.rs"]
mod networks;

use recant_backend::spatial_alloc::report;
use std::fs;
use std::path::PathBuf;

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let directory = std::env::args_os()
        .nth(1)
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from("."));
    let rows = cases::sweep()?;
    fs::create_dir_all(&directory)?;
    fs::write(directory.join("spatial_alloc.json"), report::to_json(&rows))?;
    fs::write(
        directory.join("spatial_alloc.md"),
        report::to_markdown(&rows),
    )?;
    Ok(())
}
