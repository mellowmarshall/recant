//! `recant-bank SUITE.ll OUT.md [OUT.tsv]` (issue #18, slice 3): record the PISA-T
//! class traces of the suite kernels [`KERNELS`] lifted from `SUITE.ll` (the
//! suite crate's IR: `rustc --crate-type=lib --crate-name suite
//! --emit=llvm-ir` with `recant_lift::llvm::RUSTC_FLAGS` on
//! crates/recant-lift-suite/src/lib.rs), add the worst-case alternating
//! trace, run the power-clock bank over them (`recant_spice::bank_report`)
//! and write the report to `OUT.md`; with `OUT.tsv`, also its η rows
//! (`recant_spice::bank_eta_tsv`, an input of the calibrated energy
//! parameters of issue #23).

use recant_cli::args::{Engine, RunOpts};
use recant_cli::profile_trace::{LIFT_BUDGET, record};
use recant_emu::step::DEFAULT_STEPS;
use recant_spice::bank_report::{CYCLES, STEPS, measure};
use recant_spice::bank_report_md::markdown;
use recant_spice::bank_trace::{End, alternating};

/// The traced kernels and their arguments; the first is the main trace.
const KERNELS: [(&str, &[u32]); 3] = [
    ("suite::arith::gcd", &[12, 18]),
    ("suite::arith::isqrt", &[1_000_000]),
    ("suite::checksum::crc32c_byte", &[0, 97]),
];

fn fail(m: String) -> ! {
    eprintln!("recant-bank: {m}");
    std::process::exit(1);
}

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let (suite, out, tsv) = match args.as_slice() {
        [s, o] => (s, o, None),
        [s, o, t] => (s, o, Some(t)),
        _ => {
            eprintln!("usage: recant-bank SUITE.ll OUT.md [OUT.tsv]");
            std::process::exit(2);
        }
    };
    let mut traces: Vec<(String, Vec<&str>)> = Vec::new();
    let mut about =
        String::from("Traces (one PISA-T step per cycle, repeated to the run's length):");
    for (func, store) in KERNELS {
        let o = RunOpts {
            store: Some(store.to_vec()),
            backward: false,
            engine: Engine::Mir,
            fuel: recant_syntax::runs::DEFAULT_FUEL,
            budget: LIFT_BUDGET,
            steps: DEFAULT_STEPS,
        };
        let steps = record(suite, Some(func), &o)
            .unwrap_or_else(|e| fail(format!("the trace run of {func} failed: {e:?}")));
        let count = |c: &str| steps.iter().filter(|s| **s == c).count();
        about.push_str(&format!(
            " `{func}` lifted, arguments {store:?}: {} steps (forward {}, uncompute {}, memory {}, \
             control {}, park {}, burn {});",
            steps.len(),
            count("forward"),
            count("uncompute"),
            count("memory"),
            count("control"),
            count("park"),
            count("burn"),
        ));
        traces.push((func.to_string(), steps));
    }
    let alt = alternating(End::Hi);
    about.push_str(&format!(
        " and the synthetic worst case, {} and {} in turn (the class costs' extremes at the high \
         end). {CYCLES} cycles per run, {STEPS} time steps per cycle.",
        alt[0], alt[1]
    ));
    let alt_steps: Vec<&str> = alt.iter().map(String::as_str).collect();
    traces.push(("alternating".into(), alt_steps));
    let rows = measure(&traces, CYCLES, STEPS).unwrap_or_else(|e| fail(e));
    let names: Vec<String> = traces.iter().map(|t| t.0.clone()).collect();
    let text = markdown(&names, &about, &rows);
    std::fs::write(out, &text).unwrap_or_else(|e| fail(format!("{out}: {e}")));
    if let Some(t) = tsv {
        let rows = recant_spice::bank_eta_tsv::table(&names, &rows);
        std::fs::write(t, rows).unwrap_or_else(|e| fail(format!("{t}: {e}")));
    }
    print!("{text}");
}
