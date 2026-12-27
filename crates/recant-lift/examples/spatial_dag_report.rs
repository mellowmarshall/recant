#![doc = "Write the five verified Edition 2028 DAGs and their differential reports."]

use recant_lift::spatial_dag::run_suite;
use std::{env, fs, path::PathBuf};

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let dir = PathBuf::from(env::args_os().nth(1).ok_or("expected output directory")?);
    let report = run_suite()?;
    fs::create_dir_all(&dir)?;
    for (name, source) in report.sources() {
        fs::write(dir.join(format!("{name}.rc")), source)?;
    }
    fs::write(dir.join("spatial_dag.json"), report.json())?;
    fs::write(dir.join("spatial_dag.md"), report.markdown())?;
    Ok(())
}
