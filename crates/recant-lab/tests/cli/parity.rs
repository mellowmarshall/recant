use super::*;
use recant_lab::{compute_params_hash, normalize_params};

fn schema(root: &Path) -> Vec<(String, String)> {
    db(root)
        .prepare("SELECT name,sql FROM sqlite_master WHERE sql IS NOT NULL ORDER BY name")
        .unwrap()
        .query_map([], |r| Ok((r.get(0)?, r.get(1)?)))
        .unwrap()
        .collect::<rusqlite::Result<_>>()
        .unwrap()
}

#[test]
fn python_canonical_hash_vectors_and_cli_bytes() {
    let tmp = tempdir().unwrap();
    let root = tmp.path();
    let mut cases=vec![
        r#"{"Rows":32.0,"freq_hz":1e6,"coil":" rm8 ","options":"","coil_json":null,"coil_id":"x","tag":"a","rel_case":"dir/a","run_tag":"a","timestamp":"unused"}"#.to_owned(),
        r#"{"rows":32,"FREQ_HZ":1000000,"coil":"rm8","tag":"b","path":"other","run_id":"different"}"#.to_owned(),
        r#"{"vdd":1.80,"ONE":1.0,"bool":true,"empty":"  ","a":-0.0,"corner":"TT","ramp_s":1e-6}"#.to_owned(),
        r#"{" µH ":0.000012,"𝄞":{"a":null,"tag":"t","ns":4e-9},"C":"\u007f入口","list":[null,"",false,0.0001,1.0]}"#.to_owned(),
        r#"{"x":[1.2345678901234567,1e-7,-1e-5,1e16,1e100,184467440737095516190,5e-324],"netlist_variant":"invalid_pb0"}"#.to_owned(),
        r#"{" RUN_ID ":"abc","x":1,"X":2,"y":{"file":"z","artifact_path":"unused","created_at":"unused","ratio":0.3333333333333333}}"#.to_owned(),
        "{}".to_owned(),
        r#"{"vb":-0,"array":[-0,-0.0]}"#.to_owned(),
        r#"{"vb":0,"array":[0,0]}"#.to_owned(),
        r#"{" Options ":" trtol=7 reltol=3e-5 ","steps":400,"tag":"tol_tight_TT"}"#.to_owned(),
        r#"{"steps":400,"options":" "}"#.to_owned(),
    ];
    let explicit_cases = cases.len();
    for exponent in -320..=280 {
        cases.push(format!(r#"{{"frequency":-3.141592653589793e{exponent}}}"#));
    }
    let file = root.join("vectors.json");
    write(&file, format!("[{}]", cases.join(",")));
    let expected = json_output(
        python()
            .arg("-c")
            .arg(
                r#"
from scripts.lab import schema
import json, sys
with open(sys.argv[1]) as f:
    print(json.dumps([schema.compute_params_hash(x) for x in json.load(f)]))
"#,
            )
            .arg(file),
    );
    assert_eq!(expected[0], expected[1]);
    assert_eq!(expected[7], expected[8]);
    assert_ne!(expected[9], expected[10]);
    for (index, case) in cases.iter().enumerate() {
        let params: Value = serde_json::from_str(case).unwrap();
        assert_eq!(
            compute_params_hash(&params).unwrap(),
            expected[index],
            "{case}"
        );
        if index < explicit_cases {
            let row = log(root, &format!("case-{index}"), "PASS", &params);
            assert_eq!(row["run"]["params_hash"], expected[index], "{case}");
        }
    }
    assert_eq!(
        normalize_params(&json!({" Options ":"change","Mode":" keep ","coil_id":"x"})).unwrap(),
        json!({"mode":"keep","options":"change"})
    );
}

#[test]
fn sqlite_schema_jsonl_and_pretty_files_match_python_byte_for_byte() {
    let tmp = tempdir().unwrap();
    let rust = tmp.path().join("rust");
    let py = tmp.path().join("py");
    let run_file = tmp.path().join("run.json");
    let card_file = tmp.path().join("card.json");
    write(
        &run_file,
        r#"{"run_id":"trial-01","created_at":"2026-01-01T01:02:03Z","engine":"engine4-virtual-lab","domain":"virtual-lab","corner":"TT","pdk":"gf180","params":{"vdd":1.8,"Rows":32.0,"tag":"test","launch":"edge","ramp_s":1e-6,"coil_h":0.0002},"metrics":{"err":2.3e-05,"score":1.0,"valid":true},"params_hash":"wrong","artifact_paths":["trial.json","trial.json"],"notes":"scope Δ","verdict":"FAIL"}"#,
    );
    write(
        &card_file,
        r#"{"card_id":"DEAD-1","updated_at":"2026-01-01T01:02:03Z","kind":"DEAD","domain":"virtual-lab","tags":["launch","slow"],"title":"Ramp Δ","summary":"Failed lock","measured":{"match_rules":[{"name":"slow","all":[{"field":"ramp_s","gte":1e-6}]}]},"reopen_condition":"Measure three corners","evidence_ids":["trial-01"]}"#,
    );
    for (command, file) in [("log-run", &run_file), ("log-card", &card_file)] {
        let args = [command, "--json", file.to_str().unwrap()];
        let a = json_output(lab(&rust).args(args));
        let b = json_output(original(&py).args(args));
        for key in ["run", "card", "warnings", "changed", "preserved"] {
            assert_eq!(a[key], b[key]);
        }
    }
    assert_eq!(schema(&rust), schema(&py));
    for rel in ["lab_runs.jsonl", "lab_cards.jsonl", "cards/DEAD-1.json"] {
        assert_eq!(
            fs::read_to_string(rust.join(rel)).unwrap(),
            fs::read_to_string(py.join(rel)).unwrap(),
            "{rel}"
        );
    }
    let edge = run(
        &rust,
        &[
            "link",
            "--src",
            "DEAD-1",
            "--dst",
            "trial-01",
            "--relation",
            "REFUTED_BY",
            "--notes",
            "Measured Δ",
        ],
    );
    checked(python().arg("-c").arg("from scripts.lab import db; from pathlib import Path; import json,sys; db.link_records(Path(sys.argv[1]),json.loads(sys.argv[2]))").arg(&py).arg(edge["edge"].to_string()).output().unwrap(),0);
    assert_eq!(
        fs::read(rust.join("lab_edges.jsonl")).unwrap(),
        fs::read(py.join("lab_edges.jsonl")).unwrap()
    );
    offsets(&py);
    offsets(&rust);
    let query = [
        "query", "--format", "json", "--kind", "DEAD", "--limit", "1",
    ];
    let before = json_output(original(&py).args(query));
    assert_eq!(before, run(&rust, &query));
    assert_eq!(before, run(&py, &query));
    assert_eq!(before, json_output(original(&rust).args(query)));
    fs::remove_file(py.join("lab.db")).unwrap();
    run(&py, &["rebuild"]);
    json_output(original(&rust).arg("rebuild"));
    assert_eq!(before, json_output(original(&py).args(query)));
    assert_eq!(before, run(&rust, &query));
    let args = ["query", "--tag", "slow"];
    assert_eq!(
        checked(lab(&rust).args(args).output().unwrap(), 0),
        checked(original(&py).args(args).output().unwrap(), 0)
    );
    assert_eq!(schema(&rust), schema(&py));
}

#[test]
fn nonempty_options_are_physical_across_both_writers_and_rebuild() {
    let tmp = tempdir().unwrap();
    let root = tmp.path();
    let raw = r#"{"case":32,"options":"trtol=7 reltol=3e-5"}"#;
    let params: Value = serde_json::from_str(raw).unwrap();
    let original_run = json_output(original(root).args([
        "log-run",
        "--run-id",
        "old",
        "--domain",
        "simulation",
        "--verdict",
        "FAIL",
        "--params",
        raw,
    ]));
    gate(root, &params, true);
    gate(root, &json!({"case":32}), false);
    let new = log(root, "new", "FAIL", &params);
    assert_eq!(new["run"]["params_json"], raw);
    assert_eq!(
        new["run"]["params_hash"],
        original_run["run"]["params_hash"]
    );
    let plain = log(root, "plain", "FAIL", &json!({"case":33,"options":""}));
    assert_eq!(plain["run"]["params_json"], r#"{"case":33}"#);
    run(root, &["rebuild"]);
    gate(root, &params, true);
    gate(root, &json!({"case":32,"options":"new"}), false);
    gate(root, &json!({"case":33,"options":" "}), true);
    gate(root, &json!({"case":33,"options":"changed"}), false);
    gate(
        root,
        &json!({"case":33,"netlist_variant":"invalid_case"}),
        false,
    );
    let args = ["check-retry", "--format", "json", "--params", raw];
    let retry = run(root, &args);
    assert_eq!(retry, json_output(original(root).args(args)));
    assert_eq!(retry["failed_runs"].as_array().unwrap().len(), 2);
}

#[test]
fn signed_integer_zero_blocks_both_ways_and_numeric_metadata_matches_python() {
    for (logged, proposed) in [("-0", "0"), ("0", "-0")] {
        let tmp = tempdir().unwrap();
        let root = tmp.path().join("rust");
        let py = tmp.path().join("py");
        let file = tmp.path().join("run.json");
        write(
            &file,
            format!(
                r#"{{"run_id":"zero","created_at":"2026-01-01T00:00:00Z","domain":"simulation","verdict":"FAIL",
            "params":{{"vb":{logged}}},"metrics":{{"voltage":-0,"zeros":[-0,-0.0]}},"corner":1.0,"pdk":180,"notes":1e-6}}"#
            ),
        );
        let args = ["log-run", "--json", file.to_str().unwrap()];
        let result = run(&root, &args);
        assert_eq!(result["run"], json_output(original(&py).args(args))["run"]);
        assert_eq!(result["run"]["params_json"], r#"{"vb":0}"#);
        assert_eq!(
            result["run"]["metrics_json"],
            r#"{"voltage":0,"zeros":[0,-0.0]}"#
        );
        let proposal = format!(r#"{{"vb":{proposed}}}"#);
        let args = ["check-retry", "--strict", "--params", &proposal];
        let out = checked(lab(&root).args(args).output().unwrap(), 2);
        assert!(out.contains("BLOCKED"));
        run(&root, &["rebuild"]);
        assert_eq!(checked(lab(&root).args(args).output().unwrap(), 2), out);
        assert_eq!(
            fs::read(root.join("lab_runs.jsonl")).unwrap(),
            fs::read(py.join("lab_runs.jsonl")).unwrap()
        );
    }
}

#[test]
fn all_public_dead_card_predicates_match_python() {
    let tmp = tempdir().unwrap();
    let root = tmp.path();
    json_output(original(root).arg("ingest-program"));
    let screen = recant_lab::RetryScreen::open(&root.join("lab.db")).unwrap();
    for case in [
        json!({"ferrite":"Fair Rite 67","gapped":false}),
        json!({"mesh":"5x5","freq_mhz":250}),
        json!({"g1_filaments":1,"freq_mhz":251}),
        json!({"clamp_c":220}),
        json!({"dualgate":true,"vdd_v":3.3}),
        json!({"co7_nm":149}),
        json!({"xor_mask":"Residual XOR"}),
        json!({"lut_rows":8,"cached_pulse":true}),
        json!({"port_resistor_ohm":25}),
        json!({"launch_mode":"edge","ramp_s":1e-6}),
        json!({"rotated":false,"mim_trim":false}),
        json!({"direction":"REVERSE","drive_scratch_zero":false}),
        json!({"launch":"oneshot","ramp_s":5e-6}),
        json!({"co7_nm":150}),
        json!({"temp_clamp_c":true}),
        json!({"g1_filaments":true,"freq_mhz":251}),
    ] {
        let s = case.to_string();
        let args = ["check-retry", "--params", &s, "--format", "json"];
        let reference = json_output(original(root).args(args));
        assert_eq!(run(root, &args), reference, "{case}");
        assert_eq!(
            screen.blocked(&case).unwrap(),
            reference["blocked"],
            "{case}"
        );
        gate(root, &case, reference["blocked"] == true);
    }
}

#[test]
fn numeric_card_and_run_metadata_survive_cli_and_rebuild() {
    let tmp = tempdir().unwrap();
    let root = tmp.path();
    let input = root.join("input.json");
    let path = input.to_str().unwrap();
    write(
        &input,
        r#"{"run_id":"r","domain":"simulation","verdict":"PASS",
        "host":0,"git_sha":12345678901234567890,"branch":12.5}"#,
    );
    let run_row = run(root, &["log-run", "--json", path]);
    assert_eq!(run_row["run"]["host"], "0");
    assert_eq!(run_row["run"]["git_sha"], "12345678901234567890");
    assert_eq!(run_row["run"]["branch"], "12.5");
    write(
        &input,
        r#"{"card_id":"D","kind":"HYP","domain":"simulation",
        "title":"Clock","summary":"Check clock limits","root_cause":0,
        "consensus":0.75,"validity_bounds":1e-6,"thread_link":9876}"#,
    );
    let card = run(root, &["log-card", "--json", path]);
    assert_eq!(card["card"]["root_cause"], "0");
    assert_eq!(card["card"]["consensus"], "0.75");
    assert_eq!(card["card"]["validity_bounds"], "1e-06");
    assert_eq!(card["card"]["thread_link"], "9876");
    let before = run(root, &["query", "--format", "json"]);
    run(root, &["rebuild"]);
    assert_eq!(before, run(root, &["query", "--format", "json"]));
}
