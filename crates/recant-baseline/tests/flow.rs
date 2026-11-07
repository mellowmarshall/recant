//! The whole flow on the real tools (scripts/baseline/setup.sh): firmware,
//! synthesis, place and route of both design options, RTL and gate-level
//! simulation of every workload (gate level for the short ones, #135),
//! power. It takes several hours (the slice 3 run: about 50 minutes of
//! RTL, 25 minutes of place and route per design, two hours of gate-level
//! runs per design), so it is ignored by default:
//! `cargo test --release -p recant-baseline --test flow -- --ignored --nocapture`.
//! It writes to `RECANT_BASELINE_WORK`, or a scratch directory under the
//! target directory.

use recant_baseline::flow::{Flow, STEPS};
use recant_baseline::summary::Summary;
use recant_baseline::tools::Tools;
use std::path::PathBuf;

#[test]
#[ignore = "needs the Baseline A tools (scripts/baseline/setup.sh) and several hours"]
fn flow_matches_golden_and_reconciles() {
    let work = std::env::var_os("RECANT_BASELINE_WORK").map_or_else(
        || PathBuf::from(env!("CARGO_TARGET_TMPDIR")).join("baseline"),
        PathBuf::from,
    );
    let flow = Flow::all(Tools::from_env(), work);
    for s in STEPS {
        flow.step(s).unwrap_or_else(|e| panic!("step {s}: {e}"));
    }
    let summary = Summary::read(&flow).unwrap();
    println!("{}", summary.markdown());
    assert_eq!(summary.failures(), Vec::<String>::new());
    for d in &summary.designs {
        assert!(
            d.slack.met(),
            "{:?}: timing not met: {:?}",
            d.gating,
            d.slack
        );
    }
}

/// pid's measured runs (#272) were made with the firmware the current
/// source builds: the image each run loaded (the testbench's `IMAGE`
/// hash) equals the image of a fresh build, and the results equal the
/// golden values. A change to pid's code changes the image, so the
/// measured figure no longer belongs to the source and this fails until
/// pid is re-measured. Reads the work directory of a flow run
/// (`RECANT_BASELINE_WORK`, as above) that ran pid at gate level.
#[test]
#[ignore = "needs the RV32IM Rust target and a Baseline A run of pid (scripts/baseline/setup.sh)"]
fn pid_measured_on_the_current_firmware() {
    use recant_baseline::{design::Gating, sample, sim::SimRun, workload};
    let work = std::env::var_os("RECANT_BASELINE_WORK").map_or_else(
        || PathBuf::from(env!("CARGO_TARGET_TMPDIR")).join("baseline"),
        PathBuf::from,
    );
    let tmp = PathBuf::from(env!("CARGO_TARGET_TMPDIR")).join("pid-current-firmware");
    std::fs::create_dir_all(&tmp).unwrap();
    let hex = tmp.join("image.hex");
    workload::build(&tmp.join("target"), &hex).unwrap();
    let words = sample::hex_words(&std::fs::read_to_string(&hex).unwrap()).unwrap();
    let current = sample::image_hash(&words);
    let pid = workload::index("pid").unwrap();
    let golden = workload::golden(pid);
    let flow = Flow::all(Tools::from_env(), work);
    let mut logs = vec![flow.rtl_log(pid)];
    for (name, _) in recant_baseline::flow::GATE_RUNS {
        logs.push(
            flow.run_dir(Gating::Gated, pid)
                .join(format!("gate_{name}.log")),
        );
    }
    for log in logs {
        let text =
            std::fs::read_to_string(&log).unwrap_or_else(|e| panic!("{}: {e}", log.display()));
        assert_eq!(
            sample::image_line(&text),
            Some(current),
            "{}: measured on another firmware image",
            log.display()
        );
        assert_eq!(
            SimRun::parse(&text).unwrap().results,
            golden,
            "{}",
            log.display()
        );
    }
}

/// gzip's RTL run (#272) takes a checkpoint in every stratum: its run
/// has a jump-free loop of about 40 k cycles, so checkpoints taken only
/// at jump targets left a stratum without a window; taken-branch targets
/// fill it. Builds the firmware and runs gzip in RTL twice in a scratch
/// work directory (the first run gives the cycles the checkpoints are
/// planned from).
#[test]
#[ignore = "needs Icarus Verilog and the RV32IM Rust target (scripts/baseline/setup.sh)"]
fn gzip_checkpoints_fill_every_stratum() {
    use recant_baseline::{sample::HashLine, sample_report, sim::SimRun, workload};
    let work = PathBuf::from(env!("CARGO_TARGET_TMPDIR")).join("gzip-strata");
    let mut flow = Flow::all(Tools::from_env(), work);
    flow.workloads = vec![workload::index("gzip").unwrap()];
    for s in ["firmware", "rtl", "rtl"] {
        flow.step(s).unwrap_or_else(|e| panic!("step {s}: {e}"));
    }
    let log = std::fs::read_to_string(flow.rtl_log(flow.workloads[0])).unwrap();
    let rtl = SimRun::parse(&log).unwrap();
    assert_eq!(rtl.results, workload::golden(flow.workloads[0]));
    let hashes = HashLine::parse_all(&log).unwrap();
    assert_eq!(
        sample_report::stratum_failures("gzip", rtl.cycles, &hashes),
        Vec::<String>::new()
    );
}
