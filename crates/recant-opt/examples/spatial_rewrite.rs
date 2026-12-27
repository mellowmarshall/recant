#![doc = "Write verified spatial rewrite comparisons to the requested directory."]

use std::path::PathBuf;

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let dir = std::env::args_os()
        .nth(1)
        .map(PathBuf::from)
        .unwrap_or_else(|| std::env::temp_dir().join("scratch-opt-spatial-coalesce"));
    let report = recant_opt::spatial_rewrite::benchmarks::run_suite()?;
    std::fs::create_dir_all(&dir)?;
    std::fs::write(dir.join("spatial_rewrite.json"), report.to_json())?;
    std::fs::write(dir.join("spatial_rewrite.md"), report.to_markdown())?;
    Ok(())
}
