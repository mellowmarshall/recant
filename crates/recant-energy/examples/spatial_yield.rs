#![doc = "Write both spatial yield reports into the directory supplied as the first argument."]

use recant_energy::spatial_yield::{
    YieldConfig, render_json, render_markdown, spatial_yield_suite,
};
use std::{fs, path::PathBuf};

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let mut args = std::env::args_os().skip(1);
    let dir = args
        .next()
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from("."));
    if args.next().is_some() {
        return Err("usage: spatial_yield [output-directory]".into());
    }
    let reports = spatial_yield_suite(YieldConfig::default())?;
    fs::create_dir_all(&dir)?;
    fs::write(dir.join("spatial_yield.json"), render_json(&reports)?)?;
    fs::write(dir.join("spatial_yield.md"), render_markdown(&reports)?)?;
    Ok(())
}
