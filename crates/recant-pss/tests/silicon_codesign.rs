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

fn real_asta_json() -> String {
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
        c_clk_f: 2.0e-12,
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
    let cfg = AstaConfig::for_node(TechNode::Gf180Mcu5Lm9k);
    let rep = run_asta(&net, &lib, &rc, &cfg).unwrap();
    assert!(rep.passed, "{:?}", rep.violations);
    asta_to_json(&rep)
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
fn silicon_codesign_cli_help_real_asta_file_stdin_and_solid_plane() {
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
            "--gm-start-ms",
            "80",
            "--freq-mhz",
            "10",
            "--family",
            "package",
            "--plane",
            "keepout",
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
            "--gm-start-ms",
            "80",
            "--freq-mhz",
            "10",
            "--family",
            "package",
            "--plane",
            "keepout",
        ],
        &asta_str,
        true,
    );
    assert_eq!(rep_file, rep_stdin.unwrap());
    assert_eq!(rep_file["schema_version"], "recant.silicon_codesign.v1");
    assert_eq!(rep_file["macro"]["name"], "bitlinear_cli");
    assert_eq!(rep_file["macro"]["node"], "gf180mcu_5lm_9k");
    assert_eq!(rep_file["f_target_hz"], 10_000_000);
    assert_eq!(rep_file["lock_passed"], true);
    assert_eq!(rep_file["startup_passed"], true);
    assert_eq!(rep_file["passed"], true);
    assert!(rep_file["n_macros"].as_u64().unwrap() > 0);
    assert_eq!(rep_file["coil"]["r_plane_ohm"], 0.0);
    assert_eq!(rep_file["corners"].as_array().unwrap().len(), 3);
    for c in rep_file["corners"].as_array().unwrap() {
        let dyn_e = c["e_macro_dynamic_fj"].as_f64().unwrap();
        let leak_e = c["e_macro_leakage_fj"].as_f64().unwrap();
        let tank_e = c["e_tank_per_macro_fj"].as_f64().unwrap();
        let tot_e = c["e_total_per_macro_fj"].as_f64().unwrap();
        assert!(((dyn_e + leak_e + tank_e) / tot_e - 1.0).abs() < 1e-12);
    }

    let out_solid = cli(root)
        .args([
            "--asta-json",
            asta_file.to_str().unwrap(),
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
            .args(["--asta-json", path.to_str().unwrap(), "--gm-start-ms", "80"])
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
        .args(["--asta-json", big.to_str().unwrap(), "--gm-start-ms", "80"])
        .output()
        .unwrap();
    assert_eq!(out_big.status.code(), Some(1));
    assert!(String::from_utf8(out_big.stderr).unwrap().contains("4 MiB"));

    let big_str = String::from_utf8(big_bytes).unwrap();
    let (_, err_stdin) = run_stdin(
        root,
        &["--asta-json", "-", "--gm-start-ms", "80"],
        &big_str,
        false,
    );
    assert!(err_stdin.contains("4 MiB"), "{err_stdin}");
}

#[test]
fn silicon_codesign_cli_rejects_malformed_json_and_invalid_cli_flags() {
    let work = tempdir().unwrap();
    let root = work.path();
    let raw = real_asta_json();
    let asta_file = root.join("valid.asta.json");
    fs::write(&asta_file, &raw).unwrap();

    let missing_gm = cli(root)
        .args(["--asta-json", asta_file.to_str().unwrap()])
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
            "--gm-start-ms",
            "80",
            "--height-um",
            "250",
        ][..],
        &[
            "--asta-json",
            asta_file.to_str().unwrap(),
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

    let bad_v = cli(root)
        .args([
            "--asta-json",
            asta_file.to_str().unwrap(),
            "--gm-start-ms",
            "80",
            "--v-swing-v",
            "0.2",
        ])
        .output()
        .unwrap();
    assert_eq!(bad_v.status.code(), Some(1));
    assert!(
        String::from_utf8(bad_v.stderr)
            .unwrap()
            .contains("supra-threshold")
    );

    let dup_raw = raw.replacen("\"passed\":true", "\"passed\":false,\"passed\":true", 1);
    let (_, err_dup) = run_stdin(
        root,
        &["--asta-json", "-", "--gm-start-ms", "80"],
        &dup_raw,
        false,
    );
    assert!(err_dup.contains("duplicate"), "{err_dup}");

    let mut v: Value = serde_json::from_str(&raw).unwrap();
    v["passed"] = json!(false);
    let (_, err_pass) = run_stdin(
        root,
        &["--asta-json", "-", "--gm-start-ms", "80"],
        &v.to_string(),
        false,
    );
    assert!(err_pass.contains("passed=false"), "{err_pass}");

    let mut arr_root = serde_json::from_str::<Value>(&raw).unwrap();
    arr_root["corners"][0] = json!(["TT", 27, 1e-9, 0.01, 0.01, 1e-7, 1e-7, 0, 1e-12, 1e-14]);
    let (_, err_arr) = run_stdin(
        root,
        &["--asta-json", "-", "--gm-start-ms", "80"],
        &arr_root.to_string(),
        false,
    );
    assert!(err_arr.contains("array"), "{err_arr}");
}

#[test]
fn silicon_codesign_cli_fails_closed_on_n_macros_zero_phase_lock_and_startup() {
    let work = tempdir().unwrap();
    let root = work.path();
    let raw = real_asta_json();
    let base: Value = serde_json::from_str(&raw).unwrap();

    let mut huge_cap = base.clone();
    huge_cap["balance"]["trimmed_cap_f"] = json!([1.0e-7, 1.0e-7, 1.0e-7, 1.0e-7]);
    let (_, err_n0) = run_stdin(
        root,
        &[
            "--asta-json",
            "-",
            "--gm-start-ms",
            "80",
            "--freq-mhz",
            "100",
            "--family",
            "air",
        ],
        &huge_cap.to_string(),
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
    assert!(
        err_lock.contains("phase-lock gate failed closed"),
        "{err_lock}"
    );

    let (_, err_start) = run_stdin(
        root,
        &[
            "--asta-json",
            "-",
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
    assert!(
        err_start.contains("barkhausen startup margin failed closed"),
        "{err_start}"
    );
}

#[test]
fn silicon_codesign_cli_lab_dead_card_dyadic_boundary_and_atomic_log_lab() {
    let work = tempdir().unwrap();
    let root = work.path();
    let raw = real_asta_json();
    let asta_file = root.join("macro.asta.json");
    fs::write(&asta_file, &raw).unwrap();

    for mirror in ["lab_runs.jsonl", "lab_cards.jsonl"] {
        let p = root.join(mirror);
        fs::write(&p, "{}\n").unwrap();
        let out = cli(root)
            .args([
                "--asta-json",
                asta_file.to_str().unwrap(),
                "--gm-start-ms",
                "80",
            ])
            .output()
            .unwrap();
        assert_eq!(out.status.code(), Some(1));
        assert!(String::from_utf8(out.stderr).unwrap().contains("rebuild"));
        fs::remove_file(p).unwrap();
    }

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
                    {"field": "node", "eq": "gf180mcu_5lm_9k"},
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

    let ss_v_lab = tempdir().unwrap();
    recant_lab::log_card(
        ss_v_lab.path(),
        json!({
            "card_id": "SC-SS-VSWING",
            "domain": "simulation",
            "kind": "DEAD",
            "title": "Block SS corner at v_swing 1.5 V",
            "summary": "Check non-TT corner and v_swing_v identity fields",
            "reopen_condition": "Increase operating voltage swing above 1.5 V",
            "measured": {"match_rules": [{"all": [
                {"field": "mode", "eq": "silicon_codesign"},
                {"field": "corner", "eq": "SS"},
                {"field": "v_swing_v", "eq": 1.5},
                {"field": "n_macros", "gte": 1},
                {"field": "l_eff_nh", "gt": 0.0},
                {"field": "c_total_pf", "gt": 0.0},
                {"field": "q_eff", "gt": 0.0},
                {"field": "delta_c_over_c", "gte": 0.0}
            ]}]}
        }),
        None,
    )
    .unwrap();
    let blocked_ss = cli(root)
        .args([
            "--asta-json",
            asta_file.to_str().unwrap(),
            "--gm-start-ms",
            "80",
            "--freq-mhz",
            "10",
            "--family",
            "package",
            "--plane",
            "keepout",
            "--v-swing-v",
            "1.5",
            "--lab-root",
            ss_v_lab.path().to_str().unwrap(),
        ])
        .output()
        .unwrap();
    assert_eq!(blocked_ss.status.code(), Some(1));
    assert!(
        String::from_utf8(blocked_ss.stderr)
            .unwrap()
            .contains("corner SS")
    );

    let unbuilt_edges = tempdir().unwrap();
    fs::write(unbuilt_edges.path().join("lab_edges.jsonl"), "{}\n").unwrap();
    let err_edges = cli(root)
        .args([
            "--asta-json",
            asta_file.to_str().unwrap(),
            "--gm-start-ms",
            "80",
            "--lab-root",
            unbuilt_edges.path().to_str().unwrap(),
            "--log-lab",
        ])
        .output()
        .unwrap();
    assert_eq!(err_edges.status.code(), Some(1));
    assert!(
        String::from_utf8(err_edges.stderr)
            .unwrap()
            .contains("rebuild")
    );

    let log_dir = tempdir().unwrap();
    let first = cli(root)
        .args([
            "--asta-json",
            asta_file.to_str().unwrap(),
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
