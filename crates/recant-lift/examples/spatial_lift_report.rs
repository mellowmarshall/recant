//! Verify the four streaming workloads and write their source and reports.

pub mod spatial;

use recant_lift::spatial::LiftReport;
use std::{env, fs, io, path::PathBuf};

fn main() -> io::Result<()> {
    let dir = PathBuf::from(env::args_os().nth(1).expect("expected output directory"));
    fs::create_dir_all(&dir)?;
    let mut rows = Vec::new();
    for case in spatial::cases() {
        let (row, lift, _) = case.run();
        fs::write(dir.join(format!("{}.rc", case.name)), lift.source())?;
        rows.push(row);
    }
    fs::write(dir.join("report.json"), LiftReport::json(&rows))?;
    fs::write(dir.join("report.md"), LiftReport::markdown(&rows))
}
