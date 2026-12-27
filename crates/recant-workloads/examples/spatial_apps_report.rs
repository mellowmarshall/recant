#![doc = "Verify the Edition 2028 applications and write their reports to the supplied directory."]

use recant_workloads::spatial_apps::verify;
use std::{env, fs, io, path::PathBuf};

fn main() -> io::Result<()> {
    let dir = env::args_os().nth(1).map(PathBuf::from).ok_or_else(|| {
        io::Error::new(io::ErrorKind::InvalidInput, "expected an output directory")
    })?;
    let report = verify().map_err(|e| io::Error::other(format!("{e:?}")))?;
    fs::create_dir_all(&dir)?;
    fs::write(dir.join("spatial_apps.json"), report.render_json())?;
    fs::write(dir.join("spatial_apps.md"), report.render_markdown())
}
