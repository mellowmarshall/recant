use super::*;

fn compare(root: &Path, py: &Path) {
    for name in ["runs", "cards", "edges"] {
        let read = |dir: &Path| {
            fs::read_to_string(dir.join(format!("lab_{name}.jsonl")))
                .unwrap()
                .lines()
                .map(|line| {
                    let mut row: Value = serde_json::from_str(line).unwrap();
                    for k in ["created_at", "updated_at"] {
                        row.as_object_mut().unwrap().remove(k);
                    }
                    row
                })
                .collect::<Vec<_>>()
        };
        let (a, b) = (read(root), read(py));
        assert_eq!(a.len(), b.len(), "{name}");
        for (left, right) in a.iter().zip(b.iter()) {
            assert_eq!(left, right, "{name}");
        }
    }
    offsets(root);
    offsets(py);
}

#[test]
fn raw_engine4_failures_and_invalid_variant_have_exact_retry_parity() {
    let tmp = tempdir().unwrap();
    let root = tmp.path().join("lab");
    let py = tmp.path().join("reference");
    let src = tmp.path().join("src");
    let dir = src.join("sim-engine4-virtual-lab/runs");
    let mut case = json!({"tag":"probe_chip_TT","corner":"TT","vdd":1.8,"options":"",
        "launch":"oneshot","ramp_s":5e-6,"freq_hz":1e6,"coil_h":2e-4,
        "probes":[["b_obs","passive"]],"observer":true,"board_trim_pf":[0.0,1.32,2.54,0.0]});
    write(
        dir.join("probe_chip_TT.json"),
        json!({"case":case,"passed":true,"started":true,
        "energy":{"ports_core_fJ":310.0},"logic":{"word_errors":0}})
        .to_string(),
    );
    write(
        dir.join("invalid_pb0/probe_chip_TT.json"),
        json!({"case":case,"passed":false,"error":"StepError: pb0"}).to_string(),
    );
    let mut failed = case.clone();
    failed["corner"] = "SS".into();
    failed["tag"] = "dir_SS".into();
    write(
        dir.join("dir_SS.json"),
        json!({"case":failed,"passed":false,"slips":5,"logic":{"word_errors":3}}).to_string(),
    );
    let mut tight = case.clone();
    tight["tag"] = "tol_tight_TT".into();
    tight["steps"] = 400.into();
    tight["options"] = "trtol=7 reltol=3e-5".into();
    write(
        dir.join("tol_tight_TT.json"),
        json!({"case":tight,"passed":false}).to_string(),
    );
    let summary = json_output(
        lab(&root)
            .args(["ingest-engines", "--source-root"])
            .arg(&src),
    );
    assert_eq!(summary["engine4_runs"], 4);
    json_output(
        original(&py)
            .args(["ingest-program", "--source-root"])
            .arg(&src),
    );
    compare(&root, &py);
    case["coil_id"] = "alternate".into();
    case["tag"] = "other".into();
    case["rel_case"] = "case".into();
    case["freq_hz"] = 1000000.into();
    let mut variant = case.clone();
    variant["netlist_variant"] = "invalid_pb0".into();
    for (p, blocked) in [
        (&case, false),
        (&failed, true),
        (&variant, true),
        (&tight, true),
    ] {
        gate(&root, p, blocked);
        let path = tmp.path().join("params.json");
        write(&path, p.to_string());
        let args = [
            "check-retry",
            "--domain",
            "virtual-lab",
            "--params-file",
            path.to_str().unwrap(),
            "--format",
            "json",
        ];
        assert_eq!(run(&root, &args), json_output(original(&root).args(args)));
    }
    failed["options"] = "solver override".into();
    gate(&root, &failed, false);
    tight["options"] = "".into();
    gate(&root, &tight, false);
    let res = json_output(
        lab(&root)
            .args(["ingest-program", "--source-root"])
            .arg(&src),
    );
    assert_eq!(res["runs_preserved"], 4);
    assert_eq!(res["runs_changed"], 0);
}

#[test]
fn program_ingest_matches_python_for_reports_artifacts_and_engine_summaries() {
    let tmp = tempdir().unwrap();
    let root = tmp.path().join("lab");
    let py = tmp.path().join("reference");
    let src = tmp.path().join("src");
    let review = src.join("sim-engine1-review-r2/artifacts");
    write(review.join("round2_measurements.json"),json!({"commit":"123456789abcdef",
        "grouped_50k":{"circuit":"row","physical_mos":50000,"warm_speedup":5.23451,"core_err_pct":0.0042},
        "mac_verify":[{"physical_mos":2304,"warm_speedup":2.534,"with_setup_speedup":1.152}],
        "linux":{"row":{"fast_bit_errors":1,"warm_speedup":4.5},"verify":[{"physical_mos":50000,"warm_speedup":5.6}]},
        "sensitivity":{"baseline":{"core_err_pct":0.002},"lut":{"core_err_pct":0.1}}}).to_string());
    write(
        review.join("round2_asap7.json"),
        r#"{"pdk":"asap7","f_clk_hz":1e6,"cells":[{"error":0.2}]}"#,
    );
    write(
        src.join("sim-engine3-spice-check/adder.cir"),
        "* deck\n.end\n",
    );
    write(
        src.join("sim-engine3-spice-check/live_test.log"),
        "LIVE_NGSPICE adder2_3_2 | fwd E_del= 5.0fJ E_net= 0.5fJ eta=90.0% | rev E_del= 6.0fJ E_net= 1.0fJ eta=83.33%\ntest result: ok. 1 passed; 0 failed;\n",
    );
    write(
        src.join("sim-engine3-spice-check/run_clean.log"),
        "ALL_NGSPICE_CLEAN\n",
    );
    write(
        src.join("sim-engine3-review-r2/measures.txt"),
        "adder2_fwd a b exact_match True 4 measurements 5 0.5 -0.02 90.1234 88.0 ideal []\n",
    );
    write(
        src.join("sim-engine3-review-r2/island.json"),
        r#"{"name":"adder4","passed":true}"#,
    );
    write(
        src.join("sim-engine3-review-r3/recovery.txt"),
        "adder E_del_fJ 5 E_net_fJ 0.5 recovery_pct 90.004\nscratch digital zero:\nResults match both runs\n",
    );
    write(
        src.join("sim-engine3-review-r3/remote.log"),
        "12345678abcd123\nreview\n",
    );
    write(
        src.join("moonshot4-test/REPORT.md"),
        "# Moonshot 4\n\n## Conclusion\n\n**PASS (Verified).**\n",
    );
    write(
        src.join("track6-mac-2d-pex/nested.json"),
        r#"{"status":"PASS","auto":[{"ok":true},{"ok":false}]}"#,
    );
    write(
        src.join("track6-mac-2d-pex/plain_dump.json"),
        r#"{"area_um2":9413.1,"bbox_um":[100,90]}"#,
    );
    write(src.join("track6-mac-2d-pex/bad.json"), "{broken");
    write(
        src.join("track1-reversible-discovery/routeb/oracle.json"),
        r#"{"status":"PASS","verified":true}"#,
    );
    let args = ["ingest-program", "--source-root", src.to_str().unwrap()];
    let mut result = run(&root, &args);
    let reference = json_output(original(&py).args(args));
    result["data_root"] = json!(py);
    assert_eq!(result, reference);
    assert_eq!(result["skipped_unparseable_json"], 1);
    assert_eq!(result["engine3_runs"], 4);
    compare(&root, &py);
    run(
        &root,
        &[
            "link",
            "--src",
            "DEAD-005",
            "--dst",
            "HYP-005",
            "--relation",
            "FEEDS_INTO",
            "--notes",
            "Manual link",
        ],
    );
    run(
        &root,
        &[
            "log-card",
            "--card-id",
            "WIN-001",
            "--title",
            "Manual title",
        ],
    );
    let second = run(&root, &args);
    assert_eq!(second["edges_changed"], 0);
    assert_eq!(second["cards_preserved"], 17);
    let q = run(&root, &["query", "--format", "json", "--text", "manual"]);
    assert_eq!(q["cards"][0]["title"], "Manual title");
    let q = run(&root, &["query", "--format", "json"]);
    assert!(
        q["edges"]
            .as_array()
            .unwrap()
            .iter()
            .any(|e| e["notes"] == "Manual link")
    );
}

#[test]
fn no_measurements_do_not_promote_engine3() {
    let tmp = tempdir().unwrap();
    let src = tmp.path().join("src");
    let dir = src.join("sim-engine3-spice-check");
    fs::create_dir_all(&dir).unwrap();
    for n in 0..=1 {
        if n == 1 {
            write(dir.join("only.cir"), "* deck\n.end\n");
        }
        let root = tmp.path().join(n.to_string());
        let result = json_output(
            lab(&root)
                .args(["ingest-engines", "--source-root"])
                .arg(&src),
        );
        assert_eq!(result["engine3_runs"], n);
        let q = run(
            &root,
            &["query", "--format", "json", "--domain", "simulation"],
        );
        let cards = q["cards"].as_array().unwrap();
        assert!(!cards.iter().any(|c| c["card_id"] == "WIN-002"));
        let card = cards.iter().find(|c| c["card_id"] == "HYP-002").unwrap();
        assert_eq!(
            card["measured"],
            if n == 0 {
                json!({})
            } else {
                json!({"local_cir_decks":1})
            }
        );
        assert_eq!(card["evidence_ids"].as_array().unwrap().len(), n);
    }
}

#[test]
fn batch_prevalidation_rejects_late_weakening_before_any_append() {
    let tmp = tempdir().unwrap();
    let root = tmp.path();
    log(
        root,
        "report-moonshot4-bad",
        "FAIL",
        &json!({"directory":"moonshot4-bad","kind":"report"}),
    );
    write(
        root.join("moonshot4-bad/REPORT.md"),
        "# Report\n**PASS.**\n",
    );
    write(
        root.join("moonshot1-other/extra.json"),
        r#"{"passed":true}"#,
    );
    let path = root.join("lab_runs.jsonl");
    let before = fs::read(&path).unwrap();
    rejects(root, &["ingest-engines", "--overwrite-manual"]);
    assert_eq!(before, fs::read(&path).unwrap());
    assert_eq!(run(root, &["stats"])["cards"], 0);
    offsets(root);
}

#[test]
fn virtual_lab_variant_matches_ingest_and_ignores_ordinary_dirs() {
    let tmp = tempdir().unwrap();
    let root = tmp.path();
    let cases = [
        (
            PathBuf::from("invalid_pb0/dir_gated200ns_FF.json"),
            Some("invalid_pb0"),
        ),
        (
            root.join("work/sim-engine4-virtual-lab/runs/invalid_pb0/dir_gated200ns_FF.json"),
            Some("invalid_pb0"),
        ),
        (
            root.join("work/sim-engine4-virtual-lab/runs/invalid_pb0/sub/case.json"),
            Some("invalid_pb0"),
        ),
        (
            root.join("work/sim-engine4-virtual-lab/runs/invalid_foo.json"),
            Some("invalid_foo"),
        ),
        (
            root.join("work/sim-engine4-virtual-lab/runs/sub/invalid_foo.json"),
            None,
        ),
        (
            root.join("work/invalid_pb0/traces/dir_gated200ns_FF.raw"),
            Some("invalid_pb0"),
        ),
        (
            root.join("invalid_outer/sim-engine4-virtual-lab/runs/dir_gated200ns_FF.json"),
            None,
        ),
        (root.join("invalid_work/a/case.json"), None),
        (root.join("invalid_work/a/traces/case.raw"), None),
        (PathBuf::from("invalid_pb0/../dir_gated200ns_FF.json"), None),
        (PathBuf::from("runs/dir_gated200ns_FF.json"), None),
        (PathBuf::from("dir_gated200ns_FF.json"), None),
        (PathBuf::from("invalid_pb0.json"), None),
    ];
    for (input, expected) in cases {
        assert_eq!(
            recant_lab::virtual_lab_variant(&input).as_deref(),
            expected,
            "{}",
            input.display()
        );
    }

    let src = root.join("src");
    let runs_dir = src.join("sim-engine4-virtual-lab/runs");
    let case = json!({"tag":"invalid_foo","corner":"TT","vdd":1.8,"freq_hz":1e6});
    write(
        runs_dir.join("invalid_foo.json"),
        json!({"case": case, "passed": false}).to_string(),
    );
    let rust_lab = root.join("rust-lab");
    let py_lab = root.join("py-lab");
    let summary = json_output(
        lab(&rust_lab)
            .args(["ingest-engines", "--source-root"])
            .arg(&src),
    );
    assert_eq!(summary["engine4_runs"], 1);
    json_output(
        original(&py_lab)
            .args(["ingest-program", "--source-root"])
            .arg(&src),
    );
    compare(&rust_lab, &py_lab);
    let q = run(&rust_lab, &["query", "--format", "json"]);
    assert_eq!(q["runs"][0]["params"]["netlist_variant"], "invalid_foo");

    #[cfg(unix)]
    {
        use std::os::unix::fs::symlink;
        let real_inv = root.join("real/invalid_pb0");
        fs::create_dir_all(&real_inv).unwrap();
        let file = real_inv.join("case.json");
        fs::write(&file, "{}").unwrap();
        let link = root.join("real/current");
        symlink(&real_inv, &link).unwrap();
        assert_eq!(
            recant_lab::virtual_lab_variant(&link.join("case.json")).as_deref(),
            Some("invalid_pb0")
        );

        let ordinary = root.join("ordinary.json");
        fs::write(
            &ordinary,
            json!({"case": case, "passed": false}).to_string(),
        )
        .unwrap();
        let sym_src = root.join("sym-src");
        let sym_runs = sym_src.join("sim-engine4-virtual-lab/runs");
        let sym_pb0 = sym_runs.join("invalid_pb0");
        fs::create_dir_all(&sym_pb0).unwrap();
        let file_sym_dir = sym_pb0.join("case.json");
        let file_sym_stem = sym_runs.join("invalid_foo.json");
        symlink(&ordinary, &file_sym_dir).unwrap();
        symlink(&ordinary, &file_sym_stem).unwrap();
        assert_eq!(
            recant_lab::virtual_lab_variant(&file_sym_dir).as_deref(),
            Some("invalid_pb0")
        );
        assert_eq!(
            recant_lab::virtual_lab_variant(&file_sym_stem).as_deref(),
            Some("invalid_foo")
        );

        let sym_rust_lab = root.join("sym-rust-lab");
        let sym_py_lab = root.join("sym-py-lab");
        let sym_summary = json_output(
            lab(&sym_rust_lab)
                .args(["ingest-engines", "--source-root"])
                .arg(&sym_src),
        );
        assert_eq!(sym_summary["engine4_runs"], 2);
        json_output(
            original(&sym_py_lab)
                .args(["ingest-program", "--source-root"])
                .arg(&sym_src),
        );
        compare(&sym_rust_lab, &sym_py_lab);
    }
}
