//! The whole flow on the real tools (scripts/baseline/setup.sh): firmware,
//! synthesis, place and route of both design options, RTL and gate-level
//! simulation of every workload (gate level for the short ones, #135),
//! power. It takes several hours (the slice 3 run: about 50 minutes of
//! RTL, 25 minutes of place and route per design, two hours of gate-level
//! runs per design), so it is ignored by default:
//! `cargo test --release -p recant-baseline --test flow -- --ignored --nocapture`.
//! It writes to `RECANT_BASELINE_WORK`, or a scratch directory under the
//! target directory.

use recant_baseline::core::Core;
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
    let flow = Flow::all(Core::PicoRV32, Tools::from_env(), work);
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
/// golden values. A change to any workload's code, or a new workload,
/// changes the one image and moves every workload's addresses (#341's
/// control run: the bitwise crc32's energy +0.12 % from the layout
/// alone), so the measured figures no longer belong to the source and
/// this fails until the suite is re-measured. Reads the work directory
/// of a flow run (`RECANT_BASELINE_WORK`, as above) that ran pid at gate
/// level.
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
    workload::build(&tmp.join("target"), &hex, &[]).unwrap();
    let words = sample::hex_words(&std::fs::read_to_string(&hex).unwrap()).unwrap();
    let current = sample::image_hash(&words);
    let pid = workload::index("pid").unwrap();
    let golden = workload::golden(pid);
    let flow = Flow::all(Core::PicoRV32, Tools::from_env(), work);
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
    let mut flow = Flow::all(Core::PicoRV32, Tools::from_env(), work);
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

/// fft's sampled glitch share (#276) on the current netlist: the work
/// directory (`RECANT_BASELINE_WORK`, as above) of a run with fft at gate
/// level and sampled (`--workload fft --validate fft`) reads without a
/// log, power report or toggle file of another netlist, fft's full runs
/// and timed and zero-delay windows pass their checks, and the sampled
/// glitch share is positive and within 1 percentage point of the full
/// runs'. Reads the run; simulates nothing.
#[test]
#[ignore = "needs the Baseline A tools and a Baseline A run with fft sampled (scripts/baseline/setup.sh)"]
fn fft_windows_measure_glitches_on_the_current_netlist() {
    use recant_baseline::{design::Gating, glitch, workload};
    let work = std::env::var_os("RECANT_BASELINE_WORK").map_or_else(
        || PathBuf::from(env!("CARGO_TARGET_TMPDIR")).join("baseline"),
        PathBuf::from,
    );
    let fft = workload::index("fft").unwrap();
    let mut flow = Flow::all(Core::PicoRV32, Tools::from_env(), work);
    flow.designs = vec![Gating::Gated];
    flow.workloads = vec![fft];
    flow.validate = vec![fft];
    let summary = Summary::read(&flow).unwrap();
    // one full run is too few for the instruction-level model
    let failures: Vec<String> = summary
        .failures()
        .into_iter()
        .filter(|f| !f.starts_with("instruction-level model"))
        .collect();
    assert_eq!(failures, Vec::<String>::new());
    let d = &summary.designs[0];
    let full = d.runs.iter().find(|r| r.workload == fft).unwrap();
    let full = glitch::share(
        &full.get("sdf").unwrap().run,
        &full.get("zero").unwrap().run,
    );
    let x = d.sampled.iter().find(|x| x.workload == fft).unwrap();
    assert_eq!((x.windows.len(), x.zero.len()), (12, 12));
    let sampled = glitch::share(
        x.estimate.as_ref().unwrap(),
        x.zero_estimate.as_ref().unwrap(),
    );
    println!("fft glitch share: full {full:.4}, sampled {sampled:.4}");
    assert!(sampled > 0.0, "sampled glitch share {sampled}");
    assert!(
        (sampled - full).abs() < 0.01,
        "sampled {sampled}, full {full}"
    );
}

/// The power key covers the parasitics and the constraints (#278): the
/// committed window fixture (`tests/data/netlist_window`, ekf_q16's
/// window 0 on the gated design) reads on the current keys of the work
/// directory (`RECANT_BASELINE_WORK`, as above) of the run that made it,
/// and its power reports are refused when the SPEF or the SDC is another
/// real one: the ungated design's (slice 2), with the gated netlist, SDF,
/// routed database and Liberty set. The ungated SDC differs from the
/// gated one in its `write_sdc` date line only, and is refused all the
/// same: the key covers the bytes. Reads files; simulates nothing.
#[test]
#[ignore = "needs the Baseline A tools and a Baseline A run with both designs placed and routed (scripts/baseline/setup.sh)"]
fn a_power_report_of_another_spef_or_sdc_is_refused() {
    use recant_baseline::activity::{self, POWER};
    use recant_baseline::design::Gating;
    use recant_baseline::provenance::{self, Keys, PowerInputs};
    let work = std::env::var_os("RECANT_BASELINE_WORK").map_or_else(
        || PathBuf::from(env!("CARGO_TARGET_TMPDIR")).join("baseline"),
        PathBuf::from,
    );
    let flow = Flow::all(Core::PicoRV32, Tools::from_env(), work);
    let window = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tests/data/netlist_window");
    let read = |name: &str, keys: Keys| {
        activity::read(
            &window.join(format!("window_{name}.log")),
            &window.join(name),
            keys,
        )
    };
    let keys = provenance::current(&flow, Gating::Gated).unwrap();
    println!("current: {keys:x?}");
    let gated = PowerInputs::of(&flow, Gating::Gated);
    let ungated = PowerInputs::of(&flow, Gating::Ungated);
    let others = [
        (
            "SPEF",
            PowerInputs {
                spef: ungated.spef.clone(),
                ..gated.clone()
            },
        ),
        (
            "SDC",
            PowerInputs {
                sdc: ungated.sdc.clone(),
                ..gated.clone()
            },
        ),
    ];
    for name in ["sdf", "zero"] {
        read(name, keys).unwrap();
        for (what, inputs) in &others {
            let other = Keys {
                power: inputs.key().unwrap(),
                ..keys
            };
            println!("{name}, another {what}: {:016x}", other.power);
            assert_ne!(other.power, keys.power, "{what}");
            let e = read(name, other).unwrap_err();
            assert!(
                e.contains(POWER)
                    && e.contains(&format!(
                        "made on power-analysis inputs (PowerInputs and the power script) {:016x}",
                        keys.power
                    ))
                    && e.contains(&format!("hash to {:016x}", other.power)),
                "{what}: {e}"
            );
        }
    }
}
