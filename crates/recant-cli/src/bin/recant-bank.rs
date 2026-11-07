//! `recant-bank SUITE.ll OUT.md` (issue #18, slice 3): record the PISA-T
//! class trace of the suite kernel [`KERNEL`] lifted from `SUITE.ll` (the
//! suite crate's IR: `rustc --crate-type=lib --crate-name suite
//! --emit=llvm-ir` with `recant_lift::llvm::RUSTC_FLAGS` on
//! crates/recant-lift-suite/src/lib.rs), run the power-clock bank over it
//! (`recant_spice::bank_report`) and write the report to `OUT.md`.

use recant_cli::args::{Engine, RunOpts};
use recant_cli::profile_trace::record;
use recant_emu::step::DEFAULT_STEPS;
use recant_spice::bank_report::{CYCLES, STEPS, markdown, measure};

/// The traced kernel and its arguments.
const KERNEL: (&str, [u32; 2]) = ("suite::arith::gcd", [12, 18]);

/// The lifted run's iteration budget (the cli tests' `LIFT_BUDGET`).
const BUDGET: u32 = 1 << 12;

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let [suite, out] = args.as_slice() else {
        eprintln!("usage: recant-bank SUITE.ll OUT.md");
        std::process::exit(2);
    };
    let o = RunOpts {
        store: Some(KERNEL.1.to_vec()),
        backward: false,
        engine: Engine::Mir,
        fuel: recant_syntax::runs::DEFAULT_FUEL,
        budget: BUDGET,
        steps: DEFAULT_STEPS,
    };
    let steps = record(suite, Some(KERNEL.0), &o).unwrap_or_else(|e| {
        eprintln!("recant-bank: the trace run failed: {e:?}");
        std::process::exit(1);
    });
    let count = |c: &str| steps.iter().filter(|s| **s == c).count();
    let trace = format!(
        "Trace: the PISA-T run of `{}` lifted, arguments {:?}: {} steps (forward {}, uncompute {}, \
         memory {}, control {}, park {}, burn {}), one step per cycle, repeated to {CYCLES} cycles; \
         {STEPS} time steps per cycle.",
        KERNEL.0,
        KERNEL.1,
        steps.len(),
        count("forward"),
        count("uncompute"),
        count("memory"),
        count("control"),
        count("park"),
        count("burn"),
    );
    let rows = measure(&steps, CYCLES, STEPS).unwrap_or_else(|e| {
        eprintln!("recant-bank: {e}");
        std::process::exit(1);
    });
    let text = markdown(&trace, &rows);
    std::fs::write(out, &text).unwrap_or_else(|e| {
        eprintln!("recant-bank: {out}: {e}");
        std::process::exit(1);
    });
    print!("{text}");
}
