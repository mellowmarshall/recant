//! Write a new comparison pack. Add --ngspice to measure the three adder decks.

use recant_netlist::balanced_signoff::{BalancedSignoff, ComparisonFiles, balanced_signoff_pack};
use recant_netlist::balanced_spice::DEFAULT_TRANSIENT;
use recant_netlist::signoff::SignoffVerdict;
use recant_spice::{asap7, ngspice};
use std::fs;
use std::path::{Path, PathBuf};

fn write_pair(
    dir: &Path,
    report: &BalancedSignoff,
    files: &ComparisonFiles,
    measure: bool,
    energies: &mut String,
) -> Result<(), Box<dyn std::error::Error>> {
    let stem = dir.join(format!("{}_{:?}", report.name, report.target));
    fs::write(stem.with_extension("v"), &files.verilog)?;
    fs::write(stem.with_extension("cir"), &files.spice)?;
    if measure && report.name == "adder" {
        let tools = asap7::tools_dir();
        let log = ngspice::run(
            &tools.join("bin/ngspice"),
            &tools.join("prefix/usr/share/ngspice"),
            &files.spice,
        )?;
        energies.push_str(&report.rail_energy_markdown(&log)?);
    }
    Ok(())
}

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let mut args = std::env::args_os().skip(1);
    let path = args.next().ok_or("expected an output directory")?;
    let measure = match (args.next(), args.next()) {
        (None, None) => false,
        (Some(flag), None) if flag == "--ngspice" => true,
        _ => return Err("expected OUTPUT_DIRECTORY [--ngspice]".into()),
    };
    let dir = PathBuf::from(path);
    fs::create_dir(&dir)?;
    let mut written = Ok(());
    let mut energies = String::new();
    let pack = balanced_signoff_pack(DEFAULT_TRANSIENT, |report, files| {
        if written.is_ok() {
            written = write_pair(&dir, report, files, measure, &mut energies);
        }
    });
    written?;
    fs::write(dir.join("signoff.json"), pack.to_json())?;
    let mut markdown = pack.to_markdown();
    if !energies.is_empty() {
        markdown.push_str("\n## ngspice rail energy [I] UNCALIBRATED\n");
        markdown.push_str(&energies);
    }
    fs::write(dir.join("signoff.md"), markdown)?;
    if pack
        .comparisons
        .iter()
        .any(|r| r.verdict != SignoffVerdict::Pass)
    {
        return Err("comparison failed, see signoff.md".into());
    }
    Ok(())
}
