#![doc = "Compare baseline and optimized spatial PISA-T images under all four MIR policies."]

#[path = "spatial_pisa_opt/cases.rs"]
mod cases;
#[path = "spatial_pisa/networks.rs"]
mod networks;

use recant_backend::spatial_opt::{report, verify};
use recant_mir::spatial::SchedulePolicy;
use std::fs;
use std::path::PathBuf;

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let directory = std::env::args_os()
        .nth(1)
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from("."));
    let mut rows = Vec::new();
    for case in cases::suite() {
        for policy in SchedulePolicy::ALL {
            rows.push(verify(&case.name, &case.program, &case.initial, policy)?);
        }
    }
    fs::create_dir_all(&directory)?;
    fs::write(
        directory.join("spatial_pisa_opt.json"),
        report::to_json(&rows),
    )?;
    fs::write(
        directory.join("spatial_pisa_opt.md"),
        report::to_markdown(&rows),
    )?;
    Ok(())
}
