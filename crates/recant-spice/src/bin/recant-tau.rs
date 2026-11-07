//! `recant-tau SUMMARY.tsv NETS.tsv CAPS.tsv OUT.rs [--check]`
//!
//! Writes `recant-sim`'s τ_stage and k_C values, read from the T-gate sweep
//! summary SUMMARY.tsv (written by `recant-tgate --tau`), the routed-net
//! summary NETS.tsv (written by `recant-baseline wires`, issue #17) and the
//! CMOS cell capacitance summary CAPS.tsv (written by `recant-s2lal
//! --cmos-caps`, issue #17), to OUT.rs (paths relative to the current
//! directory). With `--check` it writes nothing and fails if
//! OUT.rs differs from what it would write.

use std::process::ExitCode;

use recant_spice::pex_tg::REFERENCE_CELLS;
use recant_spice::tgate_tau;

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let check = args.iter().any(|a| a == "--check");
    let files: Vec<&String> = args.iter().filter(|a| *a != "--check").collect();
    let [summary, nets, caps, out] = files[..] else {
        eprintln!("usage: recant-tau SUMMARY.tsv NETS.tsv CAPS.tsv OUT.rs [--check]");
        return ExitCode::from(2);
    };
    // the S2LAL cells' TG size: the 1-fin reference cell
    let tg = REFERENCE_CELLS[0].0;
    let read = |p: &str| std::fs::read_to_string(p).map_err(|e| format!("{p}: {e}"));
    let text = match read(summary)
        .and_then(|s| Ok((s, read(nets)?, read(caps)?)))
        .and_then(|(s, n, c)| {
            let others = format!("{nets} and {caps}");
            tgate_tau::preset_source(&s, summary, tg, (&n, &c), &others)
        }) {
        Ok(t) => t,
        Err(e) => {
            eprintln!("{summary}: {e}");
            return ExitCode::from(2);
        }
    };
    if check {
        if std::fs::read_to_string(out).ok().as_deref() != Some(text.as_str()) {
            eprintln!("{out} is stale: run scripts/generate/all.sh");
            return ExitCode::FAILURE;
        }
    } else if let Err(e) = std::fs::write(out, text) {
        eprintln!("{out}: {e}");
        return ExitCode::from(2);
    }
    ExitCode::SUCCESS
}
