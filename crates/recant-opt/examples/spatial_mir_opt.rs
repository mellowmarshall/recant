#![doc = "Write the checked spatial MIR suite as JSON and Markdown to an output directory."]

use std::path::PathBuf;

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let dir = std::env::args_os()
        .nth(1)
        .map(PathBuf::from)
        .unwrap_or_else(|| std::env::temp_dir().join("scratch-opt-spatial-mir"));
    let report = recant_opt::spatial_mir_opt::suite::run_suite()?;
    std::fs::create_dir_all(&dir)?;
    std::fs::write(dir.join("spatial_mir_opt.json"), report.to_json())?;
    std::fs::write(dir.join("spatial_mir_opt.md"), report.to_markdown())?;
    Ok(())
}
