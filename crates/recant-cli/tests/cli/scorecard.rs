//! End-to-end Tier 1 check of `recant-scorecard` (#52): covers all 12
//! beachhead Crypto & DSP workloads, pairs them with measured Baseline A
//! CMOS rows, preserves `UNCALIBRATED / gate open` and `[I]` tags, and
//! produces consistent Markdown and `recant-scorecard/1` JSON output.

use crate::tiers::root;
use std::process::Command;

#[test]
fn beachhead_scorecard_covers_all_12_workloads_and_preserves_calibration_labels() {
    let bin = env!("CARGO_BIN_EXE_recant-scorecard");
    let repo = root();

    // Emit RV32IM IR once into CARGO_TARGET_TMPDIR so Markdown and JSON
    // invocations share it cleanly.
    let tmp = std::path::PathBuf::from(env!("CARGO_TARGET_TMPDIR")).join("scorecard-test");
    let target_dir = tmp.join("target");
    std::fs::create_dir_all(&tmp).expect("create scorecard test tmpdir");
    let ir_path = tmp.join("recant_workloads.ll");
    let emit_arg = format!("--emit=llvm-ir={}", ir_path.display());
    let emit = Command::new("cargo")
        .current_dir(&repo)
        .args([
            "rustc",
            "--locked",
            "--quiet",
            "-p",
            "recant-workloads",
            "--lib",
            "--no-default-features",
            "--target",
            recant_lift::llvm::RUSTC_TARGET,
            "--target-dir",
        ])
        .arg(&target_dir)
        .arg("--")
        .arg(&emit_arg)
        .args(
            recant_lift::llvm::RUSTC_FLAGS
                .iter()
                .copied()
                .filter(|f| *f != "--edition" && *f != "2024"),
        )
        .args(["-C", "debuginfo=0"])
        .output()
        .expect("run cargo rustc");
    assert!(
        emit.status.success(),
        "cargo rustc failed:\n{}",
        String::from_utf8_lossy(&emit.stderr)
    );

    // 1. Markdown output
    let md_out = Command::new(bin)
        .current_dir(&repo)
        .arg("--ir")
        .arg(&ir_path)
        .output()
        .expect("run recant-scorecard");
    assert!(
        md_out.status.success(),
        "recant-scorecard failed:\n{}",
        String::from_utf8_lossy(&md_out.stderr)
    );
    let md = String::from_utf8(md_out.stdout).expect("utf-8 markdown");

    // Calibration & evidence honesty
    assert!(md.contains("UNCALIBRATED"), "{md}");
    assert!(md.contains("gate open"), "{md}");
    assert!(md.contains("[I]"), "{md}");
    assert!(md.contains("[SIM on I]"), "{md}");
    assert!(md.contains("Omitted from every figure"), "{md}");
    assert!(md.contains("0 erasure sites"), "{md}");

    // All 12 beachhead workloads + secondary Baseline A rows
    for wl in [
        "aes128",
        "chacha20",
        "sha256",
        "poly1305",
        "crc32",
        "crc32_table",
        "fir",
        "iir",
        "fft",
        "xcorr",
        "wavelet",
        "wavelet_d4",
        "wavelet_haar",
        "ekf_q16",
        "pid",
    ] {
        assert!(
            md.contains(wl),
            "missing workload `{wl}` in markdown:\n{md}"
        );
    }

    // Key quantitative findings
    assert!(md.contains("`chacha20::rounds`"), "{md}");
    assert!(md.contains("`chacha20::quarter_round`"), "{md}");
    assert!(md.contains("`aes128::sub_bytes_table`"), "{md}");
    assert!(md.contains("`crc32::update_block`"), "{md}");
    assert!(md.contains("`q16::wrap_angle`"), "{md}");
    assert!(md.contains("eta* never"), "{md}");

    // 2. JSON output
    let json_out = Command::new(bin)
        .current_dir(&repo)
        .args(["--json", "--ir"])
        .arg(&ir_path)
        .output()
        .expect("run recant-scorecard --json");
    assert!(
        json_out.status.success(),
        "recant-scorecard --json failed:\n{}",
        String::from_utf8_lossy(&json_out.stderr)
    );
    let json = String::from_utf8(json_out.stdout).expect("utf-8 json");
    assert!(json.contains("\"schema\":\"recant-scorecard/1\""), "{json}");
    assert!(json.contains("\"calibration\":\"UNCALIBRATED\""), "{json}");
    assert!(json.contains("\"gate\":\"open\""), "{json}");
    assert!(json.contains("\"eta_breakeven\":"), "{json}");
    assert!(json.contains("\"erasure_sites\":0"), "{json}");
    for wl in [
        "\"name\":\"aes128\"",
        "\"name\":\"chacha20\"",
        "\"name\":\"sha256\"",
        "\"name\":\"poly1305\"",
        "\"name\":\"crc32\"",
        "\"name\":\"fir\"",
        "\"name\":\"iir\"",
        "\"name\":\"fft\"",
        "\"name\":\"xcorr\"",
        "\"name\":\"wavelet\"",
        "\"name\":\"ekf_q16\"",
        "\"name\":\"pid\"",
    ] {
        assert!(json.contains(wl), "missing {wl} in json");
    }
}
