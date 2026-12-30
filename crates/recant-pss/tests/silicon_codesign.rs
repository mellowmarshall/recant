#![doc = "Exercise the silicon-codesign CLI, fail-closed gates, DEAD-card boundaries, and --log-lab."]
use recant_netlist::asta::run_asta;
use recant_netlist::asta_char::{AdiabaticCharLib, TechNode};
use recant_netlist::asta_report::asta_to_json;
use recant_netlist::asta_types::{
    AstaConfig, ClockPhaseRc, ExtractedRcNetwork, MimTrimBankSpec, NetRc,
};
use recant_netlist::r4lal_lower::lower_rc_source_r4lal;
use serde_json::{Value, json};
use std::collections::BTreeMap;
use std::fs;
use std::io::Write;
use std::path::Path;
use std::process::{Command, Stdio};
use tempfile::tempdir;

fn cli(root: &Path) -> Command {
    let mut cmd = Command::new(env!("CARGO_BIN_EXE_recant-pss"));
    cmd.current_dir(root).arg("silicon-codesign");
    cmd
}

fn real_asta_json_opts(freq_hz: Option<f64>, c_clk_f: f64) -> String {
    let src =
        include_str!("../../recant-netlist/kernels/transformer/bitlinear_ternary_schoolbook.rc");
    let (_, net) = lower_rc_source_r4lal("bitlinear_cli", src, 4, &[]).unwrap();
    let mut net_rc = BTreeMap::new();
    for wid in 0..net.wires.len() {
        net_rc.insert(
            wid,
            NetRc {
                r_wire_ohm: 12.0,
                c_wire_f: 2.5e-15,
                c_anti_f: 0.0,
            },
        );
    }
    let clock_phases = std::array::from_fn(|p| ClockPhaseRc {
        phase: p,
        r_clk_ohm: 2.0,
        c_clk_f,
        tau_elmore_s: 5.0e-12,
        c_anti_f: 0.0,
    });
    let rc = ExtractedRcNetwork {
        net_rc,
        clock_phases,
        mim_trim: Some(MimTrimBankSpec {
            bits: 10,
            step_cap_f: 2.0e-15,
            base_cap_f: 10.0e-15,
        }),
        gals_links: Vec::new(),
        resonator: None,
        array_copies: 1,
    };
    let lib = AdiabaticCharLib::gf180_r4lal_2w();
    let mut cfg = AstaConfig::for_node(TechNode::Gf180Mcu5Lm9k);
    if let Some(f) = freq_hz {
        let scale = cfg.freq_hz / f;
        cfg.freq_hz = f;
        cfg.t_ramp_s *= scale;
        cfg.t_hold_s *= scale;
        cfg.t_recover_s *= scale;
        cfg.min_hold_margin_s *= scale;
        cfg.min_recovery_margin_s *= scale;
    }
    let rep = run_asta(&net, &lib, &rc, &cfg).unwrap();
    assert!(rep.passed, "{:?}", rep.violations);
    asta_to_json(&rep)
}

fn real_asta_json_at(freq_hz: Option<f64>) -> String {
    real_asta_json_opts(freq_hz, 2.0e-12)
}

fn real_asta_json() -> String {
    real_asta_json_at(None)
}

fn run_stdin(root: &Path, args: &[&str], body: &str, expect_ok: bool) -> (Option<Value>, String) {
    let mut cmd = cli(root);
    cmd.args(args)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    let mut child = cmd.spawn().unwrap();
    let _ = child.stdin.take().unwrap().write_all(body.as_bytes());
    let out = child.wait_with_output().unwrap();
    let stderr = String::from_utf8(out.stderr).unwrap();
    assert!(!stderr.contains("panicked"), "{stderr}");
    assert_eq!(out.status.success(), expect_ok, "{stderr}");
    if expect_ok {
        (Some(serde_json::from_slice(&out.stdout).unwrap()), stderr)
    } else {
        assert!(out.stdout.is_empty());
        (None, stderr)
    }
}

#[test]
fn silicon_codesign_cli_help_real_asta_file_stdin_sustainer_and_solid_plane() {
    let work = tempdir().unwrap();
    let root = work.path();

    let short = cli(root).arg("-h").output().unwrap();
    let long = cli(root).arg("--help").output().unwrap();
    assert!(short.status.success() && long.status.success());
    assert_eq!(short.stdout, long.stdout);
    let help = String::from_utf8(long.stdout).unwrap();
    assert!(
        help.contains("recant-pss silicon-codesign")
            && help.contains("--asta-json")
            && help.contains("--gm-start-ms")
            && help.contains("--log-lab"),
        "{help}"
    );

    let asta_str = real_asta_json();
    let asta_file = root.join("bitlinear.asta.json");
    fs::write(&asta_file, &asta_str).unwrap();

    let out_file = cli(root)
        .args([
            "--asta-json",
            asta_file.to_str().unwrap(),
            "--ref-freq-mhz",
            "1",
            "--gm-start-ms",
            "80",
            "--freq-mhz",
            "10",
            "--family",
            "package",
            "--plane",
            "keepout",
            "--v-swing-v",
            "1.9",
        ])
        .output()
        .unwrap();
    assert!(
        out_file.status.success(),
        "{}",
        String::from_utf8_lossy(&out_file.stderr)
    );
    let rep_file: Value = serde_json::from_slice(&out_file.stdout).unwrap();
    let (rep_stdin, _) = run_stdin(
        root,
        &[
            "--asta-json",
            "-",
            "--ref-freq-mhz",
            "1",
            "--gm-start-ms",
            "80",
            "--freq-mhz",
            "10",
            "--family",
            "package",
            "--plane",
            "keepout",
            "--v-swing-v",
            "1.9",
        ],
        &asta_str,
        true,
    );
    assert_eq!(rep_file, rep_stdin.unwrap());
    assert_eq!(rep_file["schema_version"], "recant.silicon_codesign.v1");
    assert_eq!(rep_file["macro"]["name"], "bitlinear_cli");
    assert_eq!(rep_file["macro"]["node"], "gf180mcu_5lm_9k");
    assert_eq!(rep_file["macro"]["pdk"], "gf180");
    assert!(
        rep_file["macro"]["asta_fingerprint"]
            .as_str()
            .unwrap()
            .len()
            == 64
    );
    assert_eq!(rep_file["f_target_hz"], 10_000_000);
    assert_eq!(rep_file["lock_passed"], true);
    assert_eq!(rep_file["timing_passed"], true);
    assert_eq!(rep_file["coil_srf_pull_passed"], true);
    assert_eq!(rep_file["startup_passed"], true);
    assert_eq!(rep_file["passed"], true);
    assert!(rep_file["worst_rc_to_tramp_op"].as_f64().unwrap() <= 0.12);
    assert!((rep_file["sustainer_overhead_frac"].as_f64().unwrap() - 0.15).abs() < 1e-6);
    assert!(rep_file["n_macros"].as_u64().unwrap() > 0);
    assert_eq!(rep_file["coil"]["r_plane_ohm"], 0.0);
    assert_eq!(rep_file["corners"].as_array().unwrap().len(), 3);
    for c in rep_file["corners"].as_array().unwrap() {
        let dyn_e = c["e_macro_dynamic_fj"].as_f64().unwrap();
        let leak_e = c["e_macro_leakage_fj"].as_f64().unwrap();
        let tank_e = c["e_tank_per_macro_fj"].as_f64().unwrap();
        let sust_e = c["e_sustainer_per_macro_fj"].as_f64().unwrap();
        let tot_e = c["e_total_per_macro_fj"].as_f64().unwrap();
        assert!((sust_e / (tank_e * 0.15) - 1.0).abs() < 1e-6);
        assert!(((dyn_e + leak_e + tank_e + sust_e) / tot_e - 1.0).abs() < 1e-12);
        assert_eq!(c["timing_ok"], true);
        assert_eq!(c["srf_pull_ok"], true);
    }

    let out_solid = cli(root)
        .args([
            "--asta-json",
            asta_file.to_str().unwrap(),
            "--ref-freq-mhz",
            "1",
            "--gm-start-ms",
            "200",
            "--freq-mhz",
            "10",
            "--family",
            "package",
            "--plane",
            "solid",
            "--height-um",
            "250",
            "--thickness-um",
            "35",
        ])
        .output()
        .unwrap();
    assert!(
        out_solid.status.success(),
        "{}",
        String::from_utf8_lossy(&out_solid.stderr)
    );
    let rep_solid: Value = serde_json::from_slice(&out_solid.stdout).unwrap();
    assert!(rep_solid["coil"]["r_plane_ohm"].as_f64().unwrap() > 0.0);
    assert!(
        rep_solid["coil"]["q_eff"].as_f64().unwrap() < rep_file["coil"]["q_eff"].as_f64().unwrap()
    );
    assert!(
        rep_solid["corners"][0]["e_tank_per_macro_fj"]
            .as_f64()
            .unwrap()
            > rep_file["corners"][0]["e_tank_per_macro_fj"]
                .as_f64()
                .unwrap()
    );
    assert!(
        rep_solid["cmos_advantage_recomputed_x"].as_f64().unwrap()
            < rep_file["cmos_advantage_recomputed_x"].as_f64().unwrap()
    );
}

#[cfg(unix)]
#[test]
fn silicon_codesign_cli_rejects_fifo_symlink_to_fifo_directory_and_oversize() {
    use std::os::unix::fs::symlink;

    let work = tempdir().unwrap();
    let root = work.path();
    let fifo = root.join("asta.fifo");
    assert!(
        Command::new("mkfifo")
            .arg(&fifo)
            .status()
            .unwrap()
            .success()
    );
    let link = root.join("link.fifo");
    symlink(&fifo, &link).unwrap();

    for path in [&fifo, &link, &root.to_path_buf()] {
        let out = cli(root)
            .args([
                "--asta-json",
                path.to_str().unwrap(),
                "--ref-freq-mhz",
                "1",
                "--gm-start-ms",
                "80",
            ])
            .output()
            .unwrap();
        assert_eq!(out.status.code(), Some(1));
        assert!(out.stdout.is_empty());
        assert!(
            String::from_utf8(out.stderr)
                .unwrap()
                .contains("regular file"),
            "{path:?}"
        );
    }

    let big = root.join("huge.json");
    let big_bytes = vec![b' '; (4 * 1024 * 1024) + 16];
    fs::write(&big, &big_bytes).unwrap();
    let out_big = cli(root)
        .args([
            "--asta-json",
            big.to_str().unwrap(),
            "--ref-freq-mhz",
            "1",
            "--gm-start-ms",
            "80",
        ])
        .output()
        .unwrap();
    assert_eq!(out_big.status.code(), Some(1));
    assert!(String::from_utf8(out_big.stderr).unwrap().contains("4 MiB"));

    let big_str = String::from_utf8(big_bytes).unwrap();
    let (_, err_stdin) = run_stdin(
        root,
        &[
            "--asta-json",
            "-",
            "--ref-freq-mhz",
            "1",
            "--gm-start-ms",
            "80",
        ],
        &big_str,
        false,
    );
    assert!(err_stdin.contains("4 MiB"), "{err_stdin}");
}

#[test]
fn silicon_codesign_cli_rejects_malformed_non_nominal_f_ref_and_v_swing_mismatch() {
    let work = tempdir().unwrap();
    let root = work.path();
    let raw = real_asta_json();
    let asta_file = root.join("valid.asta.json");
    fs::write(&asta_file, &raw).unwrap();

    let missing_ref = cli(root)
        .args([
            "--asta-json",
            asta_file.to_str().unwrap(),
            "--gm-start-ms",
            "80",
        ])
        .output()
        .unwrap();
    assert_eq!(missing_ref.status.code(), Some(1));
    assert!(
        String::from_utf8(missing_ref.stderr)
            .unwrap()
            .contains("--ref-freq-mhz")
    );

    let missing_gm = cli(root)
        .args([
            "--asta-json",
            asta_file.to_str().unwrap(),
            "--ref-freq-mhz",
            "1",
        ])
        .output()
        .unwrap();
    assert_eq!(missing_gm.status.code(), Some(1));
    assert!(
        String::from_utf8(missing_gm.stderr)
            .unwrap()
            .contains("--gm-start-ms")
    );

    for bad_plane in [
        &[
            "--asta-json",
            asta_file.to_str().unwrap(),
            "--ref-freq-mhz",
            "1",
            "--gm-start-ms",
            "80",
            "--height-um",
            "250",
        ][..],
        &[
            "--asta-json",
            asta_file.to_str().unwrap(),
            "--ref-freq-mhz",
            "1",
            "--gm-start-ms",
            "80",
            "--plane",
            "keepout",
            "--thickness-um",
            "35",
        ][..],
    ] {
        let out = cli(root).args(bad_plane).output().unwrap();
        assert_eq!(out.status.code(), Some(1));
        assert!(
            String::from_utf8(out.stderr)
                .unwrap()
                .contains("--plane solid")
        );
    }

    for bad_v in ["0.2", "1.5", "1.90001"] {
        let out = cli(root)
            .args([
                "--asta-json",
                asta_file.to_str().unwrap(),
                "--ref-freq-mhz",
                "1",
                "--gm-start-ms",
                "80",
                "--v-swing-v",
                bad_v,
            ])
            .output()
            .unwrap();
        assert_eq!(out.status.code(), Some(1), "{bad_v}");
    }
    let mismatch_v = cli(root)
        .args([
            "--asta-json",
            asta_file.to_str().unwrap(),
            "--ref-freq-mhz",
            "1",
            "--gm-start-ms",
            "80",
            "--v-swing-v",
            "1.5",
        ])
        .output()
        .unwrap();
    let err_v = String::from_utf8(mismatch_v.stderr).unwrap();
    assert!(
        err_v.contains("V_ref") && err_v.contains("differs"),
        "{err_v}"
    );

    let custom_500k = real_asta_json_at(Some(500_000.0));
    let (_, err_f) = run_stdin(
        root,
        &[
            "--asta-json",
            "-",
            "--ref-freq-mhz",
            "1",
            "--gm-start-ms",
            "80",
            "--freq-mhz",
            "1",
        ],
        &custom_500k,
        false,
    );
    assert!(err_f.contains("incompatible"), "{err_f}");

    let (ok_500k, _) = run_stdin(
        root,
        &[
            "--asta-json",
            "-",
            "--ref-freq-mhz",
            "0.5",
            "--gm-start-ms",
            "80",
            "--freq-mhz",
            "1",
            "--family",
            "air",
        ],
        &custom_500k,
        true,
    );
    assert_eq!(ok_500k.unwrap()["macro"]["f_ref_hz"], 500_000);

    let dup_raw = raw.replacen("\"passed\":true", "\"passed\":false,\"passed\":true", 1);
    let (_, err_dup) = run_stdin(
        root,
        &[
            "--asta-json",
            "-",
            "--ref-freq-mhz",
            "1",
            "--gm-start-ms",
            "80",
        ],
        &dup_raw,
        false,
    );
    assert!(err_dup.contains("duplicate"), "{err_dup}");

    let mut v: Value = serde_json::from_str(&raw).unwrap();
    v["passed"] = json!(false);
    let (_, err_pass) = run_stdin(
        root,
        &[
            "--asta-json",
            "-",
            "--ref-freq-mhz",
            "1",
            "--gm-start-ms",
            "80",
        ],
        &v.to_string(),
        false,
    );
    assert!(err_pass.contains("passed=false"), "{err_pass}");
}

#[test]
fn silicon_codesign_cli_fails_closed_on_n_macros_zero_lock_timing_and_startup() {
    let work = tempdir().unwrap();
    let root = work.path();
    let raw = real_asta_json();
    let base: Value = serde_json::from_str(&raw).unwrap();

    let huge_cap_raw = real_asta_json_opts(None, 6.0e-12);
    let (_, err_n0) = run_stdin(
        root,
        &[
            "--asta-json",
            "-",
            "--ref-freq-mhz",
            "1",
            "--gm-start-ms",
            "80",
            "--freq-mhz",
            "100",
            "--family",
            "air",
        ],
        &huge_cap_raw,
        false,
    );
    assert!(err_n0.contains("N_macros=0"), "{err_n0}");

    let mut high_dc = base.clone();
    high_dc["balance"]["post_trim_delta_c_over_c"] = json!(0.008);
    let (_, err_lock) = run_stdin(
        root,
        &[
            "--asta-json",
            "-",
            "--ref-freq-mhz",
            "1",
            "--gm-start-ms",
            "80",
            "--freq-mhz",
            "10",
            "--family",
            "air",
            "--plane",
            "keepout",
        ],
        &high_dc.to_string(),
        false,
    );
    assert!(err_lock.contains("FAIL_PHASE_LOCK"), "{err_lock}");

    let mut slow_measured = base;
    slow_measured["corners"][1]["worst_tau_node_s"] = json!(2.25e-8);
    slow_measured["corners"][1]["worst_rc_to_tramp"] = json!(0.09);
    slow_measured["corners"][1]["worst_recovery_slack_s"] = json!(1.824e-7);
    for mhz in ["10", "50", "100"] {
        let (_, err_t) = run_stdin(
            root,
            &[
                "--asta-json",
                "-",
                "--ref-freq-mhz",
                "1",
                "--gm-start-ms",
                "200",
                "--freq-mhz",
                mhz,
                "--family",
                "package",
                "--plane",
                "keepout",
            ],
            &slow_measured.to_string(),
            false,
        );
        assert!(err_t.contains("FAIL_ASTA_TIMING"), "{mhz} MHz: {err_t}");
    }

    let (_, err_start) = run_stdin(
        root,
        &[
            "--asta-json",
            "-",
            "--ref-freq-mhz",
            "1",
            "--gm-start-ms",
            "50",
            "--freq-mhz",
            "1",
            "--family",
            "package",
            "--plane",
            "solid",
        ],
        &raw,
        false,
    );
    assert!(err_start.contains("FAIL_STARTUP_MARGIN"), "{err_start}");
}

#[test]
fn silicon_codesign_cli_cold_parity_exact_plane_um_osc_compat_and_log_lab() {
    let work = tempdir().unwrap();
    let root = work.path();
    let raw = real_asta_json();
    let asta_file = root.join("macro.asta.json");
    fs::write(&asta_file, &raw).unwrap();

    for artifact in [
        "lab_runs.jsonl",
        "lab_cards.jsonl",
        "lab_edges.jsonl",
        "lab.db-wal",
        "lab.db-shm",
        "lab.db-journal",
    ] {
        let p = root.join(artifact);
        fs::write(&p, "{}\n").unwrap();
        let out = cli(root)
            .args([
                "--asta-json",
                asta_file.to_str().unwrap(),
                "--ref-freq-mhz",
                "1",
                "--gm-start-ms",
                "80",
            ])
            .output()
            .unwrap();
        assert_eq!(out.status.code(), Some(1), "{artifact}");
        assert!(
            String::from_utf8(out.stderr).unwrap().contains("rebuild"),
            "{artifact}"
        );
        fs::remove_file(p).unwrap();
    }
    let cards_dir = root.join("cards");
    fs::create_dir(&cards_dir).unwrap();
    fs::write(cards_dir.join("D-ORPHAN.json"), "{}\n").unwrap();
    let out_cards = cli(root)
        .args([
            "--asta-json",
            asta_file.to_str().unwrap(),
            "--ref-freq-mhz",
            "1",
            "--gm-start-ms",
            "80",
        ])
        .output()
        .unwrap();
    assert_eq!(out_cards.status.code(), Some(1));
    assert!(
        String::from_utf8(out_cards.stderr)
            .unwrap()
            .contains("rebuild")
    );
    fs::remove_dir_all(&cards_dir).unwrap();

    for op in ["eq", "lte"] {
        let lab = tempdir().unwrap();
        recant_lab::log_card(
            lab.path(),
            json!({
                "card_id": format!("SC-GM-DYADIC-{op}"),
                "domain": "simulation",
                "kind": "DEAD",
                "title": "Exact dyadic mS boundary for silicon-codesign",
                "summary": "Verify raw token decimal preservation on gm_start_s",
                "reopen_condition": "Increase gm above exact dyadic boundary",
                "measured": {"match_rules": [{"all": [
                    {"field": "mode", "eq": "silicon_codesign"},
                    {"field": "macro_name", "eq": "bitlinear_cli"},
                    {"field": "node", "eq": "gf180"},
                    {"field": "coil_family", "eq": "Package"},
                    {"field": "plane", "eq": "keepout"},
                    {"field": "f_target_hz", "eq": 10000000},
                    {"field": "corner", "eq": "TT"},
                    {"field": "gm_start_s", op: "0.045001447200775146484375".parse::<f64>().unwrap()}
                ]}]}
            }),
            None,
        )
        .unwrap();
        let out = cli(root)
            .args([
                "--asta-json",
                asta_file.to_str().unwrap(),
                "--ref-freq-mhz",
                "1",
                "--gm-start-ms",
                "45.001447200775146484375",
                "--freq-mhz",
                "10",
                "--family",
                "package",
                "--plane",
                "keepout",
                "--lab-root",
                lab.path().to_str().unwrap(),
            ])
            .output()
            .unwrap();
        assert_eq!(out.status.code(), Some(1), "{op}");
        assert!(
            String::from_utf8(out.stderr).unwrap().contains("blocked"),
            "{op}"
        );
        let cleared = cli(root)
            .args([
                "--asta-json",
                asta_file.to_str().unwrap(),
                "--ref-freq-mhz",
                "1",
                "--gm-start-ms",
                "46",
                "--freq-mhz",
                "10",
                "--family",
                "package",
                "--plane",
                "keepout",
                "--lab-root",
                lab.path().to_str().unwrap(),
            ])
            .output()
            .unwrap();
        assert!(
            cleared.status.success(),
            "above boundary should clear {op}: {}",
            String::from_utf8_lossy(&cleared.stderr)
        );
    }

    for &(h_str, t_str) in &[
        ("123", "16.1"),
        ("246", "35"),
        ("249", "35"),
        ("251", "35"),
        ("255", "35"),
    ] {
        let h_val: f64 = h_str.parse().unwrap();
        let t_val: f64 = t_str.parse().unwrap();
        for op in ["eq", "lte", "gte"] {
            let plane_lab = tempdir().unwrap();
            recant_lab::log_card(
                plane_lab.path(),
                json!({
                    "card_id": format!("SC-PLANE-{h_str}-{op}"),
                    "domain": "simulation",
                    "kind": "DEAD",
                    "title": "Exact height_um and thickness_um boundary",
                    "summary": "Verify zero round-trip drift on solid plane microns",
                    "reopen_condition": "Change copper plane separation or thickness",
                    "measured": {"match_rules": [{"all": [
                        {"field": "mode", "eq": "silicon_codesign"},
                        {"field": "plane", "eq": "solid"},
                        {"field": "plane_height_um", op: h_val},
                        {"field": "plane_thickness_um", op: t_val}
                    ]}]}
                }),
                None,
            )
            .unwrap();
            let out = cli(root)
                .args([
                    "--asta-json",
                    asta_file.to_str().unwrap(),
                    "--ref-freq-mhz",
                    "1",
                    "--gm-start-ms",
                    "250",
                    "--freq-mhz",
                    "10",
                    "--family",
                    "package",
                    "--plane",
                    "solid",
                    "--height-um",
                    h_str,
                    "--thickness-um",
                    t_str,
                    "--lab-root",
                    plane_lab.path().to_str().unwrap(),
                ])
                .output()
                .unwrap();
            assert_eq!(out.status.code(), Some(1), "{h_str} {t_str} {op}");
            assert!(
                String::from_utf8(out.stderr).unwrap().contains("blocked"),
                "{h_str} {t_str} {op}"
            );
        }
    }

    let osc_lab = tempdir().unwrap();
    recant_lab::log_card(
        osc_lab.path(),
        json!({
            "card_id": "OSC-COMPAT-DEAD",
            "domain": "simulation",
            "kind": "DEAD",
            "title": "osc-screen DEAD card blocks silicon-codesign",
            "summary": "Verify normalized node, phases, n_cores, and osc_screen mode compatibility",
            "reopen_condition": "Raise startup transconductance above 80 mS",
            "measured": {"match_rules": [{"all": [
                {"field": "mode", "eq": "osc_screen"},
                {"field": "node", "eq": "gf180"},
                {"field": "phases", "eq": 4},
                {"field": "n_cores", "gte": 1},
                {"field": "corner", "eq": "SS"},
                {"field": "gm_start_s", "lte": 0.07}
            ]}]}
        }),
        None,
    )
    .unwrap();
    let blocked_osc = cli(root)
        .args([
            "--asta-json",
            asta_file.to_str().unwrap(),
            "--ref-freq-mhz",
            "1",
            "--gm-start-ms",
            "80",
            "--freq-mhz",
            "10",
            "--family",
            "package",
            "--plane",
            "keepout",
            "--lab-root",
            osc_lab.path().to_str().unwrap(),
        ])
        .output()
        .unwrap();
    assert_eq!(blocked_osc.status.code(), Some(1));
    assert!(
        String::from_utf8(blocked_osc.stderr)
            .unwrap()
            .contains("corner SS")
    );

    let log_dir = tempdir().unwrap();
    let first = cli(root)
        .args([
            "--asta-json",
            asta_file.to_str().unwrap(),
            "--ref-freq-mhz",
            "1",
            "--gm-start-ms",
            "80",
            "--freq-mhz",
            "10",
            "--family",
            "package",
            "--plane",
            "keepout",
            "--lab-root",
            log_dir.path().to_str().unwrap(),
            "--log-lab",
        ])
        .output()
        .unwrap();
    assert!(
        first.status.success(),
        "{}",
        String::from_utf8_lossy(&first.stderr)
    );
    let rep1: Value = serde_json::from_slice(&first.stdout).unwrap();
    let run_id = rep1["lab_logged"]["run_id"].as_str().unwrap().to_owned();
    assert_eq!(rep1["lab_logged"]["changed"], true);

    let queried = recant_lab::query(log_dir.path(), &recant_lab::Filters::default()).unwrap();
    let runs = queried["runs"].as_array().unwrap();
    assert_eq!(runs.len(), 1);
    assert_eq!(runs[0]["run_id"], run_id);
    assert_eq!(runs[0]["verdict"], "PASS");
    assert_eq!(runs[0]["pdk"], "gf180");

    let second = cli(root)
        .args([
            "--asta-json",
            asta_file.to_str().unwrap(),
            "--ref-freq-mhz",
            "1",
            "--gm-start-ms",
            "80",
            "--freq-mhz",
            "10",
            "--family",
            "package",
            "--plane",
            "keepout",
            "--lab-root",
            log_dir.path().to_str().unwrap(),
            "--log-lab",
        ])
        .output()
        .unwrap();
    assert!(second.status.success());
    let rep2: Value = serde_json::from_slice(&second.stdout).unwrap();
    assert_eq!(rep2["lab_logged"]["run_id"], run_id);
    assert_eq!(rep2["lab_logged"]["changed"], false);

    let fail_dir = tempdir().unwrap();
    recant_lab::log_run(
        fail_dir.path(),
        json!({
            "run_id": run_id,
            "domain": "simulation",
            "verdict": "FAIL",
            "params": {"mode": "silicon_codesign", "marker": "prior_fail_same_id"}
        }),
        &[],
        None,
    )
    .unwrap();
    let weaken = cli(root)
        .args([
            "--asta-json",
            asta_file.to_str().unwrap(),
            "--ref-freq-mhz",
            "1",
            "--gm-start-ms",
            "80",
            "--freq-mhz",
            "10",
            "--family",
            "package",
            "--plane",
            "keepout",
            "--lab-root",
            fail_dir.path().to_str().unwrap(),
            "--log-lab",
        ])
        .output()
        .unwrap();
    assert_eq!(weaken.status.code(), Some(1));
    assert!(
        String::from_utf8(weaken.stderr)
            .unwrap()
            .contains("refusing to log")
    );
}

#[test]
fn silicon_codesign_remains_a_valid_workspace_name() {
    let work = tempdir().unwrap();
    let root = work.path();
    fs::create_dir(root.join("silicon-codesign")).unwrap();
    let out = Command::new(env!("CARGO_BIN_EXE_recant-pss"))
        .current_dir(root)
        .args(["silicon-codesign", "fredkin", "--steps", "1"])
        .output()
        .unwrap();
    assert_eq!(out.status.code(), Some(1));
    assert!(
        String::from_utf8(out.stderr)
            .unwrap()
            .contains("invalid voltage, steps, seeds or device count")
    );
}
