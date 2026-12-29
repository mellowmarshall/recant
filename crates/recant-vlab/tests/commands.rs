#![doc = "Exercise the public virtual lab binary."]
use serde_json::{Value, json};
use std::process::Command;
use std::{collections::BTreeMap, f64::consts::TAU, fs, path::Path};

#[test]
fn built_in_check_uses_native_catalog() {
    let output = Command::new(env!("CARGO_BIN_EXE_recant-vlab"))
        .arg("self-check")
        .output()
        .unwrap();
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    let result: Value = serde_json::from_slice(&output.stdout).unwrap();
    assert_eq!(result["entries"], 16);
    assert_eq!(result["passed"], true);
}

const RAC: f64 = 1.3834021811458608;
const RCORE: f64 = 437433.9900759827;
const CORE_W: f64 = 1.799e-3;
const SAMPLES: usize = 16;

fn settings(tag: &str) -> Value {
    json!({
        "tag":tag,"vdd":1.8,"freq_hz":1e6,"cycles":16,"enable_s":0.,"ramp_s":0.,
        "launch":"oneshot","reverse_s":1.0,"endurance_required":false,"stimulus":"active",
        "tank":"four","coil":"rm8","coil_h":196.0942098469572e-6,"coil_loss":1.0,"corner":"TT",
        "coupling":0.95,"interwinding_pf":6.0,"board_pdn":false,"supply_ohm":0.15,
        "supply_h":20e-9,"bulk_esr_ohm":0.5,"bulk_f":47e-9,"vio_ohm":0.1,
        "star_ohm":1e6,"star_drive_ohm":0.0,"star_release_s":0.0,"trace_mm":10.0,
        "jumper":false,"board_trim_pf":[0.,0.,0.,0.],"drive":false,"drive_ohm":50.,
        "shunt_ohm":10.,"probes":[],"aggressor":false,"crossbar":false,"wire_mm":2.,
        "wire_pitch_mm":0.4,"wire_ohm":0.08,"epad":false,"decap_core_pf":100.,"decap_pilot_pf":50.
    })
}

fn losses_w() -> [(&'static str, f64); 6] {
    let mean_square = 0.5 * (TAU / (2 * SAMPLES) as f64).cos().powi(2);
    [
        ("pdn", 2. * 1.8 * 1.8 / 1e6),
        ("star_divider", 2. * 0.9 * 0.9 / 1e6),
        ("trace_copper", 4. * 0.0005 * 0.0005 / 0.01),
        ("bond_copper", 0.001 * 0.001 / 0.08),
        ("coil_copper", 4. * mean_square * 0.01 * 0.01 / RAC),
        ("coil_core", 4. * mean_square * 0.9 * 0.9 / RCORE),
    ]
}

#[derive(Clone, Copy)]
enum Fault {
    None,
    CrestDroop,
    Quadrature,
}

fn active_word(cycle: usize) -> u32 {
    let [a, b, c] = [[0, 0, 0], [2, 3, 15], [1, 5, 2]][cycle % 3];
    let advance = 4 * (cycle / 3) as u32;
    let lane = |v: u32| (v + advance) & 15;
    0x30420 | (lane(a) << 12) | (lane(b) << 6) | lane(c)
}

fn sample(step: usize, battery_a: f64, fault: Fault, all_zero: bool) -> BTreeMap<String, f64> {
    let mut data = BTreeMap::new();
    for (v, names) in [
        (
            0.,
            "pgnd i(vio) i(ven) i(vos) i(vbu) i(vboot) i(vioa) i(vcl_io) i(vcl_core) i(vcl_pil)",
        ),
        (0., "i(vesd_obs) i(vesd_dat) i(vesd_star)"),
        (
            1.8,
            "vbatp vbrd b_en en b_vcore b_vpil d_vpil dcx_vpil b_obs b_dat d_obs d_dat",
        ),
        (3.3, "viop b_vio d_vio dcx_vio"),
        (0.9, "star b_star d_star"),
        (1.799, "d_vcore dcx_vcore"),
        (0.001, "i(vam)"),
        (-battery_a, "i(vbat)"),
        (if step < 4 { 1.8 } else { 0. }, "init ld"),
    ] {
        for name in names.split_whitespace() {
            data.insert(name.to_owned(), v);
        }
    }
    let mut wire = |pin: usize, voltage| {
        data.insert(format!("w{pin}"), voltage);
        data.insert(format!("i(lw{pin})"), 0.);
    };
    for pin in [2, 11, 28, 35, 40] {
        wire(pin, 0.);
    }
    for pin in [1, 3, 4, 29] {
        wire(pin, 1.8);
    }
    wire(7, 3.3);
    wire(20, 3.3);
    wire(30, 0.9);
    for (k, pin) in [38, 36, 33, 31].into_iter().enumerate() {
        let mut angle = TAU * ((step % SAMPLES) as f64 / SAMPLES as f64 - 0.5 - k as f64 / 4.);
        if matches!(fault, Fault::Quadrature) && k == 1 {
            angle -= 20_f64.to_radians();
        }
        let mut swing = 0.9 * angle.sin();
        if matches!(fault, Fault::CrestDroop) && k == 2 && step >= 20 * SAMPLES && swing > 0. {
            swing *= 0.96;
        }
        let clock = 0.9 + swing;
        let drop = 0.01 * angle.cos();
        for node in ["cj", "pt_ck", "b_ck", "d_ck", "tk", "pt_tk", "cog"] {
            data.insert(format!("{node}{k}"), clock);
        }
        for node in ["b_tk", "d_tk"] {
            data.insert(format!("{node}{k}"), clock - 0.0005);
        }
        for (number, v) in [(pin, clock - 0.0005), (pin + 1, clock)] {
            data.insert(format!("w{number}"), v);
            data.insert(format!("i(lw{number})"), 0.);
        }
        for meter in ["lpt_tk", "lpt_ck", "vact", "vclk", "vesd_tk", "vesd_ck"] {
            data.insert(format!("i({meter}{k})"), 0.);
        }
        data.insert(format!("cz{k}"), 0.9 + drop);
        data.insert(format!("i(lt{k})"), drop / RAC);
        data.insert(format!("i(vrct{k}m)"), (clock - 0.9) / RCORE);
    }
    let word = if all_zero {
        0
    } else {
        active_word((step / SAMPLES).saturating_sub(8))
    };
    for bit in 0..18 {
        let high = word >> (17 - bit) & 1;
        for rail in 0..2 {
            data.insert(
                format!("x0b{bit:02}c0z{rail}h"),
                if high == rail { 1.8 } else { 0. },
            );
        }
    }
    data
}

fn capture(scale: f64, cycles: usize, fault: Fault, all_zero: bool) -> Vec<u8> {
    let power = CORE_W + losses_w().iter().map(|(_, watts)| watts).sum::<f64>();
    let amps = scale * power / 1.8;
    let points = cycles * SAMPLES + 1;
    let first = sample(0, amps, fault, all_zero);
    let mut header = format!(
        "Title: transient\nFlags: real\nNo. Variables: {}\nNo. Points: {points}\nVariables:\n0 time time\n",
        first.len() + 1
    );
    for (i, name) in first.keys().enumerate() {
        let signal = if name.starts_with("i(") {
            format!("{name} current")
        } else {
            format!("v({name}) voltage")
        };
        header.push_str(&format!("{} {signal}\n", i + 1));
    }
    header.push_str("Binary:\n");
    let mut bytes = header.into_bytes();
    for step in 0..points {
        bytes.extend((step as f64 * 1e-6 / SAMPLES as f64).to_le_bytes());
        for value in sample(step, amps, fault, all_zero).values() {
            bytes.extend(value.to_le_bytes());
        }
    }
    bytes
}

fn invoke(command: &str, paths: &[&Path], passed: bool) -> Value {
    let out = Command::new(env!("CARGO_BIN_EXE_recant-vlab"))
        .arg(command)
        .args(paths)
        .output()
        .unwrap();
    assert_eq!(out.status.code(), Some(i32::from(!passed)), "{out:?}");
    serde_json::from_slice(&out.stdout).unwrap()
}

#[test]
fn analyze_and_replay_measure_energy_before_passing() {
    let root = std::env::temp_dir().join(format!("vlab-ledger-{}", std::process::id()));
    fs::create_dir(&root).unwrap();
    let mut results = vec![];
    for (tag, scale, passed) in [("balanced", 1., true), ("excess", 2., false)] {
        let raw = root.join(format!("{tag}.raw"));
        let config = root.join(format!("{tag}.json"));
        fs::write(&config, settings(tag).to_string()).unwrap();
        fs::write(&raw, capture(scale, 16, Fault::None, false)).unwrap();
        let result = invoke("analyze", &[&raw, &config], passed);
        assert_eq!(invoke("replay", &[&raw], passed), result);
        assert_eq!(result["passed"], passed);
        assert_eq!(
            result["verdicts"],
            json!({"launch":true,"edges":true,"logic":true,"energy":passed})
        );
        assert_eq!(result["window_cycles"], 7);
        let energy = &result["energy"];
        for (term, watts) in losses_w() {
            let actual = energy["loss"][term].as_f64().unwrap();
            assert!(
                (actual / (watts * 7e-6) - 1.).abs() < 1e-9,
                "{term} {actual}"
            );
        }
        assert!((energy["ports_J"].as_f64().unwrap() / (CORE_W * 7e-6) - 1.).abs() < 1e-9);
        for key in ["residual_pct", "residual_bat_pct"] {
            let expected = if passed { 0. } else { 50. };
            assert!((energy[key].as_f64().unwrap() - expected).abs() < 1e-9);
        }
        results.push(result);
        assert_eq!(invoke("replay", &[&root], passed), json!(results));
    }
    for entry in fs::read_dir(&root).unwrap() {
        fs::remove_file(entry.unwrap().path()).unwrap();
    }
    fs::remove_dir(root).unwrap();
}

#[test]
fn analyze_and_replay_require_endurance_for_active_and_zero_stimuli() {
    let root = std::env::temp_dir().join(format!("vlab-endurance-{}", std::process::id()));
    fs::create_dir(&root).unwrap();
    for (tag, fault, stimulus, endurance_required, failure) in [
        ("healthy", Fault::None, "active", true, None),
        (
            "droop",
            Fault::CrestDroop,
            "active",
            true,
            Some("crest_droop"),
        ),
        (
            "drift",
            Fault::Quadrature,
            "active",
            true,
            Some("quadrature"),
        ),
        (
            "zero",
            Fault::Quadrature,
            "all_zero",
            false,
            Some("quadrature"),
        ),
    ] {
        let raw = root.join(format!("{tag}.raw"));
        let config = root.join(format!("{tag}.json"));
        let mut case = settings(tag);
        case["cycles"] = json!(112);
        case["endurance_required"] = json!(endurance_required);
        case["stimulus"] = json!(stimulus);
        fs::write(&config, case.to_string()).unwrap();
        fs::write(&raw, capture(1., 112, fault, stimulus == "all_zero")).unwrap();
        let passed = failure.is_none();
        let result = invoke("analyze", &[&raw, &config], passed);
        assert_eq!(invoke("replay", &[&raw], passed), result);
        assert_eq!(result["window_cycles"], 103);
        assert_eq!(result["passed"], passed, "{tag}");
        assert_eq!(result["tank_stable"], passed, "{tag}");
        assert_eq!(result["verdicts"]["tank_stable"], passed, "{tag}");
        assert_eq!(
            result["endurance_verified"],
            endurance_required && passed,
            "{tag}"
        );
        assert_eq!(
            result["stability_failures"],
            json!(failure.as_slice()),
            "{tag}"
        );
        assert_eq!(result["verdicts"]["logic"], true);
        assert_eq!(result["verdicts"]["energy"], true);
        fs::remove_file(raw).unwrap();
        fs::remove_file(config).unwrap();
    }
    fs::remove_dir(root).unwrap();
}

struct TempDir(std::path::PathBuf);

impl TempDir {
    fn new(name: &str) -> Self {
        use std::sync::atomic::{AtomicU64, Ordering};
        static SEQ: AtomicU64 = AtomicU64::new(0);
        let id = SEQ.fetch_add(1, Ordering::Relaxed);
        let dir = std::env::temp_dir().join(format!("vlab-cli-{name}-{}-{id}", std::process::id()));
        fs::create_dir_all(&dir).unwrap();
        Self(dir)
    }

    fn path(&self) -> &Path {
        &self.0
    }
}

impl Drop for TempDir {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

fn run_vlab(args: &[&str], strip_path: bool) -> std::process::Output {
    let mut cmd = Command::new(env!("CARGO_BIN_EXE_recant-vlab"));
    cmd.args(args);
    if strip_path {
        cmd.env_remove("PATH");
    }
    cmd.output().unwrap()
}

#[test]
fn screen_subcommand_handles_clear_dead_fail_and_fail_closed_stores() {
    let work = TempDir::new("screen");
    let case_path = work.path().join("case.json");
    let mut cfg = settings("screen_case");
    cfg["launch"] = json!("edge");
    cfg["ramp_s"] = json!(2e-6);
    fs::write(&case_path, cfg.to_string()).unwrap();
    let case_str = case_path.to_str().unwrap();

    let missing_root = work.path().join("nonexistent-lab-root");
    let out = run_vlab(
        &[
            "screen",
            case_str,
            "--lab-root",
            missing_root.to_str().unwrap(),
        ],
        true,
    );
    assert_eq!(out.status.code(), Some(2), "{out:?}");

    let empty_lab = TempDir::new("screen-empty");
    let out = run_vlab(
        &[
            "screen",
            case_str,
            "--lab-root",
            empty_lab.path().to_str().unwrap(),
        ],
        true,
    );
    assert_eq!(out.status.code(), Some(0), "{out:?}");
    let body: Value = serde_json::from_slice(&out.stdout).unwrap();
    assert_eq!(body["passed"], true);
    assert_eq!(body["blocked"], false);
    assert_eq!(body["dead_cards"], json!([]));
    assert_eq!(body["failed_runs"], json!([]));
    assert!(String::from_utf8_lossy(&out.stderr).contains("No workspace lab.db found"));

    let dead_lab = TempDir::new("screen-dead");
    recant_lab::log_card(
        dead_lab.path(),
        json!({
            "card_id": "DEAD-007",
            "kind": "DEAD",
            "domain": "virtual-lab",
            "title": "Slow edge launch ramp",
            "summary": "Edge launch >= 1 us fails",
            "root_cause": "Quadrature slip",
            "reopen_condition": "Verified pre-launch phase park across corners",
            "measured": {
                "match_rules": [{
                    "name": "slow_edge_ramp",
                    "all": [
                        {"field": "launch", "eq": "edge"},
                        {"field": "ramp_s", "gte": 1e-6}
                    ]
                }]
            }
        }),
        None,
    )
    .unwrap();
    let out = run_vlab(
        &[
            "screen",
            case_str,
            "--lab-root",
            dead_lab.path().to_str().unwrap(),
        ],
        true,
    );
    assert_eq!(out.status.code(), Some(1), "{out:?}");
    let body: Value = serde_json::from_slice(&out.stdout).unwrap();
    assert_eq!(body["passed"], false);
    assert_eq!(body["blocked"], true);
    assert_eq!(body["dead_cards"][0]["card_id"], "DEAD-007");

    let fail_lab = TempDir::new("screen-fail");
    let inputs = recant_vlab::lab_gate::extract_inputs(&cfg, None).unwrap();
    recant_lab::log_run(
        fail_lab.path(),
        json!({
            "run_id": "prior-fail-1",
            "domain": inputs.domain,
            "pdk": inputs.pdk,
            "corner": inputs.corner,
            "params": inputs.params,
            "verdict": "FAIL"
        }),
        &[],
        None,
    )
    .unwrap();
    let out = run_vlab(
        &[
            "screen",
            case_str,
            "--lab-root",
            fail_lab.path().to_str().unwrap(),
        ],
        true,
    );
    assert_eq!(out.status.code(), Some(1), "{out:?}");
    let body: Value = serde_json::from_slice(&out.stdout).unwrap();
    assert_eq!(body["passed"], false);
    assert_eq!(body["blocked"], true);
    assert_eq!(body["failed_runs"][0]["run_id"], "prior-fail-1");

    let populated_mirror = TempDir::new("screen-populated-mirror");
    fs::write(
        populated_mirror.path().join("lab_runs.jsonl"),
        b"{\"run_id\":\"r\"}\n",
    )
    .unwrap();
    let out = run_vlab(
        &[
            "screen",
            case_str,
            "--lab-root",
            populated_mirror.path().to_str().unwrap(),
        ],
        true,
    );
    assert_eq!(out.status.code(), Some(2), "{out:?}");
    assert!(String::from_utf8_lossy(&out.stderr).contains("recant-lab rebuild"));

    let wal_only = TempDir::new("screen-wal-only");
    fs::write(wal_only.path().join("lab.db-wal"), b"orphaned-wal").unwrap();
    let out = run_vlab(
        &[
            "screen",
            case_str,
            "--lab-root",
            wal_only.path().to_str().unwrap(),
        ],
        true,
    );
    assert_eq!(out.status.code(), Some(2), "{out:?}");
    assert!(String::from_utf8_lossy(&out.stderr).contains("recant-lab rebuild"));

    let cards_only = TempDir::new("screen-cards-only");
    fs::create_dir(cards_only.path().join("cards")).unwrap();
    fs::write(cards_only.path().join("cards/DEAD-007.json"), b"{}").unwrap();
    let out = run_vlab(
        &[
            "screen",
            case_str,
            "--lab-root",
            cards_only.path().to_str().unwrap(),
        ],
        true,
    );
    assert_eq!(out.status.code(), Some(2), "{out:?}");
    assert!(String::from_utf8_lossy(&out.stderr).contains("recant-lab rebuild"));

    let corrupt = TempDir::new("screen-corrupt");
    fs::write(corrupt.path().join("lab.db"), b"corrupt-bytes").unwrap();
    fs::write(corrupt.path().join("lab_runs.jsonl"), "").unwrap();
    fs::write(corrupt.path().join("lab_cards.jsonl"), "").unwrap();
    let out = run_vlab(
        &[
            "screen",
            case_str,
            "--lab-root",
            corrupt.path().to_str().unwrap(),
        ],
        true,
    );
    assert_eq!(out.status.code(), Some(2), "{out:?}");

    let overflow_path = work.path().join("overflow.json");
    let raw_path = work.path().join("overflow.raw");
    fs::write(
        &overflow_path,
        settings("overflow")
            .to_string()
            .replace("\"vdd\":1.8", "\"vdd\":1.8,\"quad_limit_deg\":1e999"),
    )
    .unwrap();
    fs::write(&raw_path, capture(1., 16, Fault::None, false)).unwrap();
    assert_eq!(
        run_vlab(
            &[
                "screen",
                overflow_path.to_str().unwrap(),
                "--lab-root",
                empty_lab.path().to_str().unwrap()
            ],
            true
        )
        .status
        .code(),
        Some(2)
    );
    assert_eq!(
        run_vlab(
            &[
                "analyze",
                raw_path.to_str().unwrap(),
                overflow_path.to_str().unwrap()
            ],
            true
        )
        .status
        .code(),
        Some(2)
    );
}

#[test]
fn analyze_lab_closed_loop_blocks_and_reopens_without_python_on_path() {
    let work = TempDir::new("closed-loop");
    let lab = TempDir::new("closed-loop-lab");
    let case_path = work.path().join("loop.json");
    let fail_raw = work.path().join("fail.raw");
    let pass_raw = work.path().join("pass.raw");
    fs::write(&case_path, settings("loop").to_string()).unwrap();
    fs::write(&fail_raw, capture(2., 16, Fault::None, false)).unwrap();
    fs::write(&pass_raw, capture(1., 16, Fault::None, false)).unwrap();

    let case_str = case_path.to_str().unwrap();
    let fail_str = fail_raw.to_str().unwrap();
    let pass_str = pass_raw.to_str().unwrap();
    let lab_str = lab.path().to_str().unwrap();

    let plain = run_vlab(&["analyze", pass_str, case_str], true);
    assert_eq!(plain.status.code(), Some(0), "{plain:?}");
    let plain_json: Value = serde_json::from_slice(&plain.stdout).unwrap();
    assert_eq!(plain_json["passed"], true);
    assert!(plain_json.get("lab_blocked").is_none());
    assert!(plain_json.get("lab_screen").is_none());
    assert!(plain_json.get("lab_log").is_none());

    let logged = run_vlab(
        &[
            "analyze",
            fail_str,
            case_str,
            "--log-lab",
            lab_str,
            "--run-id",
            "vlab-loop-fail",
        ],
        true,
    );
    assert_eq!(logged.status.code(), Some(1), "{logged:?}");
    let logged_json: Value = serde_json::from_slice(&logged.stdout).unwrap();
    assert_eq!(logged_json["passed"], false);
    assert_eq!(logged_json["lab_log"]["run_id"], "vlab-loop-fail");
    assert_eq!(logged_json["lab_log"]["verdict"], "FAIL");

    let screened = run_vlab(&["screen", case_str, "--lab-root", lab_str], true);
    assert_eq!(screened.status.code(), Some(1), "{screened:?}");
    let screened_json: Value = serde_json::from_slice(&screened.stdout).unwrap();
    assert_eq!(screened_json["passed"], false);
    assert_eq!(screened_json["blocked"], true);
    assert_eq!(screened_json["failed_runs"][0]["run_id"], "vlab-loop-fail");

    let blocked = run_vlab(
        &["analyze", pass_str, case_str, "--lab-root", lab_str],
        true,
    );
    assert_eq!(blocked.status.code(), Some(1), "{blocked:?}");
    let blocked_json: Value = serde_json::from_slice(&blocked.stdout).unwrap();
    assert_eq!(blocked_json["passed"], false);
    assert_eq!(blocked_json["lab_blocked"], true);
    assert_eq!(blocked_json["lab_screen"]["blocked"], true);

    let allowed = run_vlab(
        &[
            "analyze",
            pass_str,
            case_str,
            "--lab-root",
            lab_str,
            "--allow-blocked",
        ],
        true,
    );
    assert_eq!(allowed.status.code(), Some(0), "{allowed:?}");
    let allowed_json: Value = serde_json::from_slice(&allowed.stdout).unwrap();
    assert_eq!(allowed_json["passed"], true);
    assert_eq!(allowed_json["lab_blocked"], true);

    let refused = run_vlab(
        &[
            "analyze",
            pass_str,
            case_str,
            "--lab-root",
            lab_str,
            "--allow-blocked",
            "--log-lab",
            lab_str,
            "--run-id",
            "vlab-loop-pass",
        ],
        true,
    );
    assert_eq!(refused.status.code(), Some(2), "{refused:?}");

    let unicode_placeholder = run_vlab(
        &[
            "analyze",
            pass_str,
            case_str,
            "--lab-root",
            lab_str,
            "--allow-blocked",
            "--log-lab",
            lab_str,
            "--run-id",
            "vlab-loop-pass",
            "--reopen-reason",
            "place\u{200b}holder",
        ],
        true,
    );
    assert_eq!(
        unicode_placeholder.status.code(),
        Some(2),
        "{unicode_placeholder:?}"
    );

    let reopened = run_vlab(
        &[
            "analyze",
            pass_str,
            case_str,
            "--lab-root",
            lab_str,
            "--allow-blocked",
            "--log-lab",
            lab_str,
            "--run-id",
            "vlab-loop-pass",
            "--reopen-reason",
            "Corrected battery scale and re-verified energy closure",
        ],
        true,
    );
    assert_eq!(reopened.status.code(), Some(0), "{reopened:?}");
    let reopened_json: Value = serde_json::from_slice(&reopened.stdout).unwrap();
    assert_eq!(reopened_json["passed"], true);
    assert_eq!(reopened_json["lab_log"]["verdict"], "PASS");
}

#[test]
fn ingested_engine4_failure_and_deck_only_dead_rule_block_screen_and_analyze() {
    let work = TempDir::new("ingest-parity");
    let src = work.path().join("src");
    let runs_dir = src.join("sim-engine4-virtual-lab/runs");
    let lab = work.path().join("lab");
    fs::create_dir_all(&runs_dir).unwrap();

    let mut cfg = settings("vio_case");
    cfg["vio"] = json!(5.5);
    cfg["options"] = json!("trtol=7 reltol=3e-5");
    cfg["steps"] = json!(400);
    let ingested_doc = json!({"case": cfg, "passed": false, "slips": 7});
    let run_file = runs_dir.join("vio_case.json");
    fs::write(&run_file, ingested_doc.to_string()).unwrap();

    let summary = recant_lab::ingest(&lab, &src, false, false).unwrap();
    assert_eq!(summary["engine4_runs"], 1);
    let queried = recant_lab::query(&lab, &recant_lab::Filters::default()).unwrap();
    let expected_hash = queried["runs"][0]["params_hash"]
        .as_str()
        .unwrap()
        .to_owned();

    let pass_raw = work.path().join("pass.raw");
    fs::write(&pass_raw, capture(1., 16, Fault::None, false)).unwrap();
    let file_str = run_file.to_str().unwrap();
    let pass_str = pass_raw.to_str().unwrap();
    let lab_str = lab.to_str().unwrap();

    let screened = run_vlab(&["screen", file_str, "--lab-root", lab_str], true);
    assert_eq!(screened.status.code(), Some(1), "{screened:?}");
    let screened_json: Value = serde_json::from_slice(&screened.stdout).unwrap();
    assert_eq!(screened_json["params_hash"], expected_hash);
    assert_eq!(screened_json["blocked"], true);
    assert_eq!(screened_json["failed_runs"][0]["run_id"], "e4-vio-case");

    let analyzed = run_vlab(
        &["analyze", pass_str, file_str, "--lab-root", lab_str],
        true,
    );
    assert_eq!(analyzed.status.code(), Some(1), "{analyzed:?}");
    let analyzed_json: Value = serde_json::from_slice(&analyzed.stdout).unwrap();
    assert_eq!(analyzed_json["lab_blocked"], true);
    assert_eq!(analyzed_json["lab_screen"]["params_hash"], expected_hash);

    let dead_lab = TempDir::new("deck-only-dead");
    recant_lab::log_card(
        dead_lab.path(),
        json!({
            "card_id": "DEAD-DECK-VIO",
            "kind": "DEAD",
            "domain": "virtual-lab",
            "title": "Deck vio stress limit",
            "summary": "Deck vio >= 5 V fails oxide limit",
            "root_cause": "Standard IO oxide stress",
            "reopen_condition": "Verified thick-oxide IO cell across corners",
            "measured": {
                "match_rules": [{
                    "name": "vio_high",
                    "all": [{"field": "vio", "gte": 5}]
                }]
            }
        }),
        None,
    )
    .unwrap();
    let dead_str = dead_lab.path().to_str().unwrap();

    let dead_screen = run_vlab(&["screen", file_str, "--lab-root", dead_str], true);
    assert_eq!(dead_screen.status.code(), Some(1), "{dead_screen:?}");
    let dead_json: Value = serde_json::from_slice(&dead_screen.stdout).unwrap();
    assert_eq!(dead_json["dead_cards"][0]["card_id"], "DEAD-DECK-VIO");

    let dead_analyze = run_vlab(
        &["analyze", pass_str, file_str, "--lab-root", dead_str],
        true,
    );
    assert_eq!(dead_analyze.status.code(), Some(1), "{dead_analyze:?}");

    let dead_log = run_vlab(
        &[
            "analyze",
            pass_str,
            file_str,
            "--log-lab",
            dead_str,
            "--run-id",
            "vio-attempt",
        ],
        true,
    );
    assert_eq!(dead_log.status.code(), Some(2), "{dead_log:?}");
}

fn spawn_vlab(args: &[&str], strip_path: bool) -> std::process::Child {
    let mut cmd = Command::new(env!("CARGO_BIN_EXE_recant-vlab"));
    cmd.args(args)
        .stdout(std::process::Stdio::piped())
        .stderr(std::process::Stdio::piped());
    if strip_path {
        cmd.env_remove("PATH");
    }
    cmd.spawn().unwrap()
}

#[test]
fn concurrent_analyze_log_lab_preserves_verdicts_and_serializes_failures() {
    let work = TempDir::new("concurrent");
    let pass_lab = work.path().join("pass-lab");
    let pass_raw = work.path().join("pass.raw");
    let fail_raw = work.path().join("fail.raw");
    fs::write(&pass_raw, capture(1., 16, Fault::None, false)).unwrap();
    fs::write(&fail_raw, capture(2., 16, Fault::None, false)).unwrap();

    for round in 0..4 {
        let mut children = Vec::new();
        for worker in 0..4 {
            let mut cfg = settings(&format!("par_pass_{worker}_{round}"));
            cfg["options"] = json!(format!("worker={worker} round={round}"));
            let p = work.path().join(format!("pass_{worker}_{round}.json"));
            fs::write(&p, cfg.to_string()).unwrap();
            let run_id = format!("par-pass-{worker}-{round}");
            children.push((
                run_id.clone(),
                spawn_vlab(
                    &[
                        "analyze",
                        pass_raw.to_str().unwrap(),
                        p.to_str().unwrap(),
                        "--log-lab",
                        pass_lab.to_str().unwrap(),
                        "--run-id",
                        &run_id,
                    ],
                    true,
                ),
            ));
        }
        for (run_id, child) in children {
            let out = child.wait_with_output().unwrap();
            assert_eq!(out.status.code(), Some(0), "{run_id}: {out:?}");
        }
    }
    assert_eq!(recant_lab::stats(&pass_lab).unwrap()["runs"], 16);

    let fail_lab = work.path().join("fail-lab");
    let shared_case = work.path().join("shared_fail.json");
    fs::write(&shared_case, settings("shared_fail").to_string()).unwrap();
    let fail_children: Vec<_> = (0..2)
        .map(|i| {
            let run_id = format!("par-fail-{i}");
            spawn_vlab(
                &[
                    "analyze",
                    fail_raw.to_str().unwrap(),
                    shared_case.to_str().unwrap(),
                    "--log-lab",
                    fail_lab.to_str().unwrap(),
                    "--run-id",
                    &run_id,
                ],
                true,
            )
        })
        .collect();
    let mut codes: Vec<_> = fail_children
        .into_iter()
        .map(|c| c.wait_with_output().unwrap().status.code())
        .collect();
    codes.sort();
    assert_eq!(codes, vec![Some(1), Some(2)]);
    assert_eq!(recant_lab::stats(&fail_lab).unwrap()["runs"], 1);

    let preserve_lab = TempDir::new("preserve-evidence");
    let seeded_params = recant_lab::virtual_lab_params(&settings("shared_fail"), None).unwrap();
    recant_lab::log_run(
        preserve_lab.path(),
        json!({
            "run_id": "e4-keep",
            "domain": "virtual-lab",
            "pdk": "gf180",
            "corner": "TT",
            "params": seeded_params,
            "metrics": {"slips": 9, "word_errors": 4},
            "verdict": "FAIL",
            "artifact_paths": ["orig/fail.raw"],
            "notes": "Original failure evidence"
        }),
        &[],
        None,
    )
    .unwrap();
    for trace in [&fail_raw, &pass_raw] {
        let out = run_vlab(
            &[
                "analyze",
                trace.to_str().unwrap(),
                shared_case.to_str().unwrap(),
                "--log-lab",
                preserve_lab.path().to_str().unwrap(),
                "--run-id",
                "e4-keep",
            ],
            true,
        );
        assert_eq!(out.status.code(), Some(2), "{out:?}");
    }
    let kept = recant_lab::query(preserve_lab.path(), &recant_lab::Filters::default()).unwrap();
    assert_eq!(kept["runs"].as_array().unwrap().len(), 1);
    assert_eq!(kept["runs"][0]["verdict"], "FAIL");
    assert_eq!(
        kept["runs"][0]["metrics"],
        json!({"slips": 9, "word_errors": 4})
    );
    assert_eq!(kept["runs"][0]["notes"], "Original failure evidence");
    assert_eq!(kept["runs"][0]["artifact_paths"], json!(["orig/fail.raw"]));
}

#[test]
fn malformed_duplicate_and_dangling_lab_flags_exit_two() {
    let work = TempDir::new("bad-flags");
    let lab = TempDir::new("bad-flags-lab");
    let case_path = work.path().join("c.json");
    let raw_path = work.path().join("c.raw");
    fs::write(&case_path, settings("bad").to_string()).unwrap();
    fs::write(&raw_path, capture(1., 16, Fault::None, false)).unwrap();
    let c = case_path.to_str().unwrap();
    let r = raw_path.to_str().unwrap();
    let l = lab.path().to_str().unwrap();
    let d = work.path().to_str().unwrap();

    for args in [
        vec!["screen"],
        vec!["screen", c],
        vec!["screen", c, "--lab-root"],
        vec!["screen", c, "--lab-root="],
        vec!["screen", c, "--lab-root", l, "--lab-root", l],
        vec!["screen", c, "extra", "--lab-root", l],
        vec!["screen", c, "--lab-root", l, "--bogus"],
        vec!["analyze", r, c, "--lab-root"],
        vec!["analyze", r, c, "--lab-root", "--allow-blocked"],
        vec!["analyze", r, c, "--allow-blocked"],
        vec!["analyze", r, c, "--run-id", "x"],
        vec![
            "analyze",
            r,
            c,
            "--reopen-reason",
            "Valid reopen justification",
        ],
        vec!["analyze", r, c, "--lab-root", l, "--lab-root", l],
        vec!["analyze", r, c, "--log-lab", l, "--log-lab", l],
        vec![
            "analyze",
            r,
            c,
            "--lab-root",
            l,
            "--allow-blocked",
            "--allow-blocked",
        ],
        vec!["analyze", r, c, "--lab-root", l, "--allow-blocked=true"],
        vec![
            "analyze",
            r,
            c,
            "--log-lab",
            l,
            "--run-id",
            "a",
            "--run-id",
            "b",
        ],
        vec![
            "analyze",
            r,
            c,
            "--log-lab",
            l,
            "--reopen-reason",
            "Reason one verified",
            "--reopen-reason",
            "Reason two verified",
        ],
        vec!["analyze", r, c, "--unknown"],
        vec!["analyze", r, c, "extra"],
        vec!["replay"],
        vec!["replay", r, "--allow-blocked"],
        vec!["replay", r, "--lab-root"],
        vec!["replay", r, "--lab-root="],
        vec!["replay", r, "--lab-root", "--allow-blocked"],
        vec!["replay", r, "--lab-root", l, "--lab-root", l],
        vec![
            "replay",
            r,
            "--lab-root",
            l,
            "--allow-blocked",
            "--allow-blocked",
        ],
        vec!["replay", r, "--lab-root", l, "--allow-blocked=true"],
        vec!["replay", r, "--lab-root", l, "--unknown"],
        vec!["replay", r, c, "extra", "--lab-root", l],
        vec!["replay", d, c, "--lab-root", l],
    ] {
        let out = run_vlab(&args, true);
        assert_eq!(out.status.code(), Some(2), "{args:?}: {out:?}");
    }
}

#[test]
fn invalid_variant_directory_matches_ingest_and_isolates_ordinary_copy() {
    let work = TempDir::new("invalid-variant");
    let src = work.path().join("src");
    let ingest_inv_dir = src.join("sim-engine4-virtual-lab/runs/invalid_pb0");
    let probe_inv_dir = work.path().join("invalid_pb0");
    let ordinary_dir = work.path().join("ordinary");
    let lab = work.path().join("lab");
    fs::create_dir_all(&ingest_inv_dir).unwrap();
    fs::create_dir_all(&probe_inv_dir).unwrap();
    fs::create_dir_all(&ordinary_dir).unwrap();

    let mut cfg = settings("dir_gated200ns_FF");
    cfg["corner"] = json!("FF");
    cfg["temp"] = json!(27.0);
    let failed_doc = json!({"case": cfg, "passed": false, "slips": 6});
    let ingested_case = ingest_inv_dir.join("dir_gated200ns_FF.json");
    let probe_inv_case = probe_inv_dir.join("dir_gated200ns_FF.json");
    let ordinary_case = ordinary_dir.join("dir_gated200ns_FF.json");
    fs::write(&ingested_case, failed_doc.to_string()).unwrap();
    fs::write(&probe_inv_case, failed_doc.to_string()).unwrap();
    fs::write(&ordinary_case, failed_doc.to_string()).unwrap();

    let summary = recant_lab::ingest(&lab, &src, false, false).unwrap();
    assert_eq!(summary["engine4_runs"], 1);
    let queried = recant_lab::query(&lab, &recant_lab::Filters::default()).unwrap();
    let expected_hash = queried["runs"][0]["params_hash"]
        .as_str()
        .unwrap()
        .to_owned();
    assert_eq!(
        queried["runs"][0]["params"]["netlist_variant"],
        json!("invalid_pb0")
    );

    let pass_raw = work.path().join("pass.raw");
    fs::write(&pass_raw, capture(1., 16, Fault::None, false)).unwrap();
    let lab_str = lab.to_str().unwrap();
    let pass_str = pass_raw.to_str().unwrap();
    let inv_str = probe_inv_case.to_str().unwrap();
    let ord_str = ordinary_case.to_str().unwrap();

    for case_path in [ingested_case.to_str().unwrap(), inv_str] {
        let screened = run_vlab(&["screen", case_path, "--lab-root", lab_str], true);
        assert_eq!(screened.status.code(), Some(1), "{screened:?}");
        let body: Value = serde_json::from_slice(&screened.stdout).unwrap();
        assert_eq!(body["passed"], false);
        assert_eq!(body["blocked"], true);
        assert_eq!(body["params_hash"], expected_hash);
        assert_eq!(
            body["failed_runs"][0]["run_id"],
            "e4-invalid-pb0-dir-gated200ns-ff"
        );
    }

    let rel_screen = Command::new(env!("CARGO_BIN_EXE_recant-vlab"))
        .current_dir(work.path())
        .env_remove("PATH")
        .args([
            "screen",
            "invalid_pb0/dir_gated200ns_FF.json",
            "--lab-root",
            lab_str,
        ])
        .output()
        .unwrap();
    assert_eq!(rel_screen.status.code(), Some(1), "{rel_screen:?}");
    let rel_body: Value = serde_json::from_slice(&rel_screen.stdout).unwrap();
    assert_eq!(rel_body["params_hash"], expected_hash);
    assert_eq!(rel_body["blocked"], true);

    let cwd_screen = Command::new(env!("CARGO_BIN_EXE_recant-vlab"))
        .current_dir(&probe_inv_dir)
        .env_remove("PATH")
        .args(["screen", "dir_gated200ns_FF.json", "--lab-root", lab_str])
        .output()
        .unwrap();
    assert_eq!(cwd_screen.status.code(), Some(1), "{cwd_screen:?}");
    let cwd_body: Value = serde_json::from_slice(&cwd_screen.stdout).unwrap();
    assert_eq!(cwd_body["params_hash"], expected_hash);
    assert_eq!(cwd_body["blocked"], true);

    let analyzed = run_vlab(&["analyze", pass_str, inv_str, "--lab-root", lab_str], true);
    assert_eq!(analyzed.status.code(), Some(1), "{analyzed:?}");
    let analyzed_body: Value = serde_json::from_slice(&analyzed.stdout).unwrap();
    assert_eq!(analyzed_body["passed"], false);
    assert_eq!(analyzed_body["lab_blocked"], true);
    assert_eq!(analyzed_body["lab_screen"]["params_hash"], expected_hash);

    let refused = run_vlab(&["analyze", pass_str, inv_str, "--log-lab", lab_str], true);
    assert_eq!(refused.status.code(), Some(2), "{refused:?}");

    let ord_screen = run_vlab(&["screen", ord_str, "--lab-root", lab_str], true);
    assert_eq!(ord_screen.status.code(), Some(0), "{ord_screen:?}");
    let ord_body: Value = serde_json::from_slice(&ord_screen.stdout).unwrap();
    assert_eq!(ord_body["passed"], true);
    assert_eq!(ord_body["blocked"], false);
    assert_ne!(ord_body["params_hash"], expected_hash);

    let ord_analyze = run_vlab(&["analyze", pass_str, ord_str, "--lab-root", lab_str], true);
    assert_eq!(ord_analyze.status.code(), Some(0), "{ord_analyze:?}");
    let ord_analyze_body: Value = serde_json::from_slice(&ord_analyze.stdout).unwrap();
    assert_eq!(ord_analyze_body["passed"], true);
    assert_eq!(ord_analyze_body["lab_blocked"], false);
    assert_ne!(ord_analyze_body["lab_screen"]["params_hash"], expected_hash);

    let ord_log = run_vlab(&["analyze", pass_str, ord_str, "--log-lab", lab_str], true);
    assert_eq!(ord_log.status.code(), Some(0), "{ord_log:?}");
    let ord_log_body: Value = serde_json::from_slice(&ord_log.stdout).unwrap();
    assert_eq!(ord_log_body["passed"], true);
    assert_eq!(ord_log_body["lab_log"]["verdict"], "PASS");
}

#[test]
fn replay_lab_root_single_and_batch_screens_without_python() {
    let work = TempDir::new("replay-lab");
    let lab = work.path().join("lab");
    let batch_dir = work.path().join("batch");
    let inv_dir = work.path().join("invalid_pb0");
    let inv_traces = inv_dir.join("traces");
    let ord_dir = work.path().join("ordinary");
    fs::create_dir_all(&batch_dir).unwrap();
    fs::create_dir_all(&inv_traces).unwrap();
    fs::create_dir_all(&ord_dir).unwrap();

    let mut clear_cfg = settings("a_clear");
    clear_cfg["options"] = json!("case=clear");
    let mut blocked_cfg = settings("b_blocked");
    blocked_cfg["options"] = json!("case=blocked");
    let mut variant_cfg = settings("v_case");
    variant_cfg["corner"] = json!("FF");
    variant_cfg["temp"] = json!(27.0);

    let clear_raw = batch_dir.join("a_clear.raw");
    let clear_json = batch_dir.join("a_clear.json");
    let blocked_raw = batch_dir.join("b_blocked.raw");
    let blocked_json = batch_dir.join("b_blocked.json");
    fs::write(&clear_json, clear_cfg.to_string()).unwrap();
    fs::write(&clear_raw, capture(1., 16, Fault::None, false)).unwrap();
    fs::write(&blocked_json, blocked_cfg.to_string()).unwrap();
    fs::write(&blocked_raw, capture(1., 16, Fault::None, false)).unwrap();

    let inv_case = inv_dir.join("v_case.json");
    let inv_raw = inv_dir.join("v_case.raw");
    let inv_sub_raw = inv_traces.join("v_case.raw");
    let ord_case = ord_dir.join("v_case.json");
    let ord_raw = ord_dir.join("v_case.raw");
    fs::write(&inv_case, variant_cfg.to_string()).unwrap();
    fs::write(&inv_raw, capture(1., 16, Fault::None, false)).unwrap();
    fs::write(&inv_sub_raw, capture(1., 16, Fault::None, false)).unwrap();
    fs::write(&ord_case, variant_cfg.to_string()).unwrap();
    fs::write(&ord_raw, capture(1., 16, Fault::None, false)).unwrap();

    let blocked_inputs = recant_vlab::lab_gate::extract_inputs(&blocked_cfg, None).unwrap();
    recant_lab::log_run(
        &lab,
        json!({
            "run_id": "prior-blocked-run",
            "domain": blocked_inputs.domain,
            "pdk": blocked_inputs.pdk,
            "corner": blocked_inputs.corner,
            "params": blocked_inputs.params,
            "verdict": "FAIL"
        }),
        &[],
        None,
    )
    .unwrap();
    let inv_inputs = recant_vlab::lab_gate::extract_inputs(&variant_cfg, Some(&inv_case)).unwrap();
    let inv_hash = recant_lab::compute_params_hash(&inv_inputs.params).unwrap();
    recant_lab::log_run(
        &lab,
        json!({
            "run_id": "prior-invalid-pb0-run",
            "domain": inv_inputs.domain,
            "pdk": inv_inputs.pdk,
            "corner": inv_inputs.corner,
            "params": inv_inputs.params,
            "verdict": "FAIL"
        }),
        &[],
        None,
    )
    .unwrap();

    let lab_str = lab.to_str().unwrap();
    let clear_raw_s = clear_raw.to_str().unwrap();
    let blocked_raw_s = blocked_raw.to_str().unwrap();
    let batch_s = batch_dir.to_str().unwrap();

    let plain_single = run_vlab(&["replay", clear_raw_s], true);
    assert_eq!(plain_single.status.code(), Some(0), "{plain_single:?}");
    let plain_single_json: Value = serde_json::from_slice(&plain_single.stdout).unwrap();
    assert!(plain_single_json.get("lab_blocked").is_none());
    assert!(plain_single_json.get("lab_screen").is_none());

    let plain_batch = run_vlab(&["replay", batch_s], true);
    assert_eq!(plain_batch.status.code(), Some(0), "{plain_batch:?}");
    let plain_batch_json: Value = serde_json::from_slice(&plain_batch.stdout).unwrap();
    let rows = plain_batch_json.as_array().unwrap();
    assert_eq!(rows.len(), 2);
    assert!(rows.iter().all(|r| r.get("lab_blocked").is_none()));

    let single_clear = run_vlab(&["replay", clear_raw_s, "--lab-root", lab_str], true);
    assert_eq!(single_clear.status.code(), Some(0), "{single_clear:?}");
    let sc: Value = serde_json::from_slice(&single_clear.stdout).unwrap();
    assert_eq!(sc["passed"], true);
    assert_eq!(sc["lab_blocked"], false);
    assert_eq!(sc["lab_screen"]["blocked"], false);

    let single_blocked = run_vlab(&["replay", blocked_raw_s, "--lab-root", lab_str], true);
    assert_eq!(single_blocked.status.code(), Some(1), "{single_blocked:?}");
    let sb: Value = serde_json::from_slice(&single_blocked.stdout).unwrap();
    assert_eq!(sb["passed"], false);
    assert_eq!(sb["lab_blocked"], true);
    assert_eq!(sb["lab_screen"]["blocked"], true);
    assert_eq!(
        sb["lab_screen"]["failed_runs"][0]["run_id"],
        "prior-blocked-run"
    );

    let single_allowed = run_vlab(
        &[
            "replay",
            blocked_raw_s,
            "--lab-root",
            lab_str,
            "--allow-blocked",
        ],
        true,
    );
    assert_eq!(single_allowed.status.code(), Some(0), "{single_allowed:?}");
    let sa: Value = serde_json::from_slice(&single_allowed.stdout).unwrap();
    assert_eq!(sa["passed"], true);
    assert_eq!(sa["lab_blocked"], true);

    let single_explicit = run_vlab(
        &[
            "replay",
            clear_raw_s,
            inv_case.to_str().unwrap(),
            "--lab-root",
            lab_str,
        ],
        true,
    );
    assert_eq!(
        single_explicit.status.code(),
        Some(1),
        "{single_explicit:?}"
    );
    let se: Value = serde_json::from_slice(&single_explicit.stdout).unwrap();
    assert_eq!(se["lab_blocked"], true);
    assert_eq!(se["lab_screen"]["params_hash"], inv_hash);

    let batch_blocked = run_vlab(&["replay", batch_s, "--lab-root", lab_str], true);
    assert_eq!(batch_blocked.status.code(), Some(1), "{batch_blocked:?}");
    let bb: Value = serde_json::from_slice(&batch_blocked.stdout).unwrap();
    let bb_rows = bb.as_array().unwrap();
    assert_eq!(bb_rows.len(), 2);
    assert_eq!(bb_rows[0]["tag"], "a_clear");
    assert_eq!(bb_rows[0]["passed"], true);
    assert_eq!(bb_rows[0]["lab_blocked"], false);
    assert_eq!(bb_rows[1]["tag"], "b_blocked");
    assert_eq!(bb_rows[1]["passed"], false);
    assert_eq!(bb_rows[1]["lab_blocked"], true);
    assert_eq!(bb_rows[1]["lab_screen"]["blocked"], true);

    let batch_allowed = run_vlab(
        &["replay", batch_s, "--lab-root", lab_str, "--allow-blocked"],
        true,
    );
    assert_eq!(batch_allowed.status.code(), Some(0), "{batch_allowed:?}");
    let ba: Value = serde_json::from_slice(&batch_allowed.stdout).unwrap();
    let ba_rows = ba.as_array().unwrap();
    assert_eq!(ba_rows[0]["passed"], true);
    assert_eq!(ba_rows[0]["lab_blocked"], false);
    assert_eq!(ba_rows[1]["passed"], true);
    assert_eq!(ba_rows[1]["lab_blocked"], true);

    fs::write(&blocked_raw, capture(2., 16, Fault::None, false)).unwrap();
    let batch_fail_measured = run_vlab(
        &["replay", batch_s, "--lab-root", lab_str, "--allow-blocked"],
        true,
    );
    assert_eq!(
        batch_fail_measured.status.code(),
        Some(1),
        "{batch_fail_measured:?}"
    );
    let bf: Value = serde_json::from_slice(&batch_fail_measured.stdout).unwrap();
    assert_eq!(bf[0]["passed"], true);
    assert_eq!(bf[1]["passed"], false);
    assert_eq!(bf[1]["lab_blocked"], true);

    let inv_single = run_vlab(
        &["replay", inv_raw.to_str().unwrap(), "--lab-root", lab_str],
        true,
    );
    assert_eq!(inv_single.status.code(), Some(1), "{inv_single:?}");
    let inv_single_json: Value = serde_json::from_slice(&inv_single.stdout).unwrap();
    assert_eq!(inv_single_json["lab_blocked"], true);
    assert_eq!(inv_single_json["lab_screen"]["params_hash"], inv_hash);

    let inv_batch = run_vlab(
        &["replay", inv_dir.to_str().unwrap(), "--lab-root", lab_str],
        true,
    );
    assert_eq!(inv_batch.status.code(), Some(1), "{inv_batch:?}");
    let inv_batch_json: Value = serde_json::from_slice(&inv_batch.stdout).unwrap();
    assert_eq!(inv_batch_json[0]["lab_blocked"], true);
    assert_eq!(inv_batch_json[0]["lab_screen"]["params_hash"], inv_hash);

    let inv_traces_batch = run_vlab(
        &[
            "replay",
            inv_traces.to_str().unwrap(),
            "--lab-root",
            lab_str,
        ],
        true,
    );
    assert_eq!(
        inv_traces_batch.status.code(),
        Some(1),
        "{inv_traces_batch:?}"
    );
    let inv_traces_json: Value = serde_json::from_slice(&inv_traces_batch.stdout).unwrap();
    assert_eq!(inv_traces_json[0]["lab_blocked"], true);
    assert_eq!(inv_traces_json[0]["lab_screen"]["params_hash"], inv_hash);

    let ord_batch = run_vlab(
        &["replay", ord_dir.to_str().unwrap(), "--lab-root", lab_str],
        true,
    );
    assert_eq!(ord_batch.status.code(), Some(0), "{ord_batch:?}");
    let ord_batch_json: Value = serde_json::from_slice(&ord_batch.stdout).unwrap();
    assert_eq!(ord_batch_json[0]["passed"], true);
    assert_eq!(ord_batch_json[0]["lab_blocked"], false);
    assert_ne!(ord_batch_json[0]["lab_screen"]["params_hash"], inv_hash);

    let empty_lab = TempDir::new("replay-empty-lab");
    let empty_res = run_vlab(
        &[
            "replay",
            ord_dir.to_str().unwrap(),
            "--lab-root",
            empty_lab.path().to_str().unwrap(),
        ],
        true,
    );
    assert_eq!(empty_res.status.code(), Some(0), "{empty_res:?}");
    assert!(String::from_utf8_lossy(&empty_res.stderr).contains("No workspace lab.db found"));

    let missing_lab = work.path().join("no-such-lab");
    let corrupt_lab = TempDir::new("replay-corrupt");
    fs::write(corrupt_lab.path().join("lab.db"), b"corrupt").unwrap();
    fs::write(corrupt_lab.path().join("lab_runs.jsonl"), "").unwrap();
    fs::write(corrupt_lab.path().join("lab_cards.jsonl"), "").unwrap();
    let wal_lab = TempDir::new("replay-wal");
    fs::write(wal_lab.path().join("lab.db-wal"), b"orphan").unwrap();
    let mirror_lab = TempDir::new("replay-mirror");
    fs::write(
        mirror_lab.path().join("lab_runs.jsonl"),
        b"{\"run_id\":\"x\"}\n",
    )
    .unwrap();

    for bad_root in [
        missing_lab.as_path(),
        corrupt_lab.path(),
        wal_lab.path(),
        mirror_lab.path(),
    ] {
        let bad_s = bad_root.to_str().unwrap();
        for target in [clear_raw_s, batch_s] {
            let out = run_vlab(&["replay", target, "--lab-root", bad_s], true);
            assert_eq!(out.status.code(), Some(2), "{target} {bad_s}: {out:?}");
        }
    }
}

#[cfg(unix)]
#[test]
fn fifo_mirrors_fail_closed_in_screen_and_replay_without_hanging() {
    use std::os::unix::fs::symlink;
    use std::time::{Duration, Instant};

    let work = TempDir::new("fifo-cli");
    let case_path = work.path().join("case.json");
    let raw_path = work.path().join("case.raw");
    fs::write(&case_path, settings("fifo_case").to_string()).unwrap();
    fs::write(&raw_path, capture(1., 16, Fault::None, false)).unwrap();

    let case_s = case_path.to_str().unwrap();
    let raw_s = raw_path.to_str().unwrap();
    let dir_s = work.path().to_str().unwrap();
    let limit = Duration::from_secs(2);
    let assert_unlocked = |root: &Path, ctx: &[&str]| {
        let lock_path = root.join(".lab.lock");
        let deadline = Instant::now() + Duration::from_millis(500);
        loop {
            let lock = fs::File::open(&lock_path).unwrap();
            if lock.try_lock().is_ok() {
                drop(lock);
                return;
            }
            assert!(
                Instant::now() < deadline,
                ".lab.lock left held after {ctx:?}"
            );
            std::thread::sleep(Duration::from_millis(5));
        }
    };

    for (mirror, via_symlink) in [
        ("lab_runs.jsonl", false),
        ("lab_cards.jsonl", false),
        ("lab_runs.jsonl", true),
    ] {
        let lab = TempDir::new("fifo-cli-lab");
        recant_lab::init(lab.path()).unwrap();
        let target = lab.path().join(mirror);
        fs::remove_file(&target).unwrap();
        if via_symlink {
            let backing = lab.path().join("backing.fifo");
            assert!(
                Command::new("mkfifo")
                    .arg(&backing)
                    .status()
                    .unwrap()
                    .success()
            );
            symlink(&backing, &target).unwrap();
        } else {
            assert!(
                Command::new("mkfifo")
                    .arg(&target)
                    .status()
                    .unwrap()
                    .success()
            );
        }
        let lab_s = lab.path().to_str().unwrap();

        for args in [
            vec!["screen", case_s, "--lab-root", lab_s],
            vec!["replay", raw_s, "--lab-root", lab_s],
            vec!["replay", dir_s, "--lab-root", lab_s],
        ] {
            let start = Instant::now();
            let out = run_vlab(&args, true);
            assert!(start.elapsed() < limit, "hung on {args:?}");
            assert_eq!(out.status.code(), Some(2), "{args:?}: {out:?}");
            assert_unlocked(lab.path(), &args);
        }
    }

    let cold_lock = TempDir::new("fifo-cold-lock-cli");
    assert!(
        Command::new("mkfifo")
            .arg(cold_lock.path().join(".lab.lock"))
            .status()
            .unwrap()
            .success()
    );
    let cold_s = cold_lock.path().to_str().unwrap();
    for args in [
        vec!["screen", case_s, "--lab-root", cold_s],
        vec!["analyze", raw_s, case_s, "--lab-root", cold_s],
        vec!["analyze", raw_s, case_s, "--log-lab", cold_s],
        vec!["replay", raw_s, "--lab-root", cold_s],
        vec!["replay", dir_s, "--lab-root", cold_s],
    ] {
        let start = Instant::now();
        let out = run_vlab(&args, true);
        assert!(start.elapsed() < limit, "hung on cold .lab.lock {args:?}");
        assert_eq!(out.status.code(), Some(2), "{args:?}: {out:?}");
    }

    for kind in ["cards", "journal"] {
        let lab = TempDir::new(&format!("fifo-cli-{kind}"));
        recant_lab::init(lab.path()).unwrap();
        let trap = if kind == "cards" {
            lab.path().join("cards/D.json")
        } else {
            lab.path().join("lab.db-journal")
        };
        assert!(
            Command::new("mkfifo")
                .arg(&trap)
                .status()
                .unwrap()
                .success()
        );
        let lab_s = lab.path().to_str().unwrap();
        for args in [
            vec!["screen", case_s, "--lab-root", lab_s],
            vec!["analyze", raw_s, case_s, "--lab-root", lab_s],
            vec!["replay", raw_s, "--lab-root", lab_s],
            vec!["replay", dir_s, "--lab-root", lab_s],
        ] {
            let start = Instant::now();
            let out = run_vlab(&args, true);
            assert!(start.elapsed() < limit, "hung on {kind} {args:?}");
            assert_eq!(out.status.code(), Some(2), "{args:?}: {out:?}");
            assert_unlocked(lab.path(), &args);
        }
    }
}

#[test]
fn round2_variant_symlinks_distant_ancestors_stem_explicit_and_distinct_run_ids() {
    let work = TempDir::new("round2-variants");
    let src = work.path().join("src");
    let runs_dir = src.join("sim-engine4-virtual-lab/runs");
    let inv_dir = runs_dir.join("invalid_pb0");
    fs::create_dir_all(&inv_dir).unwrap();

    let mut cfg = settings("dir_gated200ns_FF");
    cfg["corner"] = json!("FF");
    cfg["temp"] = json!(27.0);
    let doc = json!({"case": cfg, "passed": false, "slips": 5});
    let inv_case = inv_dir.join("dir_gated200ns_FF.json");
    let stem_case = runs_dir.join("invalid_foo.json");
    fs::write(&inv_case, doc.to_string()).unwrap();
    fs::write(&stem_case, doc.to_string()).unwrap();

    let lab = work.path().join("lab");
    let summary = recant_lab::ingest(&lab, &src, false, false).unwrap();
    assert_eq!(summary["engine4_runs"], 2);
    let queried = recant_lab::query(&lab, &recant_lab::Filters::default()).unwrap();
    let runs = queried["runs"].as_array().unwrap();
    let hash_for = |id: &str| {
        runs.iter().find(|r| r["run_id"] == id).unwrap()["params_hash"]
            .as_str()
            .unwrap()
            .to_owned()
    };
    let pb0_hash = hash_for("e4-invalid-pb0-dir-gated200ns-ff");
    let foo_hash = hash_for("e4-invalid-foo");
    assert_ne!(pb0_hash, foo_hash);

    let pass_raw = work.path().join("pass.raw");
    fs::write(&pass_raw, capture(1., 16, Fault::None, false)).unwrap();
    let lab_s = lab.to_str().unwrap();
    let pass_s = pass_raw.to_str().unwrap();

    let stem_screen = run_vlab(
        &["screen", stem_case.to_str().unwrap(), "--lab-root", lab_s],
        true,
    );
    assert_eq!(stem_screen.status.code(), Some(1), "{stem_screen:?}");
    let stem_body: Value = serde_json::from_slice(&stem_screen.stdout).unwrap();
    assert_eq!(stem_body["blocked"], true);
    assert_eq!(stem_body["params_hash"], foo_hash);

    let mut explicit_cfg = cfg.clone();
    explicit_cfg["netlist_variant"] = json!("invalid_pb0");
    let explicit_dir = work.path().join("explicit");
    fs::create_dir_all(&explicit_dir).unwrap();
    let explicit_case = explicit_dir.join("case.json");
    let explicit_raw = explicit_dir.join("case.raw");
    fs::write(&explicit_case, explicit_cfg.to_string()).unwrap();
    fs::write(&explicit_raw, capture(1., 16, Fault::None, false)).unwrap();
    let exp_case_s = explicit_case.to_str().unwrap();
    let exp_raw_s = explicit_raw.to_str().unwrap();

    let exp_plain = run_vlab(&["replay", exp_raw_s], true);
    assert_eq!(exp_plain.status.code(), Some(0), "{exp_plain:?}");
    let exp_screen = run_vlab(&["screen", exp_case_s, "--lab-root", lab_s], true);
    assert_eq!(exp_screen.status.code(), Some(1), "{exp_screen:?}");
    let exp_screen_body: Value = serde_json::from_slice(&exp_screen.stdout).unwrap();
    assert_eq!(exp_screen_body["params_hash"], pb0_hash);
    let exp_analyze = run_vlab(&["analyze", pass_s, exp_case_s, "--lab-root", lab_s], true);
    assert_eq!(exp_analyze.status.code(), Some(1), "{exp_analyze:?}");
    let exp_replay = run_vlab(&["replay", exp_raw_s, "--lab-root", lab_s], true);
    assert_eq!(exp_replay.status.code(), Some(1), "{exp_replay:?}");

    let ord_lab = work.path().join("ord-lab");
    let ord_inputs = recant_vlab::lab_gate::extract_inputs(&cfg, None).unwrap();
    let ord_hash = recant_lab::compute_params_hash(&ord_inputs.params).unwrap();
    recant_lab::log_run(
        &ord_lab,
        json!({
            "run_id": "ordinary-fail",
            "domain": ord_inputs.domain,
            "pdk": ord_inputs.pdk,
            "corner": ord_inputs.corner,
            "params": ord_inputs.params,
            "verdict": "FAIL"
        }),
        &[],
        None,
    )
    .unwrap();
    let distant_dir = work.path().join("invalid_work/a");
    fs::create_dir_all(&distant_dir).unwrap();
    let distant_case = distant_dir.join("case.json");
    let distant_raw = distant_dir.join("case.raw");
    fs::write(&distant_case, cfg.to_string()).unwrap();
    fs::write(&distant_raw, capture(1., 16, Fault::None, false)).unwrap();
    let ord_lab_s = ord_lab.to_str().unwrap();

    let dist_screen = run_vlab(
        &[
            "screen",
            distant_case.to_str().unwrap(),
            "--lab-root",
            ord_lab_s,
        ],
        true,
    );
    assert_eq!(dist_screen.status.code(), Some(1), "{dist_screen:?}");
    let dist_body: Value = serde_json::from_slice(&dist_screen.stdout).unwrap();
    assert_eq!(dist_body["blocked"], true);
    assert_eq!(dist_body["params_hash"], ord_hash);

    let dist_replay = run_vlab(
        &[
            "replay",
            distant_raw.to_str().unwrap(),
            "--lab-root",
            ord_lab_s,
        ],
        true,
    );
    assert_eq!(dist_replay.status.code(), Some(1), "{dist_replay:?}");
    let dist_replay_body: Value = serde_json::from_slice(&dist_replay.stdout).unwrap();
    assert_eq!(dist_replay_body["lab_blocked"], true);
    assert_eq!(dist_replay_body["lab_screen"]["params_hash"], ord_hash);

    let distinct_lab = work.path().join("distinct-lab");
    let v1_dir = work.path().join("invalid_pb0-v2");
    let v2_dir = work.path().join("invalid_pb0_v2");
    fs::create_dir_all(&v1_dir).unwrap();
    fs::create_dir_all(&v2_dir).unwrap();
    let v1_case = v1_dir.join("case.json");
    let v2_case = v2_dir.join("case.json");
    fs::write(&v1_case, cfg.to_string()).unwrap();
    fs::write(&v2_case, cfg.to_string()).unwrap();
    let distinct_lab_s = distinct_lab.to_str().unwrap();

    let log_v1 = run_vlab(
        &[
            "analyze",
            pass_s,
            v1_case.to_str().unwrap(),
            "--log-lab",
            distinct_lab_s,
        ],
        true,
    );
    assert_eq!(log_v1.status.code(), Some(0), "{log_v1:?}");
    let log_v2 = run_vlab(
        &[
            "analyze",
            pass_s,
            v2_case.to_str().unwrap(),
            "--log-lab",
            distinct_lab_s,
        ],
        true,
    );
    assert_eq!(log_v2.status.code(), Some(0), "{log_v2:?}");
    let logged = recant_lab::query(&distinct_lab, &recant_lab::Filters::default()).unwrap();
    let logged_runs = logged["runs"].as_array().unwrap();
    assert_eq!(logged_runs.len(), 2);
    assert_ne!(logged_runs[0]["run_id"], logged_runs[1]["run_id"]);
    assert_ne!(logged_runs[0]["params_hash"], logged_runs[1]["params_hash"]);

    #[cfg(unix)]
    {
        use std::os::unix::fs::symlink;
        let real_inv = work.path().join("real/invalid_pb0");
        fs::create_dir_all(&real_inv).unwrap();
        fs::write(real_inv.join("dir_gated200ns_FF.json"), doc.to_string()).unwrap();
        fs::write(
            real_inv.join("dir_gated200ns_FF.raw"),
            capture(1., 16, Fault::None, false),
        )
        .unwrap();
        let current_link = work.path().join("real/current");
        symlink(&real_inv, &current_link).unwrap();

        let sym_case = current_link.join("dir_gated200ns_FF.json");
        let sym_raw = current_link.join("dir_gated200ns_FF.raw");
        let sym_case_s = sym_case.to_str().unwrap();
        let sym_raw_s = sym_raw.to_str().unwrap();

        let sym_screen = run_vlab(&["screen", sym_case_s, "--lab-root", lab_s], true);
        assert_eq!(sym_screen.status.code(), Some(1), "{sym_screen:?}");
        let sym_screen_body: Value = serde_json::from_slice(&sym_screen.stdout).unwrap();
        assert_eq!(sym_screen_body["blocked"], true);
        assert_eq!(sym_screen_body["params_hash"], pb0_hash);

        let sym_analyze = run_vlab(&["analyze", pass_s, sym_case_s, "--lab-root", lab_s], true);
        assert_eq!(sym_analyze.status.code(), Some(1), "{sym_analyze:?}");
        let sym_analyze_body: Value = serde_json::from_slice(&sym_analyze.stdout).unwrap();
        assert_eq!(sym_analyze_body["lab_blocked"], true);
        assert_eq!(sym_analyze_body["lab_screen"]["params_hash"], pb0_hash);

        let sym_log = run_vlab(&["analyze", pass_s, sym_case_s, "--log-lab", lab_s], true);
        assert_eq!(sym_log.status.code(), Some(2), "{sym_log:?}");

        let ord_case = work.path().join("ord_shared.json");
        fs::write(&ord_case, cfg.to_string()).unwrap();
        let trace_fallback = run_vlab(
            &[
                "analyze",
                sym_raw_s,
                ord_case.to_str().unwrap(),
                "--lab-root",
                lab_s,
            ],
            true,
        );
        assert_eq!(trace_fallback.status.code(), Some(1), "{trace_fallback:?}");
        let tf_body: Value = serde_json::from_slice(&trace_fallback.stdout).unwrap();
        assert_eq!(tf_body["lab_blocked"], true);
        assert_eq!(tf_body["lab_screen"]["params_hash"], pb0_hash);

        let sym_replay = run_vlab(&["replay", sym_raw_s, "--lab-root", lab_s], true);
        assert_eq!(sym_replay.status.code(), Some(1), "{sym_replay:?}");
        let sym_batch = run_vlab(
            &[
                "replay",
                current_link.to_str().unwrap(),
                "--lab-root",
                lab_s,
            ],
            true,
        );
        assert_eq!(sym_batch.status.code(), Some(1), "{sym_batch:?}");

        let file_sym_root = work.path().join("file-sym/sim-engine4-virtual-lab/runs");
        let file_sym_pb0 = file_sym_root.join("invalid_pb0");
        fs::create_dir_all(&file_sym_pb0).unwrap();
        let file_sym_case = file_sym_pb0.join("case.json");
        let file_sym_stem = file_sym_root.join("invalid_foo.json");
        symlink(&ord_case, &file_sym_case).unwrap();
        symlink(&ord_case, &file_sym_stem).unwrap();

        for (sym_path, expected_hash) in [(&file_sym_case, &pb0_hash), (&file_sym_stem, &foo_hash)]
        {
            let sym_s = sym_path.to_str().unwrap();
            let scr = run_vlab(&["screen", sym_s, "--lab-root", lab_s], true);
            assert_eq!(scr.status.code(), Some(1), "{sym_s}: {scr:?}");
            let scr_body: Value = serde_json::from_slice(&scr.stdout).unwrap();
            assert_eq!(scr_body["blocked"], true);
            assert_eq!(scr_body["params_hash"], expected_hash.as_str());

            let an = run_vlab(&["analyze", pass_s, sym_s, "--lab-root", lab_s], true);
            assert_eq!(an.status.code(), Some(1), "{sym_s}: {an:?}");
            let an_body: Value = serde_json::from_slice(&an.stdout).unwrap();
            assert_eq!(an_body["lab_blocked"], true);
            assert_eq!(an_body["lab_screen"]["params_hash"], expected_hash.as_str());

            let lg = run_vlab(&["analyze", pass_s, sym_s, "--log-lab", lab_s], true);
            assert_eq!(lg.status.code(), Some(2), "{sym_s}: {lg:?}");
        }
    }
}
