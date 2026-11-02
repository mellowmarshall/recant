//! The whole flow on the real tools (scripts/baseline/setup.sh): firmware,
//! synthesis, place and route, RTL and gate-level simulation, power. It
//! takes about ten minutes, so it is ignored by default:
//! `cargo test --release -p recant-baseline --test flow -- --ignored --nocapture`.
//! It writes to `RECANT_BASELINE_WORK`, or a scratch directory under the
//! target directory.

use recant_baseline::flow::{Flow, STEPS};
use recant_baseline::summary::Summary;
use recant_baseline::tools::Tools;
use std::path::PathBuf;

#[test]
#[ignore = "needs the Baseline A tools (scripts/baseline/setup.sh) and about ten minutes"]
fn flow_matches_golden_and_reconciles() {
    let work = std::env::var_os("RECANT_BASELINE_WORK").map_or_else(
        || PathBuf::from(env!("CARGO_TARGET_TMPDIR")).join("baseline"),
        PathBuf::from,
    );
    let flow = Flow {
        tools: Tools::from_env(),
        work,
    };
    for s in STEPS {
        flow.step(s).unwrap_or_else(|e| panic!("step {s}: {e}"));
    }
    let summary = Summary::read(&flow).unwrap();
    println!("{}", summary.markdown());
    assert_eq!(summary.failures(), Vec::<String>::new());
    assert!(summary.slack.met(), "timing not met: {:?}", summary.slack);
}
