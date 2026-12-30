#![doc = "Exercise the osc-screen autonomous LC oscillator screener CLI and lab gates."]
use serde_json::{Value, json};
use std::{
    fs,
    io::Write,
    path::Path,
    process::{Command, Stdio},
};
use tempfile::tempdir;

fn cli(root: &Path) -> Command {
    let mut cmd = Command::new(env!("CARGO_BIN_EXE_recant-pss"));
    cmd.current_dir(root).arg("osc-screen");
    cmd
}

fn run_raw_spec(
    root: &Path,
    args: &[&str],
    body: &str,
    expect_ok: bool,
) -> (Option<Value>, String) {
    let mut cmd = cli(root);
    cmd.args(args)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    let mut child = cmd.spawn().unwrap();
    child
        .stdin
        .take()
        .unwrap()
        .write_all(body.as_bytes())
        .unwrap();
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

fn run_spec(root: &Path, args: &[&str], body: &Value, expect_ok: bool) -> (Option<Value>, String) {
    run_raw_spec(root, args, &body.to_string(), expect_ok)
}

fn valid_spec(f_hz: u64, gm_start_s: f64) -> Value {
    let l = 153.606e-9;
    let c = 1.0 / ((std::f64::consts::TAU * f_hz as f64).powi(2) * l);
    let c_core = 0.25 * c;
    json!({
        "node": "gf180",
        "family": "Package",
        "plane": "keepout",
        "tank": {
            "l_eff_h": l,
            "c_total_f": c,
            "q_eff": 40.0,
            "f_target_hz": f_hz,
            "phases": 4,
            "n_cores": 1000
        },
        "corners": [
            {
                "corner": "TT",
                "temp_c": 27,
                "r_on_eff_ohm": 0.25,
                "c_core_f": c_core,
                "v_swing_v": 1.9,
                "gm_start_s": gm_start_s,
                "i_leak_a": 8.7e-6
            },
            {
                "corner": "SS",
                "temp_c": -40,
                "r_on_eff_ohm": 0.34,
                "c_core_f": c_core * 0.97,
                "v_swing_v": 1.9,
                "gm_start_s": gm_start_s * 0.78,
                "i_leak_a": 4.1e-6
            },
            {
                "corner": "FF",
                "temp_c": 125,
                "r_on_eff_ohm": 0.19,
                "c_core_f": c_core * 1.04,
                "v_swing_v": 1.9,
                "gm_start_s": gm_start_s * 1.18,
                "i_leak_a": 9.21e-5
            }
        ]
    })
}

#[test]
fn osc_screen_cli_help_spec_and_fail_closed_startup_margin() {
    let work = tempdir().unwrap();
    let root = work.path();
    let help = cli(root).arg("--help").output().unwrap();
    assert!(help.status.success());
    let text = String::from_utf8(help.stdout).unwrap();
    assert!(
        text.contains("recant-pss osc-screen")
            && text.contains("M_start < 1.5")
            && text.contains("--gm-start-ms")
    );

    let (ok_val, _) = run_spec(root, &["--spec", "-"], &valid_spec(10_000_000, 0.08), true);
    let rep = ok_val.unwrap();
    assert_eq!(rep["schema_version"], "recant.osc_screen.v1");
    assert_eq!(rep["f_target_hz"], 10_000_000);
    assert_eq!(rep["gm_start_s"], 0.08);
    assert_eq!(rep["gm_source"], "explicit_spec");
    assert!(
        rep["freq_pull_model"]
            .as_str()
            .unwrap()
            .contains("linear_small_signal")
    );
    assert_eq!(rep["startup_passed"], true);
    assert_eq!(rep["corners"].as_array().unwrap().len(), 3);

    let (_, err) = run_spec(
        root,
        &["--spec", "-"],
        &valid_spec(10_000_000, 0.002),
        false,
    );
    assert!(
        err.contains("failed closed") && err.contains("M_start"),
        "{err}"
    );
}

#[test]
fn osc_screen_cli_strict_json_rejects_unknown_malformed_and_fractional_hz() {
    let work = tempdir().unwrap();
    let root = work.path();

    let mut unknown_root = valid_spec(10_000_000, 0.08);
    unknown_root["extra_key"] = json!(1);
    let (_, err) = run_spec(root, &["--spec", "-"], &unknown_root, false);
    assert!(err.contains("unknown field"), "{err}");

    let mut unknown_tank = valid_spec(10_000_000, 0.08);
    unknown_tank["tank"]["q_ef"] = json!(40.0);
    let (_, err) = run_spec(root, &["--spec", "-"], &unknown_tank, false);
    assert!(err.contains("unknown field"), "{err}");

    let mut unknown_corner = valid_spec(10_000_000, 0.08);
    unknown_corner["corners"][0]["typo"] = json!(1);
    let (_, err) = run_spec(root, &["--spec", "-"], &unknown_corner, false);
    assert!(err.contains("unknown field"), "{err}");

    for bad_n_cores in [json!(-5), json!(0), json!(1.5), json!("1000"), Value::Null] {
        let mut s = valid_spec(10_000_000, 0.08);
        s["tank"]["n_cores"] = bad_n_cores;
        run_spec(root, &["--spec", "-"], &s, false);
    }

    for bad_hz in [
        json!(10_000_000.4),
        json!(0),
        json!(-10),
        json!("10000000"),
        json!(9_007_199_254_740_993_u64),
    ] {
        let mut s = valid_spec(10_000_000, 0.08);
        s["tank"]["f_target_hz"] = bad_hz;
        run_spec(root, &["--spec", "-"], &s, false);
    }

    for (key, bad_val) in [
        ("node", json!("bogus")),
        ("node", json!(123)),
        ("family", json!("bogus")),
        ("family", json!("chip")),
        ("family", json!(123)),
        ("plane", json!("thin")),
        ("plane", json!(123)),
    ] {
        let mut s = valid_spec(10_000_000, 0.08);
        s[key] = bad_val;
        run_spec(root, &["--spec", "-"], &s, false);
    }

    let mut missing_gm = valid_spec(10_000_000, 0.08);
    missing_gm["corners"][0]
        .as_object_mut()
        .unwrap()
        .remove("gm_start_s");
    run_spec(root, &["--spec", "-"], &missing_gm, false);

    for (key, bad_val) in [("family", Value::Null), ("plane", Value::Null)] {
        let mut s = valid_spec(10_000_000, 0.08);
        s[key] = bad_val;
        run_spec(root, &["--spec", "-"], &s, false);
    }
    for key in ["family", "plane"] {
        let mut s = valid_spec(10_000_000, 0.08);
        s.as_object_mut().unwrap().remove(key);
        run_spec(root, &["--spec", "-"], &s, false);
    }

    let valid = valid_spec(10_000_000, 0.08);
    let tank_arr = json!([153.606e-9, 1.649e-9, 40.0, 10_000_000, 4, 1000]);
    let corner_arr = json!(["TT", 27, 0.25, 4.12e-10, 1.9, 0.08, 8.7e-6]);
    let root_arr = json!([
        "gf180",
        "Package",
        "keepout",
        valid["tank"],
        valid["corners"]
    ]);
    run_spec(root, &["--spec", "-"], &root_arr, false);
    let mut bad_tank = valid.clone();
    bad_tank["tank"] = tank_arr;
    run_spec(root, &["--spec", "-"], &bad_tank, false);
    let mut bad_corner = valid;
    bad_corner["corners"][0] = corner_arr;
    run_spec(root, &["--spec", "-"], &bad_corner, false);
}

#[test]
fn osc_screen_cli_exact_unit_conversion_hits_dead_rule_boundaries() {
    let work = tempdir().unwrap();
    let root = work.path();

    let lab_gm = tempdir().unwrap();
    recant_lab::log_card(
        lab_gm.path(),
        json!({
            "card_id": "OSC-GM51-EQ",
            "domain": "simulation",
            "kind": "DEAD",
            "title": "Exact 51 mS boundary check",
            "summary": "Ensure mS to S conversion hits exact 0.051 boundary",
            "reopen_condition": "Increase gm above 51 mS",
            "measured": {"match_rules": [{"all": [
                {"field": "mode", "eq": "osc_screen"},
                {"field": "corner", "eq": "TT"},
                {"field": "gm_start_s", "lte": 0.051},
                {"field": "gm_start_s", "eq": 0.051}
            ]}]}
        }),
        None,
    )
    .unwrap();
    let out_cli_gm = cli(root)
        .args([
            "--freq-mhz",
            "10",
            "--family",
            "package",
            "--plane",
            "keepout",
            "--node",
            "gf180",
            "--gm-start-ms",
            "51",
            "--lab-root",
            lab_gm.path().to_str().unwrap(),
        ])
        .output()
        .unwrap();
    assert_eq!(out_cli_gm.status.code(), Some(1));
    assert!(
        String::from_utf8(out_cli_gm.stderr)
            .unwrap()
            .contains("blocked")
    );

    let lab_lc = tempdir().unwrap();
    recant_lab::log_card(
        lab_lc.path(),
        json!({
            "card_id": "OSC-L61-C1000",
            "domain": "simulation",
            "kind": "DEAD",
            "title": "Exact L=61nH and C=1000pF boundary check",
            "summary": "Ensure H->nH and F->pF conversions hit exact decimal boundaries",
            "reopen_condition": "Use larger inductance or capacitance",
            "measured": {"match_rules": [{"all": [
                {"field": "mode", "eq": "osc_screen"},
                {"field": "l_eff_nh", "lte": 61.0},
                {"field": "c_total_pf", "lte": 1000.0}
            ]}]}
        }),
        None,
    )
    .unwrap();
    let mut lc_spec = valid_spec(20_000_000, 0.25);
    lc_spec["tank"]["l_eff_h"] = json!(61e-9);
    lc_spec["tank"]["c_total_f"] = json!(1e-9);
    for c in lc_spec["corners"].as_array_mut().unwrap() {
        c["c_core_f"] = json!(2.5e-10);
    }
    let (_, err_lc) = run_spec(
        root,
        &["--spec", "-", "--lab-root", lab_lc.path().to_str().unwrap()],
        &lc_spec,
        false,
    );
    assert!(err_lc.contains("blocked"), "{err_lc}");

    for op in ["eq", "lte"] {
        let lab_exact_gm = tempdir().unwrap();
        recant_lab::log_card(
            lab_exact_gm.path(),
            json!({
                "card_id": format!("OSC-GM-DYADIC-{op}"),
                "domain": "simulation",
                "kind": "DEAD",
                "title": "Exact dyadic mS boundary",
                "summary": "Preserve full supplied CLI decimal digits",
                "reopen_condition": "Increase gm above boundary",
                "measured": {"match_rules": [{"all": [
                    {"field": "mode", "eq": "osc_screen"},
                    {"field": "corner", "eq": "TT"},
                    {"field": "gm_start_s", op: "0.045001447200775146484375".parse::<f64>().unwrap()}
                ]}]}
            }),
            None,
        )
        .unwrap();
        let out = cli(root)
            .args([
                "--freq-mhz",
                "10",
                "--family",
                "package",
                "--plane",
                "keepout",
                "--node",
                "gf180",
                "--gm-start-ms",
                "45.001447200775146484375",
                "--lab-root",
                lab_exact_gm.path().to_str().unwrap(),
            ])
            .output()
            .unwrap();
        assert_eq!(out.status.code(), Some(1), "gm {op}");
        assert!(
            String::from_utf8(out.stderr).unwrap().contains("blocked"),
            "gm {op}"
        );

        let lab_exact_l = tempdir().unwrap();
        recant_lab::log_card(
            lab_exact_l.path(),
            json!({
                "card_id": format!("OSC-L-DYADIC-{op}"),
                "domain": "simulation",
                "kind": "DEAD",
                "title": "Exact dyadic H->nH boundary",
                "summary": "Preserve full supplied JSON decimal digits for l_eff_h",
                "reopen_condition": "Increase inductance above boundary",
                "measured": {"match_rules": [{"all": [
                    {"field": "mode", "eq": "osc_screen"},
                    {"field": "corner", "eq": "TT"},
                    {"field": "l_eff_nh", op: 59.604644775390625_f64}
                ]}]}
            }),
            None,
        )
        .unwrap();
        let raw_l_spec = r#"{
            "node": "gf180",
            "family": "Package",
            "plane": "keepout",
            "tank": {
                "\u006c_eff_h": 5.9604644775390625e-8,
                "c_total_f": 1.0e-9,
                "q_eff": 40.0,
                "f_target_hz": 20000000,
                "phases": 4,
                "n_cores": 1000
            },
            "corners": [
                {"corner": "TT", "temp_c": 27, "r_on_eff_ohm": 0.25, "c_core_f": 2.5e-10, "v_swing_v": 1.9, "gm_start_s": 0.25, "i_leak_a": 8.7e-6},
                {"corner": "SS", "temp_c": -40, "r_on_eff_ohm": 0.34, "c_core_f": 2.4e-10, "v_swing_v": 1.9, "gm_start_s": 0.195, "i_leak_a": 4.1e-6},
                {"corner": "FF", "temp_c": 125, "r_on_eff_ohm": 0.19, "c_core_f": 2.6e-10, "v_swing_v": 1.9, "gm_start_s": 0.295, "i_leak_a": 9.21e-5}
            ]
        }"#;
        let (_, err_l) = run_raw_spec(
            root,
            &[
                "--spec",
                "-",
                "--lab-root",
                lab_exact_l.path().to_str().unwrap(),
            ],
            raw_l_spec,
            false,
        );
        assert!(err_l.contains("blocked"), "l {op}: {err_l}");

        let lab_exact_c = tempdir().unwrap();
        recant_lab::log_card(
            lab_exact_c.path(),
            json!({
                "card_id": format!("OSC-C-DYADIC-{op}"),
                "domain": "simulation",
                "kind": "DEAD",
                "title": "Exact dyadic F->pF boundary",
                "summary": "Preserve full supplied JSON decimal digits for c_total_f",
                "reopen_condition": "Increase capacitance above boundary",
                "measured": {"match_rules": [{"all": [
                    {"field": "mode", "eq": "osc_screen"},
                    {"field": "corner", "eq": "TT"},
                    {"field": "c_total_pf", op: "989.5302355289459228515625".parse::<f64>().unwrap()}
                ]}]}
            }),
            None,
        )
        .unwrap();
        let raw_c_spec = r#"{
            "node": "gf180",
            "family": "Package",
            "plane": "keepout",
            "tank": {
                "l_eff_h": 6.1e-8,
                "c_total_f": 9.895302355289459228515625e-10,
                "q_eff": 40.0,
                "f_target_hz": 20000000,
                "phases": 4,
                "n_cores": 1000
            },
            "corners": [
                {"corner": "TT", "temp_c": 27, "r_on_eff_ohm": 0.25, "c_core_f": 2.5e-10, "v_swing_v": 1.9, "gm_start_s": 0.25, "i_leak_a": 8.7e-6},
                {"corner": "SS", "temp_c": -40, "r_on_eff_ohm": 0.34, "c_core_f": 2.4e-10, "v_swing_v": 1.9, "gm_start_s": 0.195, "i_leak_a": 4.1e-6},
                {"corner": "FF", "temp_c": 125, "r_on_eff_ohm": 0.19, "c_core_f": 2.6e-10, "v_swing_v": 1.9, "gm_start_s": 0.295, "i_leak_a": 9.21e-5}
            ]
        }"#;
        let (_, err_c) = run_raw_spec(
            root,
            &[
                "--spec",
                "-",
                "--lab-root",
                lab_exact_c.path().to_str().unwrap(),
            ],
            raw_c_spec,
            false,
        );
        assert!(err_c.contains("blocked"), "c {op}: {err_c}");
    }
}

#[test]
fn osc_screen_cli_lab_gates_normalization_and_electrical_identity() {
    let work = tempdir().unwrap();
    let root = work.path();
    let spec = valid_spec(16_100_000, 0.08);
    let (_, err) = run_spec(root, &["--spec", "-", "--lab-root", "."], &spec, false);
    assert!(err.contains("lab screening failed"), "{err}");

    for mirror in ["lab_runs.jsonl", "lab_cards.jsonl"] {
        let path = root.join(mirror);
        fs::write(&path, "{}\n").unwrap();
        let (_, err) = run_spec(root, &["--spec", "-"], &spec, false);
        assert!(err.contains("rebuild"), "{err}");
        fs::remove_file(path).unwrap();
    }
    fs::write(root.join("lab.db"), "corrupt").unwrap();
    let (_, err) = run_spec(root, &["--spec", "-"], &spec, false);
    assert!(err.contains("lab screening failed"), "{err}");
    fs::remove_file(root.join("lab.db")).unwrap();

    let lab = tempdir().unwrap();
    recant_lab::log_card(
        lab.path(),
        json!({
            "card_id": "OSC-16P1-GM80",
            "domain": "simulation",
            "kind": "DEAD",
            "title": "Block 16.1 MHz at 80 mS on gf180",
            "summary": "Exact integer Hz, normalized node and gm gate",
            "reopen_condition": "Increase startup transconductance above 80 mS",
            "measured": {"match_rules": [{"all": [
                {"field": "mode", "eq": "osc_screen"},
                {"field": "node", "eq": "gf180"},
                {"field": "f_target_hz", "eq": 16100000},
                {"field": "gm_start_s", "lte": 0.08}
            ]}]}
        }),
        None,
    )
    .unwrap();
    let lab_str = lab.path().to_str().unwrap();

    let mut alias_spec = valid_spec(16_100_000, 0.08);
    alias_spec["node"] = json!("gf180mcu");
    let (_, err) = run_spec(
        root,
        &["--spec", "-", "--lab-root", lab_str],
        &alias_spec,
        false,
    );
    assert!(err.contains("blocked"), "{err}");

    let (ok_gm, _) = run_spec(
        root,
        &["--spec", "-", "--lab-root", lab_str],
        &valid_spec(16_100_000, 0.16),
        true,
    );
    let rep_gm = ok_gm.unwrap();
    assert_eq!(rep_gm["node"], "gf180");
    assert_eq!(rep_gm["gm_start_s"], 0.16);
}

#[test]
fn osc_screen_cli_calibrated_requires_gm_guards_plane_flags_and_fails_one_mhz_solid_at_50ms() {
    let work = tempdir().unwrap();
    let root = work.path();

    let missing_gm = cli(root)
        .args(["--freq-mhz", "10", "--family", "package"])
        .output()
        .unwrap();
    assert_eq!(missing_gm.status.code(), Some(1));
    assert!(
        String::from_utf8(missing_gm.stderr)
            .unwrap()
            .contains("--gm-start-ms")
    );

    for bad_plane_args in [
        &[
            "--gm-start-ms",
            "50",
            "--plane",
            "keepout",
            "--height-um",
            "250",
        ][..],
        &[
            "--gm-start-ms",
            "50",
            "--plane",
            "keepout",
            "--thickness-um",
            "35",
        ][..],
        &[
            "--gm-start-ms",
            "50",
            "--plane",
            "keepout",
            "--height-um",
            "NaN",
        ][..],
        &[
            "--gm-start-ms",
            "50",
            "--plane",
            "keepout",
            "--thickness-um",
            "0",
        ][..],
        &["--gm-start-ms", "50", "--height-um", "250"][..],
    ] {
        let out = cli(root).args(bad_plane_args).output().unwrap();
        assert_eq!(out.status.code(), Some(1), "{bad_plane_args:?}");
        assert!(
            String::from_utf8(out.stderr)
                .unwrap()
                .contains("--plane solid")
        );
    }

    let frac = cli(root)
        .args(["--gm-start-ms", "50", "--freq-mhz", "10.0000004"])
        .output()
        .unwrap();
    assert_eq!(frac.status.code(), Some(1));
    assert!(
        String::from_utf8(frac.stderr)
            .unwrap()
            .contains("exact integer Hz")
    );

    let fail_1m = cli(root)
        .args([
            "--freq-mhz",
            "1",
            "--family",
            "package",
            "--plane",
            "solid",
            "--node",
            "gf180mcu",
            "--gm-start-ms",
            "50",
        ])
        .output()
        .unwrap();
    assert_eq!(fail_1m.status.code(), Some(1));
    let err_1m = String::from_utf8(fail_1m.stderr).unwrap();
    assert!(
        err_1m.contains("failed closed") && err_1m.contains("M_start"),
        "{err_1m}"
    );

    let pass_1m = cli(root)
        .args([
            "--freq-mhz",
            "1",
            "--family",
            "package",
            "--plane",
            "solid",
            "--node",
            "gf180mcu",
            "--gm-start-ms",
            "2500",
        ])
        .output()
        .unwrap();
    assert!(
        pass_1m.status.success(),
        "{}",
        String::from_utf8_lossy(&pass_1m.stderr)
    );
    let rep_1m: Value = serde_json::from_slice(&pass_1m.stdout).unwrap();
    assert_eq!(rep_1m["node"], "gf180");
    assert_eq!(rep_1m["f_target_hz"], 1_000_000);
    assert_eq!(rep_1m["plane"], "solid");
    assert_eq!(rep_1m["gm_start_s"], 2.5);
    assert_eq!(rep_1m["gm_source"], "explicit_cli_gm_start_ms");
    assert_eq!(rep_1m["startup_passed"], true);
    assert_eq!(rep_1m["low_q_collapse_risk"], true);
    let reasons = rep_1m["collapse_reasons"].as_array().unwrap();
    assert!(
        reasons.iter().any(|r| {
            let s = r.as_str().unwrap_or("");
            s.contains("nonlinear harmonic pull unmodeled below Q 5")
        }),
        "{reasons:?}"
    );
    assert!(
        reasons
            .iter()
            .all(|r| !r.as_str().unwrap_or("").contains("linear pull unmodeled")),
        "{reasons:?}"
    );

    let out22 = cli(root)
        .args([
            "--freq-mhz",
            "50",
            "--family",
            "package",
            "--plane",
            "keepout",
            "--node",
            "22nm",
            "--gm-start-ms",
            "20",
        ])
        .output()
        .unwrap();
    assert!(
        out22.status.success(),
        "{}",
        String::from_utf8_lossy(&out22.stderr)
    );
    let rep22: Value = serde_json::from_slice(&out22.stdout).unwrap();
    assert_eq!(rep22["node"], "gf22fdx");
    assert_eq!(rep22["f_target_hz"], 50_000_000);
    assert_eq!(rep22["load_provenance"], "[I] ANALYTICAL_ESTIMATE_22FDX");
    assert_eq!(rep22["startup_passed"], true);
}

#[cfg(unix)]
#[test]
fn osc_screen_cli_rejects_fifo_and_directory_without_blocking() {
    let work = tempdir().unwrap();
    let root = work.path();
    let fifo = root.join("spec.fifo");
    let mk = Command::new("mkfifo").arg(&fifo).status().unwrap();
    assert!(mk.success());

    let out_fifo = cli(root).arg("--spec").arg(&fifo).output().unwrap();
    assert_eq!(out_fifo.status.code(), Some(1));
    assert!(out_fifo.stdout.is_empty());
    let err_fifo = String::from_utf8(out_fifo.stderr).unwrap();
    assert!(err_fifo.contains("regular file"), "{err_fifo}");

    let out_dir = cli(root).arg("--spec").arg(root).output().unwrap();
    assert_eq!(out_dir.status.code(), Some(1));
    assert!(
        String::from_utf8(out_dir.stderr)
            .unwrap()
            .contains("regular file")
    );
}

#[test]
fn osc_screen_remains_a_valid_workspace_name() {
    let work = tempdir().unwrap();
    let root = work.path();
    fs::create_dir(root.join("osc-screen")).unwrap();
    let out = Command::new(env!("CARGO_BIN_EXE_recant-pss"))
        .current_dir(root)
        .args(["osc-screen", "fredkin", "--steps", "1"])
        .output()
        .unwrap();
    assert_eq!(out.status.code(), Some(1));
    assert!(
        String::from_utf8(out.stderr)
            .unwrap()
            .contains("invalid voltage, steps, seeds or device count")
    );
}
