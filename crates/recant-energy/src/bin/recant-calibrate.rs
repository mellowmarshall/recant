//! `recant-calibrate CRATE_DIR [--check]` (issue #23): write the calibrated
//! parameter sets of `recant_energy::calibrate::PICKS` under CRATE_DIR
//! (crates/recant-energy) from its measured tables (`data/*.tsv`) and
//! `params/assumed.params`. With `--check`, write nothing and fail if a set
//! is stale. scripts/generate/all.sh runs it.

use std::path::Path;
use std::process::ExitCode;

use recant_energy::calibrate::{Inputs, PICKS, stage2};
use recant_energy::measured::Table;

fn read(dir: &Path, file: &str) -> Result<String, String> {
    std::fs::read_to_string(dir.join(file)).map_err(|e| format!("{file}: {e}"))
}

fn table(dir: &Path, file: &str, first: &str) -> Result<Table, String> {
    Table::parse(&read(dir, file)?, first).map_err(|e| format!("{file}: {e}"))
}

fn run(dir: &Path, check: bool) -> Result<bool, String> {
    let datapath = table(dir, "data/lal2_datapath.tsv", "unit")?;
    let baseline = table(dir, "data/baseline_a.tsv", "workload")?;
    let bank = table(dir, "data/bank_eta.tsv", "kind")?;
    let assumed = read(dir, "params/assumed.params")?;
    let i = Inputs {
        datapath: &datapath,
        baseline: &baseline,
        bank: &bank,
        assumed: &assumed,
    };
    let mut fresh = true;
    for (hz, name, file) in PICKS {
        let text = stage2(&i, hz, name)?;
        recant_energy::parse(&text).map_err(|e| format!("{file} as generated: {e}"))?;
        let path = dir.join(file);
        if check {
            if std::fs::read_to_string(&path).ok().as_deref() != Some(text.as_str()) {
                eprintln!("recant-calibrate: {} is stale", path.display());
                fresh = false;
            }
        } else {
            std::fs::write(&path, text).map_err(|e| format!("{file}: {e}"))?;
        }
    }
    Ok(fresh)
}

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let (dir, check) = match args.as_slice() {
        [d] => (d, false),
        [d, c] if c == "--check" => (d, true),
        _ => {
            eprintln!("usage: recant-calibrate CRATE_DIR [--check]");
            return ExitCode::from(2);
        }
    };
    match run(Path::new(dir), check) {
        Ok(true) => ExitCode::SUCCESS,
        Ok(false) => ExitCode::FAILURE,
        Err(e) => {
            eprintln!("recant-calibrate: {e}");
            ExitCode::FAILURE
        }
    }
}
