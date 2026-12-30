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

fn run_spec(root: &Path, args: &[&str], body: &Value, expect_ok: bool) -> (Option<Value>, String) {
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
        .write_all(body.to_string().as_bytes())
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

fn valid_spec(f_hz: f64, gm_start: f64) -> Value {
    let l = 153.606e-9;
    let c = 1.0 / ((std::f64::consts::TAU * f_hz).powi(2) * l);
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
                "g_m_start_s": gm_start,
                "i_leak_a": 2.2e-6
            },
            {
                "corner": "SS",
                "temp_c": -40,
                "r_on_eff_ohm": 0.34,
                "c_core_f": c_core * 1.04,
                "v_swing_v": 1.9,
                "g_m_start_s": gm_start * 0.78,
                "i_leak_a": 0.55e-6
            },
            {
                "corner": "FF",
                "temp_c": 125,
                "r_on_eff_ohm": 0.19,
                "c_core_f": c_core * 0.96,
                "v_swing_v": 1.9,
                "g_m_start_s": gm_start * 1.18,
                "i_leak_a": 1.4e-4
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
    assert!(text.contains("recant-pss osc-screen") && text.contains("M_start < 1.5"));

    let (ok_val, _) = run_spec(root, &["--spec", "-"], &valid_spec(10e6, 0.08), true);
    let rep = ok_val.unwrap();
    assert_eq!(rep["schema_version"], "recant.osc_screen.v1");
    assert_eq!(rep["f_target_hz"], 10_000_000);
    assert_eq!(rep["startup_passed"], true);
    assert_eq!(rep["corners"].as_array().unwrap().len(), 3);

    let (_, err) = run_spec(root, &["--spec", "-"], &valid_spec(10e6, 0.002), false);
    assert!(
        err.contains("failed closed") && err.contains("M_start"),
        "{err}"
    );
}

#[test]
fn osc_screen_cli_lab_gates_and_exact_integer_hz() {
    let work = tempdir().unwrap();
    let root = work.path();
    let spec = valid_spec(16_100_000.0, 0.08);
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
            "card_id": "OSC-16P1",
            "domain": "simulation",
            "kind": "DEAD",
            "title": "Block 16.1 MHz",
            "summary": "Exact integer Hz gate",
            "reopen_condition": "Retune tank resonator",
            "measured": {"match_rules": [{"all": [
                {"field": "mode", "eq": "osc_screen"},
                {"field": "f_hz", "eq": 16100000}
            ]}]}
        }),
        None,
    )
    .unwrap();
    let lab_str = lab.path().to_str().unwrap();
    let (_, err) = run_spec(root, &["--spec", "-", "--lab-root", lab_str], &spec, false);
    assert!(err.contains("blocked"), "{err}");

    let (ok_val, _) = run_spec(
        root,
        &["--spec", "-", "--lab-root", lab_str],
        &valid_spec(16_200_000.0, 0.08),
        true,
    );
    assert_eq!(ok_val.unwrap()["f_target_hz"], 16_200_000);
}

#[test]
fn osc_screen_cli_calibrated_one_mhz_solid_package_and_22nm() {
    let work = tempdir().unwrap();
    let root = work.path();
    let out = cli(root)
        .args([
            "--freq-mhz",
            "1",
            "--family",
            "package",
            "--plane",
            "solid",
            "--node",
            "gf180",
        ])
        .output()
        .unwrap();
    assert!(
        out.status.success(),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
    let rep: Value = serde_json::from_slice(&out.stdout).unwrap();
    assert_eq!(rep["f_target_hz"], 1_000_000);
    assert_eq!(rep["plane"], "solid");
    assert_eq!(rep["startup_passed"], true);
    assert!(rep["min_startup_margin"].as_f64().unwrap() >= 1.5);

    let out22 = cli(root)
        .args([
            "--freq-mhz",
            "50",
            "--family",
            "package",
            "--plane",
            "keepout",
            "--node",
            "gf22fdx",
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
    assert_eq!(rep22["startup_passed"], true);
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
