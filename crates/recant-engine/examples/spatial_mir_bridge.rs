#![doc = "Run the differential MIR and ONNX suite and write both deterministic reports."]

use recant_engine::spatial_bridge::{cases::canonical_suite, report};
use std::{env, fs, path::PathBuf};

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let dir = env::args_os()
        .nth(1)
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from("/tmp/scratch-engine-mir-bridge"));
    let cases = canonical_suite()?;
    fs::create_dir_all(&dir)?;
    fs::write(dir.join("spatial_mir_bridge.json"), report::to_json(&cases))?;
    fs::write(
        dir.join("spatial_mir_bridge.md"),
        report::to_markdown(&cases),
    )?;
    Ok(())
}
