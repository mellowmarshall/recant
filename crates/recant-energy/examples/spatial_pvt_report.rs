#![doc = "Write the Edition 2028 spatial PVT grid and yield reports."]

use recant_energy::spatial_pvt::{canonical_suite, render_json, render_markdown};
use std::{fs, path::PathBuf};

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let mut args = std::env::args_os().skip(1);
    let (Some(path), None) = (args.next(), args.next()) else {
        return Err("usage: spatial_pvt_report <output-directory>".into());
    };
    let report = canonical_suite()?;
    let dir = PathBuf::from(path);
    fs::create_dir_all(&dir)?;
    fs::write(dir.join("spatial_pvt.json"), render_json(&report)?)?;
    fs::write(dir.join("spatial_pvt.md"), render_markdown(&report)?)?;
    Ok(())
}
