//! `recant-bank` (issue #18, slice 3): take the PISA-T class traces of
//! the suite kernels [`KERNELS`] (recorded live, or frozen for `--tsv`),
//! add the worst-case alternating trace, and run the power-clock bank over
//! them (`recant_spice::bank_report`).
//!
//! - `recant-bank SUITE.ll OUT.md [OUT.tsv]`: the kernels lifted from
//!   `SUITE.ll` (the suite crate's IR: `rustc --crate-type=lib --crate-name
//!   suite --emit=llvm-ir` with `recant_lift::llvm::RUSTC_FLAGS` and
//!   `--target recant_lift::llvm::RUSTC_TARGET` on
//!   crates/recant-lift-suite/src/lib.rs); write the report to `OUT.md`
//!   and, with `OUT.tsv`, also its η rows (`recant_spice::bank_eta_tsv`).
//! - `recant-bank --tsv OUT.tsv [--check]`: read the frozen calibration
//!   traces of the same kernels (`recant_spice::bank_traces`, issue #798:
//!   crates/recant-spice/tests/data/bank_traces.tsv, each file checked
//!   against its SHA-256 and step count), not a live recording, and write
//!   only the η rows to `OUT.tsv` (crates/recant-energy/model/bank_eta.tsv,
//!   an input of the stage-2 energy parameters of issue #23). With
//!   `--check`, write nothing and fail if `OUT.tsv` is stale.
//!   scripts/generate/all.sh runs it so.

use recant_cli::args::{Engine, RunOpts};
use recant_cli::profile_trace::{LIFT_BUDGET, record};
use recant_emu::step::DEFAULT_STEPS;
use recant_spice::bank_eta_tsv::table;
use recant_spice::bank_report::{CYCLES, Row, STEPS, measure, measure_tsv};
use recant_spice::bank_report_md::markdown;
use recant_spice::bank_trace::{End, alternating};
use recant_spice::bank_traces;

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

/// The kernels' traces recorded live from the suite's IR in the file
/// `suite`, and the report's trace paragraph.
fn live(suite: &str) -> (Vec<(String, Vec<&'static str>)>, String) {
    let mut traces = Vec::new();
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
    (traces, about)
}

/// The bank's rows over the kernels' `traces` and the synthetic worst case:
/// the traces' names, the report's trace paragraph (`about` continued) and
/// the rows. When `tsv_only` is true, skips cases [`table`] discards
/// (ballast brackets and unballasted runs).
fn run(
    kernels: Vec<(String, Vec<&'static str>)>,
    mut about: String,
    tsv_only: bool,
) -> (Vec<String>, String, Vec<Row>) {
    let alt = alternating(End::Hi);
    let mut traces: Vec<(String, Vec<&str>)> = kernels;
    about.push_str(&format!(
        " and the synthetic worst case, {} and {} in turn (the class costs' extremes at the high \
         end). {CYCLES} cycles per run, {STEPS} time steps per cycle.",
        alt[0], alt[1]
    ));
    let alt_steps: Vec<&str> = alt.iter().map(String::as_str).collect();
    traces.push(("alternating".into(), alt_steps));
    let rows = if tsv_only {
        measure_tsv(&traces, CYCLES, STEPS)
    } else {
        measure(&traces, CYCLES, STEPS)
    }
    .unwrap_or_else(|e| fail(e));
    let names: Vec<String> = traces.iter().map(|t| t.0.clone()).collect();
    (names, about, rows)
}

/// `--tsv OUT [--check]`: the η table from the frozen traces.
fn generate(out: &str, check: bool) {
    let frozen = bank_traces::load(recant_smt::sha256::hex).unwrap_or_else(|e| fail(e));
    let rows = bank_traces::parse(bank_traces::MANIFEST).unwrap_or_else(|e| fail(e));
    let listed: Vec<(&str, &[u32])> = rows.iter().map(|r| (&*r.kernel, &*r.args)).collect();
    if listed != KERNELS {
        fail(format!("the frozen traces are {listed:?}, not {KERNELS:?}"));
    }
    let (names, _, rows) = run(frozen, String::new(), true);
    let text = table(&names, &rows);
    if !check {
        std::fs::write(out, text).unwrap_or_else(|e| fail(format!("{out}: {e}")));
    } else if std::fs::read_to_string(out).ok().as_deref() != Some(text.as_str()) {
        fail(format!("{out} is stale: run scripts/generate/all.sh"));
    }
}

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let (suite, out, tsv) = match args.as_slice() {
        [f, t] if f == "--tsv" => return generate(t, false),
        [f, t, c] if f == "--tsv" && c == "--check" => return generate(t, true),
        [s, o] => (s, o, None),
        [s, o, t] => (s, o, Some(t)),
        _ => {
            eprintln!(
                "usage: recant-bank SUITE.ll OUT.md [OUT.tsv] | recant-bank --tsv OUT.tsv [--check]"
            );
            std::process::exit(2);
        }
    };
    let (traces, about) = live(suite);
    let (names, about, rows) = run(traces, about, false);
    let text = markdown(&names, &about, &rows);
    std::fs::write(out, &text).unwrap_or_else(|e| fail(format!("{out}: {e}")));
    if let Some(t) = tsv {
        std::fs::write(t, table(&names, &rows)).unwrap_or_else(|e| fail(format!("{t}: {e}")));
    }
    print!("{text}");
}
