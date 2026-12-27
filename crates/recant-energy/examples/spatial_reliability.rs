//! Write Edition 2028 [I] UNCALIBRATED spatial reliability reports.

use recant_energy::spatial_reliability::{aging::Mission, render_json, render_markdown, suite};
use std::{fs, path::PathBuf};

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let mut args = std::env::args_os().skip(1);
    let (Some(path), None) = (args.next(), args.next()) else {
        return Err("usage: spatial_reliability <output-directory>".into());
    };
    let dir = PathBuf::from(path);
    let report = suite(Mission::default(), 64)?;
    fs::create_dir_all(&dir)?;
    fs::write(dir.join("spatial_reliability.json"), render_json(&report)?)?;
    fs::write(
        dir.join("spatial_reliability.md"),
        render_markdown(&report)?,
    )?;
    Ok(())
}
