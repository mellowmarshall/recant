//! `recant-pex-r extract PEX OUT.tsv`: read the PEX resistors of the
//! calibration cells from the SRAM PEX netlist (`pex_SRAM.sp` in the tools
//! directory) into the committed TSV (run by hand when the PEX changes).
//!
//! `recant-pex-r TSV OUT.rules [--check]`: write the rule file's
//! resistance section from the TSV ([`recant_layout::rfit`]); with
//! `--check` write nothing and fail if OUT.rules differs.

use std::process::ExitCode;

use recant_layout::{calibrate, rfit};

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let check = args.iter().any(|a| a == "--check");
    let files: Vec<&str> = args
        .iter()
        .filter(|a| *a != "--check")
        .map(String::as_str)
        .collect();
    let run = || -> Result<bool, String> {
        let read = |p: &str| std::fs::read_to_string(p).map_err(|e| format!("{p}: {e}"));
        let (text, out) = match files[..] {
            ["extract", pex, out] => {
                let cells: Vec<&str> = calibrate::FIT_CELLS
                    .iter()
                    .chain(&calibrate::CHECK_CELLS)
                    .copied()
                    .collect();
                let text = read(pex)?;
                let (rs, skipped) = rfit::records(&text, &cells)?;
                let licence = rfit::licence(&text);
                (rfit::tsv(&rs, skipped, "pex_SRAM.sp", &licence), out)
            }
            [tsv, out] => (
                rfit::section(&rfit::parse(&read(tsv)?)?, rfit::SOURCE)?,
                out,
            ),
            _ => return Err("usage: recant-pex-r [extract PEX] TSV|OUT [--check]".into()),
        };
        if check {
            return Ok(std::fs::read_to_string(out).ok().as_deref() == Some(text.as_str()));
        }
        std::fs::write(out, text).map_err(|e| format!("{out}: {e}"))?;
        Ok(true)
    };
    match run() {
        Ok(true) => ExitCode::SUCCESS,
        Ok(false) => {
            eprintln!("stale: run scripts/generate/all.sh");
            ExitCode::FAILURE
        }
        Err(e) => {
            eprintln!("{e}");
            ExitCode::from(2)
        }
    }
}
