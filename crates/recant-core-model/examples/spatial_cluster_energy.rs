#![doc = "Write the Edition 2028 spatial cluster energy scorecard."]

use std::error::Error;
use std::fs;
use std::path::PathBuf;

use recant_core_model::spatial_cluster_energy::canonical_report;

fn main() -> Result<(), Box<dyn Error>> {
    let mut args = std::env::args_os().skip(1);
    let usage = "usage: spatial_cluster_energy <out_dir>";
    let dir = PathBuf::from(args.next().ok_or(usage)?);
    if args.next().is_some() {
        return Err(usage.into());
    }
    let report = canonical_report()?;
    fs::create_dir_all(&dir)?;
    fs::write(dir.join("spatial_cluster_energy.json"), report.to_json())?;
    fs::write(dir.join("spatial_cluster_energy.md"), report.to_markdown())?;
    Ok(())
}
