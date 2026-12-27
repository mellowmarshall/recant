//! Check the ring refinement and emit the two evidence catalogs.

use recant_lawgen::spatial_l13_lower::verify_spatial_l13_lower;
use std::{env, fs, path::PathBuf};

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let dir = env::args_os()
        .nth(1)
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from("."));
    let report = verify_spatial_l13_lower()?;
    fs::create_dir_all(&dir)?;
    fs::write(dir.join("spatial_l13_lower.json"), report.json())?;
    fs::write(dir.join("spatial_l13_lower.md"), report.markdown())?;
    Ok(())
}
