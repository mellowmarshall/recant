use super::*;

fn dead(root: &Path) {
    let data = json!({"card_id":"D-1","kind":"DEAD","domain":"virtual-lab",
        "title":"Slow ramp","summary":"Fails lock","reopen_condition":"Verify phase park with drive",
        "tags":["edge-launch","slow-ramp"],"evidence_ids":["slow"],
        "measured":{"match_rules":[{"name":"slow","all":[{"field":["launch","launch_mode"],"eq":"edge"},{"field":"ramp_s","gte":1e-6}]}]}});
    write(root.join("input.json"), data.to_string());
    json_output(
        lab(root)
            .args(["log-card", "--json"])
            .arg(root.join("input.json")),
    );
}

#[test]
fn title_edit_keeps_dead_rules_and_each_weakening_needs_a_real_reason() {
    let tmp = tempdir().unwrap();
    let root = tmp.path();
    dead(root);
    let edit = ["log-card", "--card-id", "D-1", "--title", "Slow edge"];
    assert_eq!(run(root, &edit)["changed"], true);
    assert_eq!(run(root, &edit)["changed"], false);
    let card = &run(root, &["query", "--format", "json"])["cards"][0];
    assert_eq!(card["tags"], json!(["edge-launch", "slow-ramp"]));
    assert_eq!(card["evidence_ids"], json!(["slow"]));
    assert_eq!(card["measured"]["match_rules"][0]["name"], "slow");
    let mirror = root.join("lab_cards.jsonl");
    let initial = fs::read(&mirror).unwrap();
    for (key, v) in [
        ("--kind", "WIN"),
        ("--kind", "HYP"),
        ("--domain", "other"),
        ("--tags", "slow-ramp"),
        ("--measured", "{}"),
        (
            "--measured",
            r#"{"match_rules":[{"name":"slow","all":[{"field":"ramp_s","gt":1e-6}]}]}"#,
        ),
    ] {
        let args = ["log-card", "--card-id", "D-1", key, v];
        assert!(rejects(root, &args).contains("--force"));
        rejects(
            root,
            &[&args[..], &["--force", "--reopen-reason", "place_holder"]].concat(),
        );
    }
    assert_eq!(initial, fs::read(&mirror).unwrap());
    let params = json!({"Launch_mode":" EDGE ","ramp_s":0.000001});
    gate(root, &params, true);
    gate(root, &json!({"launch":"oneshot","ramp_s":5e-6}), false);
    let r = run(
        root,
        &[
            "log-card",
            "--card-id",
            "D-1",
            "--kind",
            "HYP",
            "--force",
            "--reopen-reason",
            "Phase park was verified",
        ],
    );
    assert_eq!(r["card"]["reopen_condition"], "Phase park was verified");
    gate(root, &params, false);
    offsets(root);
}

#[test]
fn rejects_bad_ids_invisible_placeholders_and_non_finite_values() {
    let tmp = tempdir().unwrap();
    let root = tmp.path();
    for id in ["../escape", "a/b", "..", "bad card", ".", ""] {
        rejects(
            root,
            &[
                "log-card",
                "--card-id",
                id,
                "--domain",
                "thermal",
                "--title",
                "Gap",
                "--summary",
                "Bad gap",
                "--kind",
                "WIN",
            ],
        );
    }
    for reason in [
        Value::Null,
        json!(false),
        json!(0),
        json!([]),
        json!({}),
        json!(""),
        json!("   "),
        json!("."),
        json!("n/a"),
        json!("\u{200b}"),
        json!("tiny"),
        json!("place\u{200b}holder"),
    ] {
        let raw = json!({"card_id":"D","kind":"DEAD","title":"Gap","summary":"Bad","domain":"simulation","reopen_condition":reason});
        let file = root.join("bad.json");
        write(&file, raw.to_string());
        rejects(root, &["log-card", "--json", file.to_str().unwrap()]);
    }
    for bad in ["[]", "1", "null", r#"{"v":1e999}"#, r#"{"v":NaN}"#] {
        rejects(root, &["check-retry", "--strict", "--params", bad]);
    }
    assert_eq!(run(root, &["stats"])["cards"], 0);
}

#[test]
fn all_failed_verdicts_resist_parameter_and_verdict_changes() {
    let tmp = tempdir().unwrap();
    let root = tmp.path();
    for (index, failed) in ["FAIL", "RUNAWAY", "BLOCK"].into_iter().enumerate() {
        let params = json!({"steps":index+1});
        log(root, failed, failed, &params);
        gate(root, &params, true);
        let common = [
            "log-run",
            "--run-id",
            failed,
            "--domain",
            "simulation",
            "--verdict",
        ];
        for verdict in ["PASS", "INDEXED", "CONDITIONAL"] {
            let p = params.to_string();
            let args = [&common[..], &[verdict, "--params", &p]].concat();
            assert!(rejects(root, &args).contains("--force"));
            rejects(root, &[&args[..], &["--force"]].concat());
        }
        rejects(root, &[&common[..], &[failed, "--params", "{}"]].concat());
        let p = params.to_string();
        let forced = run(
            root,
            &[
                &common[..],
                &[
                    "PASS",
                    "--params",
                    &p,
                    "--force",
                    "--reopen-reason",
                    "New timing data verified",
                ],
            ]
            .concat(),
        );
        assert_eq!(
            forced["run"]["notes"],
            "[reopened: New timing data verified]"
        );
        gate(root, &params, false);
    }
    offsets(root);
}

#[test]
fn evidence_crosses_domains_but_tags_and_rules_obey_scope() {
    let tmp = tempdir().unwrap();
    let root = tmp.path();
    dead(root);
    let p = json!({"rows":17});
    log(root, "slow", "FAIL", &p);
    let r = run(
        root,
        &[
            "check-retry",
            "--domain",
            "thermal",
            "--params",
            &p.to_string(),
            "--format",
            "json",
        ],
    );
    assert_eq!(
        r["dead_cards"][0]["matched_on"],
        json!(["evidence_run:slow"])
    );
    for (domain, tags, expected) in [
        ("virtual-lab", "edge-launch,ramp,gf180,engine1,coil", false),
        ("virtual-lab", "EDGE-LAUNCH,slow-ramp", true),
        ("thermal", "edge-launch,slow-ramp", false),
    ] {
        let args = [
            "check-retry",
            "--domain",
            domain,
            "--tags",
            tags,
            "--format",
            "json",
        ];
        let result = run(root, &args);
        assert_eq!(result["blocked"], expected);
        assert_eq!(result, json_output(original(root).args(args)));
    }
    let again = log(root, "slow", "FAIL", &p);
    assert_eq!(again["warnings"]["blocked"], false);
    let another = log(root, "diff", "PASS", &p);
    assert_eq!(another["warnings"]["blocked"], true);
}

#[test]
fn export_and_missing_card_mirror_recovery_remain_rebuildable() {
    let tmp = tempdir().unwrap();
    let root = tmp.path();
    dead(root);
    let path = root.join("cards/D-1.json");
    let original = fs::read(&path).unwrap();
    fs::remove_file(&path).unwrap();
    assert_eq!(run(root, &["export-cards"])["cards"], 1);
    assert_eq!(original, fs::read(&path).unwrap());
    fs::remove_file(root.join("lab_cards.jsonl")).unwrap();
    rejects(root, &["rebuild", "--allow-shrink"]);
    run(root, &["rebuild", "--allow-missing"]);
    offsets(root);
    assert_eq!(run(root, &["rebuild"])["cards"], 1);
    gate(root, &json!({"launch":"edge","ramp_s":1e-6}), true);
}

#[test]
fn explicit_empty_parameters_cannot_hide_a_failed_run() {
    let tmp = tempdir().unwrap();
    let root = tmp.path();
    log(
        root,
        "empty",
        "FAIL",
        &json!({"tag":"one","coil_id":"coil"}),
    );
    gate(root, &json!({}), true);
    gate(root, &json!({"tag":"two","options":" "}), true);
    gate(root, &json!({"tag":"two","options":"new"}), false);
    gate(root, &json!({"netlist_variant":"other"}), false);
}

#[test]
fn library_and_binary_share_one_store_and_one_gate() {
    let tmp = tempdir().unwrap();
    let root = tmp.path().join("cold");
    recant_lab::ingest(&root, &root, true, false).unwrap();
    let params = json!({"freq_hz":1e6,"turns":12});
    let row = json!({"run_id":"trial","domain":"simulation","params":params,"verdict":"BLOCK"});
    recant_lab::log_run(&root, row, &[], None).unwrap();
    recant_lab::link(
        &root,
        json!({"src_id":"trial","dst_id":"HYP-002","relation":"FEEDS_INTO"}),
    )
    .unwrap();
    gate(&root, &params, true);
    let q = recant_lab::query(
        &root,
        &recant_lab::Filters {
            verdict: "BLOCK".into(),
            ..Default::default()
        },
    )
    .unwrap();
    assert_eq!(
        q,
        run(&root, &["query", "--verdict", "BLOCK", "--format", "json"])
    );
    assert_eq!(
        recant_lab::check_retry(&root, "", &params, &[]).unwrap()["failed_runs"][0]["run_id"],
        "trial"
    );
    offsets(&root);
}

#[test]
fn malformed_card_edits_cannot_disable_retries_or_run_logging() {
    let tmp = tempdir().unwrap();
    let root = tmp.path();
    dead(root);
    let mirror = root.join("lab_cards.jsonl");
    let standalone = root.join("cards/D-1.json");
    let rows = fs::read(&mirror).unwrap();
    let card = fs::read(&standalone).unwrap();
    let before = run(root, &["query", "--format", "json"]);
    for (rules, message) in [
        (json!({}), "match_rules must be an array"),
        (json!([{"all":"x"}]), "expected an all array"),
        (
            json!([{"all":[{"field":"absent","eq":1},{"field":"v","near":5}]}]),
            "unknown match rule operator",
        ),
    ] {
        let measured = json!({"match_rules":rules}).to_string();
        let err = rejects(
            root,
            &[
                "log-card",
                "--card-id",
                "D-1",
                "--measured",
                &measured,
                "--force",
                "--reopen-reason",
                "New probe measurements",
            ],
        );
        assert!(err.contains(message), "{err}");
        assert_eq!(rows, fs::read(&mirror).unwrap());
        assert_eq!(card, fs::read(&standalone).unwrap());
        assert_eq!(before, run(root, &["query", "--format", "json"]));
    }
    gate(root, &json!({"launch":"edge","ramp_s":1e-6}), true);
    log(root, "next", "FAIL", &json!({"sample":45}));
    gate(root, &json!({"sample":45}), true);
    offsets(root);
}

#[test]
fn array_rules_match_python_and_integer_bounds_remain_exact() {
    let tmp = tempdir().unwrap();
    let root = tmp.path();
    let large = "9".repeat(400);
    let measured = format!(
        r#"{{"match_rules":[
        {{"all":[{{"field":"pair","eq":[1.0,2]}}]}},
        {{"all":[{{"field":"steps","gte":9007199254740993}},{{"field":"steps","lte":9007199254740993}}]}},
        {{"all":[{{"field":"upper","gte":{large}}}]}},
        {{"all":[{{"field":"lower","lte":-{large}}}]}}
    ]}}"#
    );
    run(
        root,
        &[
            "log-card",
            "--card-id",
            "D-limits",
            "--kind",
            "DEAD",
            "--domain",
            "simulation",
            "--title",
            "Probe limits",
            "--summary",
            "Outside limits",
            "--reopen-condition",
            "Measure a new probe",
            "--measured",
            &measured,
        ],
    );
    run(root, &["rebuild"]);
    for (pair, blocked) in [(json!([1, 2]), true), (json!([1, 3]), false)] {
        let params = json!({"pair":pair});
        gate(root, &params, blocked);
        let raw = params.to_string();
        let args = ["check-retry", "--params", &raw, "--format", "json"];
        assert_eq!(run(root, &args), json_output(original(root).args(args)));
    }
    for n in 9007199254740992_u64..=9007199254740994 {
        gate(root, &json!({"steps":n}), n == 9007199254740993);
    }
    for (field, sign) in [("upper", ""), ("lower", "-")] {
        for (digits, blocked) in [(399, false), (400, true), (401, true)] {
            let raw = format!(r#"{{"{field}":{sign}{}}}"#, "9".repeat(digits));
            gate(root, &serde_json::from_str(&raw).unwrap(), blocked);
        }
    }
}
