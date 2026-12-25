//! End-to-end checks of `recant-scorecard` (#52): covers all 12 beachhead
//! Crypto & DSP workloads, pairs them with measured Baseline A CMOS rows,
//! preserves the default set's `CALIBRATED / gate closed` word and `[I]`
//! tags, refuses to fabricate kernel `N_CMOS` when unmeasured, refuses
//! `--ir` combined with `--cmos-rv32`, and (opt-in with Icarus Verilog) measures real PicoRV32 RV32IM `N_CMOS` via
//! `--cmos-rv32`, and (opt-in with Z3) reports `--opt` figures only when Z3
//! proves them (#714).

use crate::support::{Temp, no_tools, recant_scorecard_in};
use crate::tiers::root;
use recant_cli::scorecard::emit_workloads_ir;
use std::path::PathBuf;
use std::process::Command;

fn shared_ir(tag: &str) -> PathBuf {
    let tmp = PathBuf::from(env!("CARGO_TARGET_TMPDIR")).join(tag);
    let ir_path = tmp.join("recant_workloads.ll");
    let target_dir = tmp.join("target");
    emit_workloads_ir(&root(), &ir_path, &target_dir).expect("emit recant_workloads RV32IM IR");
    ir_path
}

/// Fast Tier 1 CLI contract check: `--help` succeeds, `--ir FILE --cmos-rv32`
/// is refused without reading the IR or running the RTL harness, and
/// `RECANT_METER_OUT` writes a meter account only when set.
#[test]
fn scorecard_cli_usage_refuses_ir_with_cmos_rv32_and_meters_when_set() {
    let repo = root();

    // 1. `--help` succeeds and prints usage
    let help = recant_scorecard_in(&repo, &["--help"]);
    assert!(help.status.success(), "{help:?}");
    let out = String::from_utf8(help.stdout).expect("utf-8 help");
    assert!(out.contains("usage: recant-scorecard"), "{out}");

    // 2. `--ir FILE --cmos-rv32` is refused before opening FILE or building IR
    let refused = recant_scorecard_in(&repo, &["--ir", "external.ll", "--cmos-rv32"]);
    assert!(
        !refused.status.success(),
        "expected --ir + --cmos-rv32 to fail"
    );
    let err = String::from_utf8(refused.stderr).expect("utf-8 stderr");
    assert!(err.contains("--cmos-rv32"), "{err}");
    assert!(err.contains("--ir"), "{err}");

    // 3. `RECANT_METER_OUT` is honored when set and writes nothing when unset
    let dir = Temp::new("scorecard-meter-unset");
    std::fs::create_dir_all(dir.path()).expect("dir");
    let bin = env!("CARGO_BIN_EXE_recant-scorecard");
    let plain = Command::new(bin)
        .current_dir(dir.path())
        .env_remove("RECANT_METER_OUT")
        .arg("--help")
        .output()
        .expect("runs plain");
    assert!(plain.status.success());
    assert_eq!(
        std::fs::read_dir(dir.path()).expect("read_dir").count(),
        0,
        "unset RECANT_METER_OUT must create no file"
    );
    let _ = std::fs::remove_dir_all(dir.path());

    let (r, work) = recant_meter::measure(|| recant_scorecard_in(&repo, &["--help"]));
    assert!(r.status.success());
    assert_eq!(work.get(recant_meter::Unit::Child), 1);
}

#[test]
#[ignore = "tier2"]
fn tier2_beachhead_scorecard_covers_all_12_workloads_without_fabricated_cmos() {
    let _budget = recant_meter_budgets::budget!();
    let repo = root();
    let ir_path = shared_ir("scorecard-tier2");
    let ir_arg = ir_path.to_str().expect("UTF-8 IR path");

    // Run Markdown and JSON end-to-end CLI checks concurrently (same metered work).
    let (md_out, json_out) = std::thread::scope(|s| {
        let md_handle = s.spawn(recant_meter::carry(|| {
            recant_scorecard_in(&repo, &["--ir", ir_arg])
        }));
        let json_out = recant_scorecard_in(&repo, &["--json", "--ir", ir_arg]);
        (md_handle.join().expect("markdown scorecard run"), json_out)
    });
    assert!(
        md_out.status.success(),
        "recant-scorecard failed:\n{}",
        String::from_utf8_lossy(&md_out.stderr)
    );
    let md = String::from_utf8(md_out.stdout).expect("utf-8 markdown");

    // Calibration & evidence honesty
    assert!(
        md.contains("CALIBRATED") && !md.contains("UNCALIBRATED"),
        "{md}"
    );
    assert!(md.contains("gate closed"), "{md}");
    assert!(md.contains("[I]"), "{md}");
    assert!(md.contains("[SIM on I]"), "{md}");
    assert!(md.contains("Omitted from every figure"), "{md}");
    assert!(md.contains("0 erasure sites"), "{md}");
    // Never fabricate N_CMOS_proxy when --cmos-rv32 is not run
    assert!(!md.contains("N_CMOS_proxy"), "{md}");
    assert!(md.contains("run with `--cmos-rv32`"), "{md}");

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

    // Whole-workload Baseline A upper-bound check on chacha20::rounds
    assert!(md.contains("Whole-Workload Baseline A Upper-Bound"), "{md}");
    assert!(md.contains("`chacha20::rounds`"), "{md}");
    assert!(
        md.contains("| `chacha20::rounds` | `chacha20` | 6688 | Tier A |"),
        "{md}"
    );

    // Top-level `pid::PidQ15::step` is lifted in Section 1 and profiled in Section 2 (#637)
    assert!(md.contains("lifted (`pid::PidQ15::step`)"), "{md}");
    assert!(
        md.contains("| pid | `pid::PidQ15::step` | memory |"),
        "{md}"
    );

    // `crc32::checksum` lifts whole at Baseline A's longest input (cap 43) and
    // runs on both Baseline A inputs (9 + 43 bytes) (#704), 2,838 PISA-T
    // steps, 52 of them memory: #795 compiles each Section 2b entry under
    // its verified entry contract (3,046 before; `sha256::compress`
    // 28,485, `chacha20::block` 4,886, `pid::PidQ15::step` 43,648),
    // #791 threads its loop's empty back-edge block into one
    // `BNZ`/`CBNZ` pair (3,146 before: 2 control steps fewer per back
    // edge), #787 counts its loop down to 0 (`rem =
    // len - i`), so its exit tests a word for 0 (3,354 before; R-MIR's
    // 1,960 split 1,782/12 before), #784 branches directly on its resident
    // loop variables (3,474 before), #777 hoists its polynomial out of the
    // loop and loads each byte straight into the CRC state (4,186 before;
    // 2,164 R-MIR steps, now 1,960), #773 pads its slice to 64 slots and masks
    // its loads, so the backend drops their bounds guards (4,602 before),
    // #770 defers its `until a == b` loop return part to branch on
    // `a ^ b` (5,074 before), #765 lifts each byte's 8
    // steps as one byte step (6,790 before; 2,528 R-MIR steps, now 2,164),
    // and #762 erases its loop's end state in closed form (13,500 with
    // `inv(C)` running the loop again backward, since #749 lifts its loop in
    // place; 36,980 and 15,788 unrolled; 41,438 before #741's resident count
    // drops its 1/8 bar, 38,366 before #743 lays out and weighs its
    // one-iteration marks as run once);
    // `sha256::compress` lifts whole (#722) and runs on the 1 + 2 padded
    // blocks of Baseline A's two messages, 3 x 2,361 R-MIR and 3 x 9,495
    // PISA-T steps (#726; 3 x 18,660 before #731's resident count, 3 x
    // 15,781 before #737's wider pool, 3 x 14,661 before #751's
    // disjoint-bit `|` split, 3 x 10,775 before #760's AND-NOT, 3 x 2,489
    // and 3 x 9,751 before #779 folds its 64 9-node `Maj` trees pure
    // under spill pressure);
    // `chacha20::block` lifts whole with its two same-module calls inlined
    // (#766) and runs on the 2 keystream blocks of Baseline A's 114-byte
    // message, 4,120 R-MIR and 4,886 PISA-T steps (5,030 before #784
    // branches directly on its resident loop variables; 5,214 before #770
    // defers the rounds loop's return part so its exit branches on `a ^ b`
    // too; 5,334 before #769 branches on `a ^ b` for its rounds loop):
    // `pid::PidQ15::step` lifts whole on its `&mut PidQ15` struct and
    // runs once per sample of Baseline A's 32-sample closed loop, chaining
    // the controller state (#781): 5,664 R-MIR and 36,640 PISA-T steps
    // (43,648 before #795);
    // `poly1305::mac` lifts whole with its message slice at Baseline A's
    // 34 bytes (#962 S5: three block iterations, 6,796 unrolled
    // instructions) and runs once, RFC 8439 §2.5.2's tag on both levels:
    // 6,173 R-MIR and 61,331 PISA-T steps;
    // `aes128::encrypt_block` lifts whole with `expand_key` and its ten
    // `round`s inlined, each of its 200 S-boxes a call of one `sbox`
    // procedure (#1025 S3), and runs once on Baseline A's FIPS-197
    // Appendix C.1 block, its ciphertext on both levels: 1,303,223 R-MIR
    // and 11,915,548 PISA-T steps.
    assert!(md.contains("lifted at cap 43 (`crc32::checksum`)"), "{md}");
    assert!(md.contains("| lifted (`aes128::encrypt_block`) |"), "{md}");
    assert!(
        md.contains("| aes128 | `aes128::encrypt_block` | lifted (fixed arrays) | 16 | 1 | 1303223 (226551/676955/20/399697/0) | 11915548 (1392840/4199882/3906909/2415917/0) | 0 |"),
        "{md}"
    );
    // encrypt_block's PISA-T against the same-algorithm `aes128` row: Tier
    // B (11,915,548 PISA-T steps against 282,683 retired; the S-box is
    // computed, not looked up, on both), never profitable on all classes
    assert!(
        md.contains("| `aes128::encrypt_block` (1 calls) | `aes128` | same algorithm: upper bound on own `N_CMOS` | 282683 | Tier B | 0.10-0.12x | never / 0.9159..0.9866 |"),
        "{md}"
    );
    assert!(
        md.contains("| pid | `pid::PidQ15::step` | lifted (fixed struct) | 32 samples | 32 | 5664 (2688/2528/416/32/0) | 36640 (15136/15424/6048/32/0) | 0 |"),
        "{md}"
    );
    // step's PISA-T against the whole `pid` row is an upper bound only
    // (#801: XORI r29 reclassified out of Memory): Tier B at 0.32-0.42x with
    // the [I] CMOS-priced memory class, depends with the measured EXCH-RAM
    // word (#996)
    assert!(
        md.contains("| `pid::PidQ15::step` (32 calls) | `pid` | upper bound on own `N_CMOS`: the row runs the closed-loop plant and harness around `PidQ15::step` | 3079 | depends | 1.42-7.05x |"),
        "{md}"
    );
    assert!(
        md.contains("| Lifted As | Baseline A Inputs | Entry Calls |"),
        "{md}"
    );
    assert!(md.contains("| lifted (`sha256::compress`) |"), "{md}");
    assert!(md.contains("| lifted (`chacha20::block`) |"), "{md}");
    assert!(
        md.contains("| chacha20 | `chacha20::block` | lifted (fixed arrays) | 114 | 2 | 4120 (2024/1992/22/82/0) | 4808 (2300/2036/158/314/0) | 0 |"),
        "{md}"
    );
    // block's PISA-T against the whole `chacha20` row reads as an upper
    // bound only: the row also runs `encrypt`'s `Vec` and XOR
    assert!(
        md.contains("| `chacha20::block` (2 calls) | `chacha20` | upper bound on own `N_CMOS`: the row runs `encrypt` (`Vec`, the XOR, output) and harness work around `block` | 6688 | Tier A | 11.54-19.98x |"),
        "{md}"
    );
    assert!(md.contains("lifted at cap 34 (`poly1305::mac`)"), "{md}");
    assert!(
        md.contains("| poly1305 | `poly1305::mac` | lifted at cap 34 | 34 | 1 | 6173 (2900/2896/76/301/0) | 61331 (20597/23578/15277/1879/0) | 0 |"),
        "{md}"
    );
    // mac's PISA-T against the same-algorithm `poly1305` row: depends
    // (61,331 PISA-T steps against 3,602 retired), profitable on all classes
    // only above eta 0.9336..0.9969
    assert!(
        md.contains("| `poly1305::mac` (cap 34) | `poly1305` | same algorithm: upper bound on own `N_CMOS` | 3602 | depends | 0.68-1.54x | 0.9336..0.9969 / 0.8619..0.9760 |"),
        "{md}"
    );
    assert!(
        md.contains("| crc32 | `crc32::checksum` | lifted at cap 43 | 9 + 43 | 2 | 1960 (1784/10/52/114/0) | 2838 (2648/24/52/114/0) | 0 |"),
        "{md}"
    );
    assert!(
        md.contains("| sha256 | `sha256::compress` | lifted (fixed arrays) | 3 + 56 | 3 | 7083 (3408/3384/288/3/0) | 25707 (11460/10425/3819/3/0) | 0 |"),
        "{md}"
    );
    // compress's PISA-T against the whole `sha256` row reads as an upper
    // bound only: the row also runs `digest`'s padding, `Vec` and output
    assert!(
        md.contains("| `sha256::compress` (3 calls) | `sha256` | upper bound on own `N_CMOS`: the row runs `digest` (padding, `Vec`, output) and harness work around `compress` | 17446 | Tier A | 11.60-60.00x |"),
        "{md}"
    );
    assert!(
        md.contains("| `crc32::checksum` (cap 43) | `crc32` | same algorithm: upper bound on own `N_CMOS` | 3201 | Tier A | 11.62-23.82x |"),
        "{md}"
    );
    assert!(
        // the measured EXCH-RAM word (#996): Tier A, `M` 2.33-4.79x (1.89-3.33x
        // with the [I] memory class); #795's entry contract: Tier A (depends and
        // 1.83-3.29x before; 1.42-2.25x before #791's threaded back edge,
        // 0.97-1.36x before #787's countdown)
        md.contains("| `crc32::checksum` (cap 43) | `crc32_table` | faster CMOS program of the same function | 643 | Tier A | 2.33-4.79x |"),
        "{md}"
    );
    assert!(
        md.contains("**Whole-entry coverage**: 10/12 beachhead top-level entries"),
        "{md}"
    );
    assert!(
        md.contains("| wavelet | `wavelet::d4_forward_int_inplace` | lifted at cap 64 | 64 samples | 1 | 4991 (1629/1629/960/773/0) | 40332 (11746/13814/10143/4629/0) | 0 |"),
        "{md}"
    );
    assert!(
        md.contains("| fir | `fir::filter_into` | lifted at cap 64 | 16 + 64 | 1 | 117225 (47026/47026/7936/15237/0) | 932839 (293827/293585/259450/85977/0) | 0 |"),
        "{md}"
    );
    assert!(
        md.contains("| `fir::filter_into` (cap 64) | `fir` | upper bound on own `N_CMOS`: the row runs `filter` (its `Vec`), output and harness work around `filter_into` | 15796 | Tier B | 0.12-0.18x |"),
        "{md}"
    );
    assert!(
        md.contains("| iir | `iir::CascadeQ14::push` | lifted at cap 2 | 64 samples | 64 | 35584 (14144/14080/6016/1344/0) | 269504 (92608/111104/59584/6208/0) | 0 |"),
        "{md}"
    );
    assert!(
        md.contains("| `iir::CascadeQ14::push` (cap 2) | `iir` | upper bound on own `N_CMOS`: the row runs `filter_q14` (its `Vec` allocations and sample loop) and harness work around `CascadeQ14::push` | 9884 | depends | 0.46-1.17x |"),
        "{md}"
    );
    assert!(
        md.contains("| xcorr | `xcorr::direct_into` | lifted at cap 47 | 32 + 16 | 1 | 69531 (27630/27630/5130/9141/0) | 651574 (220196/219929/157384/54065/0) | 0 |"),
        "{md}"
    );
    assert!(
        md.contains("| `xcorr::direct_into` (cap 47) | `xcorr` | upper bound on own `N_CMOS`: the row runs `direct` (its `Vec`), `peak_lag`, output and harness work around `direct_into` | 11372 | Tier B | 0.13-0.21x |"),
        "{md}"
    );

    // All 12 beachhead workloads now have lifted single-source kernels (#654)
    for row_prefix in [
        "| sha256 | `sha256::round` | memory |",
        "| sha256 | `sha256::schedule_step` | scalar |",
        "| poly1305 | `poly1305::carry` | memory |",
        "| wavelet | `wavelet::haar_step_int` | scalar |",
        "| wavelet | `wavelet::d4_step1_int` | scalar |",
        "| wavelet | `wavelet::d4_predict_int` | scalar |",
    ] {
        assert!(md.contains(row_prefix), "missing {row_prefix} in:\n{md}");
    }

    // 2. JSON output
    assert!(
        json_out.status.success(),
        "recant-scorecard --json failed:\n{}",
        String::from_utf8_lossy(&json_out.stderr)
    );
    let json = String::from_utf8(json_out.stdout).expect("utf-8 json");
    assert!(json.contains("\"schema\":\"recant-scorecard/1\""), "{json}");
    assert!(json.contains("\"calibration\":\"CALIBRATED\""), "{json}");
    assert!(json.contains("\"gate\":\"closed\""), "{json}");
    assert!(json.contains("\"measured_rv32\":false"), "{json}");
    assert!(json.contains("\"status\":\"not_requested\""), "{json}");
    assert!(json.contains("\"profitability\":null"), "{json}");
    assert!(json.contains("\"whole_baseline_check\":{"), "{json}");
    assert!(
        json.contains("\"whole\":{\"capacity\":43,\"input_lens\":[9,43],\"calls\":2,\"erasure_sites\":0,\"rmir\":{\"steps\":1960,"),
        "{json}"
    );
    assert!(
        json.contains("\"whole\":{\"capacity\":34,\"input_lens\":[34],\"calls\":1,\"erasure_sites\":0,\"rmir\":{\"steps\":6173,"),
        "{json}"
    );
    assert!(
        json.contains("\"whole\":{\"capacity\":null,\"input_lens\":[16],\"calls\":1,\"erasure_sites\":0,\"rmir\":{\"steps\":1303223,"),
        "{json}"
    );
    assert!(
        json.contains("\"baseline_label\":\"aes128\",\"reads_as\":\"same algorithm: upper bound on own `N_CMOS`\",\"n_cmos_whole\":282683,\"pisa\":{\"n_cmos\":282683,\"tier\":\"B\","),
        "{json}"
    );
    assert!(
        json.contains("\"baseline_label\":\"poly1305\",\"reads_as\":\"same algorithm: upper bound on own `N_CMOS`\",\"n_cmos_whole\":3602,\"pisa\":{\"n_cmos\":3602,\"tier\":\"depends\","),
        "{json}"
    );
    assert!(
        json.contains("\"whole\":{\"capacity\":null,\"input_lens\":[3,56],\"calls\":3,\"erasure_sites\":0,\"rmir\":{\"steps\":7083,"),
        "{json}"
    );
    assert!(
        json.contains("\"whole\":{\"capacity\":null,\"input_lens\":[114],\"calls\":2,\"erasure_sites\":0,\"rmir\":{\"steps\":4120,"),
        "{json}"
    );
    assert!(
        json.contains("\"whole\":{\"capacity\":null,\"input_lens\":[],\"calls\":32,\"erasure_sites\":0,\"rmir\":{\"steps\":5664,"),
        "{json}"
    );
    assert!(
        json.contains("\"baseline_label\":\"pid\",\"reads_as\":\"upper bound on own `N_CMOS`: the row runs the closed-loop plant and harness around `PidQ15::step`\",\"n_cmos_whole\":3079,"),
        "{json}"
    );
    for tail in [
        "],\"shape\":\"slice\",\"samples\":null}",
        "],\"shape\":\"fixed_arrays\",\"samples\":null}",
        "],\"shape\":\"fixed_struct\",\"samples\":32}",
    ] {
        assert!(json.contains(tail), "missing {tail} in:\n{json}");
    }
    // Tier A against `crc32_table` at every eta, its least just above 1
    let table = json
        .split("\"baseline_label\":\"crc32_table\"")
        .nth(1)
        .and_then(|t| t.split("\"eta\":0.9455,").nth(1))
        .and_then(|t| t.split("\"multiplier\":[").nth(1))
        .and_then(|t| t.split(',').next())
        .and_then(|m| m.parse::<f64>().ok())
        .expect("crc32_table's M at eta 0.9455");
    assert!(table >= 1.01, "crc32_table M_lo {table} at eta 0.9455");
    assert!(
        json.contains("\"baseline_label\":\"crc32_table\",\"reads_as\":\"faster CMOS program of the same function\",\"n_cmos_whole\":643,\"pisa\":{\"n_cmos\":643,\"tier\":\"A\","),
        "{json}"
    );
    assert!(
        json.contains("\"baseline_label\":\"chacha20\",\"reads_as\":\"upper bound on own `N_CMOS`: the row runs `encrypt` (`Vec`, the XOR, output) and harness work around `block`\",\"n_cmos_whole\":6688,"),
        "{json}"
    );
    assert!(
        json.contains("\"baseline_label\":\"sha256\",\"reads_as\":\"upper bound on own `N_CMOS`: the row runs `digest` (padding, `Vec`, output) and harness work around `compress`\",\"n_cmos_whole\":17446,"),
        "{json}"
    );
    assert!(
        json.contains("\"name\":\"recant_workloads::wavelet::d4_forward_int_inplace\",\"lifted\":true,\"reason\":null,\"whole\":{\"capacity\":64,\"input_lens\":[64],\"calls\":1,\"erasure_sites\":0,\"rmir\":{\"steps\":4991,"),
        "{json}"
    );
    assert!(
        json.contains("\"name\":\"recant_workloads::fir::filter_into\",\"lifted\":true,\"reason\":null,\"whole\":{\"capacity\":64,\"input_lens\":[16,64],\"calls\":1,\"erasure_sites\":0,\"rmir\":{\"steps\":117225,"),
        "{json}"
    );
    assert!(
        json.contains("\"name\":\"recant_workloads::iir::CascadeQ14::push\",\"lifted\":true,\"reason\":null,\"whole\":{\"capacity\":2,\"input_lens\":[],\"calls\":64,\"erasure_sites\":0,\"rmir\":{\"steps\":35584,"),
        "{json}"
    );
    assert!(
        json.contains("\"name\":\"recant_workloads::xcorr::direct_into\",\"lifted\":true,\"reason\":null,\"whole\":{\"capacity\":47,\"input_lens\":[32,16],\"calls\":1,\"erasure_sites\":0,\"rmir\":{\"steps\":69531,"),
        "{json}"
    );
    assert!(
        json.contains("\"baseline_label\":\"wavelet_d4\",\"reads_as\":\"measured allocating D4 analysis on the same signal, including channel output and harness work\",\"n_cmos_whole\":5241,\"pisa\":{\"n_cmos\":5241,\"tier\":\"depends\","),
        "{json}"
    );
    // Every one of the 12 beachhead workloads has at least one lifted kernel
    assert!(
        !json.contains("\"kernels\":[]"),
        "expected 12/12 beachhead workloads to have lifted kernels:\n{json}"
    );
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

#[cfg(feature = "opt-in")]
#[test]
#[ignore = "needs Icarus Verilog: measures kernel N_CMOS on PicoRV32 RTL"]
fn beachhead_scorecard_measures_kernel_cmos_on_picorv32() {
    let repo = root();

    let out = recant_scorecard_in(&repo, &["--cmos-rv32", "--json"]);
    assert!(
        out.status.success(),
        "recant-scorecard --cmos-rv32 failed:\n{}",
        String::from_utf8_lossy(&out.stderr)
    );
    let json = String::from_utf8(out.stdout).expect("utf-8 json");
    assert!(json.contains("\"measured_rv32\":true"), "{json}");
    assert!(json.contains("\"status\":\"measured\""), "{json}");
    assert!(json.contains("\"eta_breakeven\":{"), "{json}");
    // Widened ABI measures i64, usize, fixed-array, &mut PidQ15, and all 12 beachhead workloads
    for measured_fn in [
        "recant_workloads::chacha20::rounds",
        "recant_workloads::chacha20::quarter_round",
        "recant_workloads::aes128::sub_bytes_table",
        "recant_workloads::sha256::round",
        "recant_workloads::sha256::schedule_step",
        "recant_workloads::poly1305::carry",
        "recant_workloads::crc32::update_block",
        "recant_workloads::fir::round_sat_q15",
        "recant_workloads::fft::quarter_cos_q15",
        "recant_workloads::xcorr::fft_len",
        "recant_workloads::wavelet::haar_step_int",
        "recant_workloads::wavelet::d4_step1_int",
        "recant_workloads::wavelet::d4_predict_int",
        "recant_workloads::pid::PidQ15::step",
        "recant_workloads::pid::round_sat",
    ] {
        let needle = format!("\"func\":\"{measured_fn}\"");
        let pos = json
            .find(&needle)
            .unwrap_or_else(|| panic!("missing {measured_fn}"));
        let slice = &json[pos..json.len().min(pos + 240)];
        assert!(
            slice.contains("\"status\":\"measured\""),
            "expected {measured_fn} to be measured, got: {slice}"
        );
    }
    // Helper-calling kernels (e.g. q16::wrap_angle -> __divdi3) honestly report unavailable
    assert!(json.contains("\"status\":\"unavailable\""), "{json}");
}

/// Run `recant-scorecard` in `dir` with `args`, and with `RECANT_TOOLS` set
/// to `tools` when given (inherited otherwise).
fn scorecard_with_tools(
    dir: &std::path::Path,
    args: &[&str],
    tools: Option<&std::path::Path>,
) -> String {
    let mut c = Command::new(env!("CARGO_BIN_EXE_recant-scorecard"));
    c.args(args).current_dir(dir);
    if let Some(t) = tools {
        c.env("RECANT_TOOLS", t);
    }
    let out = c.output().expect("runs recant-scorecard");
    assert!(
        out.status.success(),
        "recant-scorecard {args:?} failed:\n{}",
        String::from_utf8_lossy(&out.stderr)
    );
    String::from_utf8(out.stdout).expect("utf-8 output")
}

/// The JSON object text of kernel `func` (up to the next kernel).
fn kernel_json<'a>(json: &'a str, func: &str) -> &'a str {
    let needle = format!("\"func\":\"recant_workloads::{func}\"");
    let pos = json
        .find(&needle)
        .unwrap_or_else(|| panic!("missing {func}"));
    let rest = &json[pos + needle.len()..];
    let end = rest.find("\"func\":").unwrap_or(rest.len());
    &json[pos..pos + needle.len() + end]
}

/// The first `"pisa":{"steps":N` in `text`.
fn pisa_steps(text: &str) -> u64 {
    let key = "\"pisa\":{\"steps\":";
    let at = text.find(key).expect("pisa steps") + key.len();
    let digits: String = text[at..]
        .chars()
        .take_while(char::is_ascii_digit)
        .collect();
    digits.parse().expect("a step count")
}

/// `--opt` with the pinned Z3 proves the optimized pure kernels and the
/// #705 memory kernels and shows their fewer PISA-T steps; with `--opt`
/// and no Z3 every verdict is NOT certified and no optimized figure is shown.
/// Markdown formatting of `Proof::Unproved` is unit-tested in
/// `scorecard_opt_md::tests::only_proved_rows_show_optimized_counts`, so one
/// no-Z3 end-to-end JSON subprocess suffices (CI-PRUNING.md).
#[test]
#[ignore = "needs Z3 (scripts/smt/setup.sh): recant-scorecard --opt proves pure and memory kernels, and shows no optimized figure without Z3"]
fn with_the_solver_scorecard_opt_shows_only_proved_figures() {
    let repo = root();
    let ir_path = shared_ir("scorecard-opt-tier3");
    let ir = ir_path.to_str().expect("UTF-8 IR path");
    let empty = no_tools();
    let (json, bare_json) = std::thread::scope(|s| {
        let bj = s.spawn(recant_meter::carry(|| {
            scorecard_with_tools(&repo, &["--opt", "--json", "--ir", ir], Some(&empty))
        }));
        let json = scorecard_with_tools(&repo, &["--opt", "--json", "--ir", ir], None);
        (json, bj.join().expect("no-Z3 json run"))
    });

    assert!(json.contains("\"opt\":true"), "{json}");
    for func in [
        "crc32::update_byte",
        "crc32::step",
        "q16::wrap_angle",
        "wavelet::d4_step1_int",
        "sha256::round",
        "poly1305::carry",
    ] {
        let k = kernel_json(&json, func);
        assert!(
            k.contains("\"opt\":{\"proof\":\"proved\",\"rlimit\":"),
            "{func}: {k}"
        );
        let lifted = pisa_steps(k);
        let cert = &k[k
            .find("\"certified\":{")
            .unwrap_or_else(|| panic!("{func}: {k}"))..];
        let opt = pisa_steps(cert);
        println!("{func}: PISA-T {lifted} -> {opt}");
        assert!(opt < lifted, "{func}: PISA-T {lifted} -> {opt}");
    }
    // since #751 the backend splits a disjoint-bit `|` itself:
    // `schedule_step`'s optimized program has fewer R-MIR steps (16 -> 12)
    // and the same 28 PISA-T steps, and the backend alone gives the three
    // `round_sat`s the PISA-T figure `--opt` gave them before (164, 164,
    // 146), so the optimizer keeps nothing there
    let k = kernel_json(&json, "sha256::schedule_step");
    assert!(
        k.contains("\"opt\":{\"proof\":\"proved\",\"rlimit\":"),
        "{k}"
    );
    let cert = &k[k.find("\"certified\":{").expect("certified")..];
    assert_eq!((pisa_steps(k), pisa_steps(cert)), (28, 28), "{k}");
    assert!(
        k.contains("\"rmir\":{\"steps\":16,") && cert.contains("\"rmir\":{\"steps\":12,"),
        "{k}"
    );
    for (func, want_pisa) in [
        ("fir::round_sat_q15", 164),
        ("iir::round_sat_q14", 164),
        ("pid::round_sat", 146),
    ] {
        let k = kernel_json(&json, func);
        assert!(
            k.contains("\"opt\":{\"proof\":\"unchanged\","),
            "{func}: {k}"
        );
        assert_eq!(pisa_steps(k), want_pisa, "{func}: {k}");
    }
    for func in ["sha256::round", "poly1305::carry"] {
        assert!(
            kernel_json(&json, func).contains("\"memory_backed\":true"),
            "{func}"
        );
    }
    // A kernel that holds a loop is refused before the optimizer runs.
    let sbox = kernel_json(&json, "aes128::sbox");
    assert!(sbox.contains("\"proof\":\"refused\""), "{sbox}");
    assert!(sbox.contains("holds a loop"), "{sbox}");
    // A verdict that is not proved never carries an optimized figure.
    for name in ["refused", "unchanged", "unproved"] {
        let tag = format!("\"opt\":{{\"proof\":\"{name}\"");
        for (at, _) in json.match_indices(&tag) {
            let rest = &json[at..];
            let field = rest.find("\"certified\":").expect("a certified field");
            assert!(
                rest[field..].starts_with("\"certified\":null}"),
                "{name}: {}",
                &rest[..field + 30]
            );
        }
    }

    // `--opt` without Z3: every changed program is NOT certified, none proved.
    assert!(bare_json.contains("\"opt\":true"), "{bare_json}");
    assert!(bare_json.contains("\"proof\":\"unproved\""), "{bare_json}");
    assert!(!bare_json.contains("\"proof\":\"proved\""), "{bare_json}");
    assert!(!bare_json.contains("\"certified\":{"), "{bare_json}");
}
