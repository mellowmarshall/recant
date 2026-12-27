#![doc = "Write verified Edition 2028 retiming results in JSON and Markdown."]

use std::path::PathBuf;

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let dir = PathBuf::from(
        std::env::args_os()
            .nth(1)
            .ok_or("expected output directory")?,
    );
    let report = recant_opt::spatial_retime::run_suite()?;
    std::fs::create_dir_all(&dir)?;
    std::fs::write(dir.join("spatial_retime.json"), report.to_json())?;
    std::fs::write(dir.join("spatial_retime.md"), report.to_markdown())?;
    Ok(())
}
