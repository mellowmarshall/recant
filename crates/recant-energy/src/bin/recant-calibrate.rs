//! `recant-calibrate CRATE_DIR [--check | --headline | --scenarios]` (issues
//! #23, #40, #2061): write the stage-2 parameter sets of
//! `recant_energy::calibrate::PICKS` and `CORNER_SETS` under CRATE_DIR (crates/recant-energy)
//! from its measured tables (`data/*.tsv`, the EXCH-RAM bank slices of
//! `data/lal2_exch_hier.tsv` among them), the generated bank table
//! (`model/bank_eta.tsv`) and `params/assumed.params`. With `--check`, write
//! nothing and fail if a set is stale (scripts/generate/all.sh runs it so).
//! With `--headline`, write nothing and print the gate report's comparisons
//! (`recant_energy::headline`). With `--scenarios`, write nothing and print
//! the calibrated orbital and 3D-stack scenario report
//! (`recant_energy::scenario_report`).

use std::path::Path;
use std::process::ExitCode;

use recant_energy::calibrate::{CORNER_SETS, Corner, Inputs, PICKS, TYPICAL, set_name, stage2};
use recant_energy::measured::Table;

fn read(dir: &Path, file: &str) -> Result<String, String> {
    std::fs::read_to_string(dir.join(file)).map_err(|e| format!("{file}: {e}"))
}

fn table(dir: &Path, file: &str, first: &str) -> Result<Table, String> {
    Table::parse(&read(dir, file)?, first).map_err(|e| format!("{file}: {e}"))
}

fn run(dir: &Path, mode: Option<&str>) -> Result<bool, String> {
    let datapath = table(dir, "data/lal2_datapath.tsv", "unit")?;
    let baseline = table(dir, "data/baseline_a.tsv", "workload")?;
    let bank = table(dir, "model/bank_eta.tsv", "kind")?;
    let assumed = read(dir, "params/assumed.params")?;
    let exch = table(dir, "data/lal2_exch_hier.tsv", "point")?;
    let i = Inputs {
        datapath: &datapath,
        baseline: &baseline,
        bank: &bank,
        assumed: &assumed,
        exch: &exch,
    };
    if mode == Some("--headline") {
        print!("{}", recant_energy::headline::headline(&i)?);
        return Ok(true);
    }
    if mode == Some("--scenarios") {
        print!("{}", recant_energy::scenario_report::report(&i)?);
        return Ok(true);
    }
    let check = mode == Some("--check");
    let mut fresh = true;
    let mut sets: Vec<(f64, Corner, String, &str)> = PICKS
        .iter()
        .map(|&(hz, name, file)| (hz, TYPICAL, name.to_string(), file))
        .collect();
    for (hz, corner, file) in CORNER_SETS {
        let pick = PICKS
            .iter()
            .find(|p| p.0 == hz)
            .ok_or(format!("{file}: no pick at {hz} Hz"))?;
        sets.push((hz, corner, set_name(pick.1, corner), file));
    }
    for (hz, corner, name, file) in sets {
        let text = stage2(&i, hz, corner, &name)?;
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
    let (dir, mode) = match args.as_slice() {
        [d] => (d, None),
        [d, c] if c == "--check" || c == "--headline" || c == "--scenarios" => {
            (d, Some(c.as_str()))
        }
        _ => {
            eprintln!("usage: recant-calibrate CRATE_DIR [--check | --headline | --scenarios]");
            return ExitCode::from(2);
        }
    };
    match run(Path::new(dir), mode) {
        Ok(true) => ExitCode::SUCCESS,
        Ok(false) => ExitCode::FAILURE,
        Err(e) => {
            eprintln!("recant-calibrate: {e}");
            ExitCode::FAILURE
        }
    }
}
