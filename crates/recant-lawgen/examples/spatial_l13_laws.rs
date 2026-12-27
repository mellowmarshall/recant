#![doc = "Run Z3 and write both Law L13 catalogs to the selected directory (default current directory)."]

use recant_lawgen::spatial_l13_laws::verify_spatial_l13_laws;
use std::{env, fs, path::PathBuf};

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let directory = env::args_os()
        .nth(1)
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from("."));
    let report = verify_spatial_l13_laws()?;
    fs::create_dir_all(&directory)?;
    fs::write(directory.join("spatial_l13_laws.json"), report.json())?;
    fs::write(directory.join("spatial_l13_laws.md"), report.markdown())?;
    Ok(())
}
