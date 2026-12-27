#![doc = "Check L13-Opt with Z3 and emit standalone evidence into the given directory."]

use recant_lawgen::spatial_l13_opt::verify_spatial_l13_opt;
use std::{env, fs, path::PathBuf};

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let dir = PathBuf::from(
        env::args_os()
            .nth(1)
            .ok_or("expected an output directory")?,
    );
    let report = verify_spatial_l13_opt()?;
    fs::create_dir_all(&dir)?;
    for (name, text) in report.artifacts() {
        fs::write(dir.join(name), text)?;
    }
    fs::write(dir.join("spatial_l13_opt.json"), report.json())?;
    fs::write(dir.join("spatial_l13_opt.md"), report.markdown())?;
    Ok(())
}
