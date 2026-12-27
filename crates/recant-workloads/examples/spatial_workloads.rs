#![doc = "Run the spatial reference suite and write JSON and Markdown in an optional output directory."]

use recant_workloads::spatial_pipelines::verify;
use std::{env, fs, io, path::PathBuf};

fn main() -> io::Result<()> {
    let dir = env::args_os()
        .nth(1)
        .map_or_else(|| PathBuf::from("."), PathBuf::from);
    let report = verify().map_err(|e| io::Error::other(format!("{e:?}")))?;
    fs::create_dir_all(&dir)?;
    fs::write(dir.join("spatial_workloads.json"), report.render_json())?;
    fs::write(dir.join("spatial_workloads.md"), report.render_markdown())
}
