#![doc = "Run the live spatial translation proofs and write stable evidence to OUTPUT_DIR."]

#[path = "spatial_pisa_certs/report.rs"]
mod report;
#[path = "spatial_pisa_certs/suite.rs"]
mod suite;

use std::path::PathBuf;
use std::{env, fs};

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let dir = env::args_os()
        .nth(1)
        .map(PathBuf::from)
        .unwrap_or_else(|| env::temp_dir().join("scratch-smt-spatial-pisa"));
    let (data, md) = report::render(&suite::run()?);
    fs::create_dir_all(&dir)?;
    fs::write(dir.join("spatial_pisa_certs.json"), data)?;
    fs::write(dir.join("spatial_pisa_certs.md"), md)?;
    Ok(())
}
