use super::*;

const FILES: [&str; 5] = [
    "lab.db",
    "lab_runs.jsonl",
    "lab_cards.jsonl",
    "lab_edges.jsonl",
    "cards/D.json",
];

fn seed(root: &Path) {
    log(root, "first", "FAIL", &json!({"vb":0}));
    log(root, "second", "PASS", &json!({"vb":1}));
    run(
        root,
        &[
            "log-card",
            "--card-id",
            "D",
            "--kind",
            "DEAD",
            "--domain",
            "simulation",
            "--title",
            "Power failure",
            "--summary",
            "Missing supply",
            "--reopen-condition",
            "Review supply trace",
        ],
    );
}

fn copy_store(source: &Path, dest: &Path) {
    fs::create_dir_all(dest.join("cards")).unwrap();
    for name in FILES {
        let path = source.join(name);
        if path.exists() {
            fs::copy(path, dest.join(name)).unwrap();
        }
    }
}

fn snapshot(root: &Path) -> [Option<Vec<u8>>; 5] {
    FILES.map(|name| fs::read(root.join(name)).ok())
}

const MISSING: u8 = 1;
const SHRINK: u8 = 2;
const BOTH: u8 = MISSING | SHRINK;

fn args(flags: u8) -> Vec<&'static str> {
    let mut args = vec!["rebuild"];
    if flags & MISSING != 0 {
        args.push("--allow-missing");
    }
    if flags & SHRINK != 0 {
        args.push("--allow-shrink");
    }
    args
}

fn prepare(root: &Path, scenario: &str) {
    let [db, runs, cards, edges, card] = FILES.map(|name| root.join(name));
    let remove = |p: &Path| fs::remove_file(p).unwrap();
    match scenario {
        "complete" => {}
        "missing-empty-mirror" => remove(&edges),
        "missing-runs" => remove(&runs),
        "recoverable-cards" => remove(&cards),
        "lost-cards" => {
            remove(&cards);
            remove(&card);
        }
        "empty-runs" => write(runs, ""),
        "trimmed-runs" => {
            let content = fs::read_to_string(&runs).unwrap();
            write(runs, format!("{}\n", content.lines().next().unwrap()));
        }
        "empty-cards" => write(cards, ""),
        "missing-db" => remove(&db),
        "cold-missing-edges" => {
            remove(&db);
            remove(&edges);
        }
        "corrupt-db" => write(db, "corrupt"),
        "corrupt-empty" | "corrupt-empty-missing" => {
            write(db, "corrupt");
            write(runs, "");
            write(cards, "");
            remove(&card);
            if scenario == "corrupt-empty-missing" {
                remove(&edges);
            }
        }
        _ => panic!("unexpected scenario {scenario}"),
    }
}

#[test]
fn thirteen_rebuild_scenarios_match_python_under_all_four_flag_combinations() {
    let tmp = tempdir().unwrap();
    let base = tmp.path().join("seed");
    seed(&base);
    for (scenario, required) in [
        ("complete", 0),
        ("missing-empty-mirror", MISSING),
        ("missing-runs", BOTH),
        ("recoverable-cards", MISSING),
        ("lost-cards", BOTH),
        ("empty-runs", SHRINK),
        ("trimmed-runs", SHRINK),
        ("empty-cards", SHRINK),
        ("missing-db", 0),
        ("cold-missing-edges", MISSING),
        ("corrupt-db", 0),
        ("corrupt-empty", SHRINK),
        ("corrupt-empty-missing", BOTH),
    ] {
        let source = tmp.path().join(scenario);
        copy_store(&base, &source);
        prepare(&source, scenario);
        for flags in 0..=BOTH {
            let root = source.join(format!("rust-{flags}"));
            let py = source.join(format!("python-{flags}"));
            copy_store(&source, &root);
            copy_store(&source, &py);
            let before = snapshot(&root);
            let args = args(flags);
            let rust = lab(&root).args(&args).output().unwrap();
            let python = original(&py).args(&args).output().unwrap();
            let expected = i32::from(flags & required != required);
            assert_eq!(
                rust.status.code(),
                Some(expected),
                "{scenario} {args:?} {rust:?}"
            );
            assert_eq!(
                python.status.code(),
                Some(expected),
                "{scenario} {args:?} {python:?}"
            );
            if expected == 0 {
                let actual: Value = serde_json::from_slice(&rust.stdout).unwrap();
                assert_eq!(
                    actual,
                    serde_json::from_slice::<Value>(&python.stdout).unwrap(),
                    "{scenario} {args:?}"
                );
                offsets(&root);
                let stats = run(&root, &["stats"]);
                for table in ["runs", "cards", "edges"] {
                    assert_eq!(actual[table], stats[table], "{scenario} {args:?}");
                }
                if scenario == "recoverable-cards" {
                    assert_eq!(run(&root, &["rebuild"])["cards"], 1);
                }
            } else {
                assert_eq!(
                    snapshot(&root),
                    before,
                    "changed files on rejection: {scenario} {args:?}"
                );
            }
        }
    }
}

#[test]
fn standalone_cards_survive_without_both_overrides_when_database_is_unavailable() {
    let tmp = tempdir().unwrap();
    let base = tmp.path().join("seed");
    seed(&base);
    for corrupt in [false, true] {
        for flags in 0..=BOTH {
            let root = tmp.path().join(format!("corrupt-{corrupt}-{flags}"));
            copy_store(&base, &root);
            if corrupt {
                write(root.join("lab.db"), "corrupt");
            } else {
                fs::remove_file(root.join("lab.db")).unwrap();
            }
            write(root.join("lab_cards.jsonl"), "");
            let before = snapshot(&root);
            if flags == BOTH {
                let result = run(&root, &args(flags));
                assert_eq!(result["cards"], 0);
                assert!(!root.join("cards/D.json").exists());
                offsets(&root);
            } else {
                let error = rejects(&root, &args(flags));
                assert!(error.contains("--allow-missing") && error.contains("--allow-shrink"));
                assert_eq!(snapshot(&root), before);
            }
        }
    }
}

#[test]
fn orphaned_sqlite_wal_shm_and_journal_cannot_replay_into_replacement() {
    let tmp = tempdir().unwrap();
    for mode in ["WAL", "DELETE"] {
        let root = tmp.path().join(mode);
        seed(&root);
        checked(
            python()
                .arg("-c")
                .arg(
                    r#"
import os, sqlite3, sys
db = sqlite3.connect(sys.argv[1])
mode = sys.argv[2]
db.execute("PRAGMA journal_mode=" + mode)
db.execute("UPDATE runs SET verdict='PASS'")
if mode == "WAL":
    db.commit()
os._exit(0)
"#,
                )
                .arg(root.join("lab.db"))
                .arg(mode)
                .output()
                .unwrap(),
            0,
        );
        let sidecars = if mode == "WAL" {
            vec!["lab.db-wal", "lab.db-shm"]
        } else {
            vec!["lab.db-journal"]
        };
        fs::remove_file(root.join("lab.db")).unwrap();
        for file in &sidecars {
            assert!(root.join(file).metadata().unwrap().len() > 0);
        }
        assert_eq!(run(&root, &["rebuild"])["runs"], 2);
        for file in &sidecars {
            assert!(!root.join(file).exists());
        }
        gate(&root, &json!({"vb":0}), true);
        offsets(&root);
    }
}

#[test]
fn missing_store_meta_explains_recovery_and_init_replays_offsets() {
    let tmp = tempdir().unwrap();
    let root = tmp.path();
    seed(root);
    db(root).execute("DROP TABLE store_meta", []).unwrap();
    for args in [&["check-retry", "--strict"][..], &["query"], &["stats"]] {
        let error = rejects(root, args);
        assert!(
            error.contains("missing store_meta table, run init or rebuild"),
            "{error}"
        );
    }
    run(root, &["init"]);
    offsets(root);
    gate(root, &json!({"vb":0}), true);
}

#[test]
fn standalone_cards_need_both_flags_even_with_a_readable_database() {
    let tmp = tempdir().unwrap();
    let base = tmp.path().join("seed");
    seed(&base);
    for setup in ["init", "log-run", "no-tables", "other-card"] {
        for flags in 0..=BOTH {
            let root = tmp.path().join(format!("{setup}-{flags}"));
            let card = root.join("cards/D.json");
            write(&card, fs::read(base.join("cards/D.json")).unwrap());
            match setup {
                "init" => {
                    run(&root, &["init"]);
                }
                "log-run" => {
                    log(&root, "unrelated", "PASS", &json!({}));
                }
                "no-tables" => {
                    db(&root).execute_batch("PRAGMA user_version=1").unwrap();
                    for name in &FILES[1..4] {
                        write(root.join(name), "");
                    }
                }
                "other-card" => {
                    run(
                        &root,
                        &[
                            "log-card",
                            "--card-id",
                            "K",
                            "--kind",
                            "HYP",
                            "--domain",
                            "simulation",
                            "--title",
                            "Clock",
                            "--summary",
                            "Check clocks",
                        ],
                    );
                }
                _ => unreachable!(),
            }
            let before = snapshot(&root);
            if flags == BOTH {
                run(&root, &args(flags));
                assert!(!card.exists());
                offsets(&root);
            } else {
                let error = rejects(&root, &args(flags));
                assert!(error.contains("--allow-missing") && error.contains("--allow-shrink"));
                assert_eq!(snapshot(&root), before);
            }
        }
    }
}

#[test]
fn init_discards_orphaned_sidecars_only_after_checking_empty_mirrors() {
    let tmp = tempdir().unwrap();
    let root = tmp.path();
    let files = ["lab.db-wal", "lab.db-shm", "lab.db-journal"].map(|name| root.join(name));
    for path in &files {
        write(path, "orphaned");
    }
    write(root.join("lab_runs.jsonl"), "populated");
    rejects(root, &["init"]);
    assert!(files.iter().all(|p| p.exists()));
    write(root.join("lab_runs.jsonl"), "");
    run(root, &["init"]);
    assert!(files.iter().all(|p| !p.exists()));
    offsets(root);
}

#[test]
fn rebuild_preserves_each_failed_run_and_its_parameters_until_shrink_is_allowed() {
    for (verdict, key, replacement) in [
        ("FAIL", "verdict", "PASS"),
        ("BLOCK", "verdict", "CONDITIONAL"),
        ("RUNAWAY", "verdict", "INDEXED"),
        ("FAIL", "run_id", "other"),
        ("FAIL", "params_json", r#"{"vb":1}"#),
    ] {
        let tmp = tempdir().unwrap();
        let root = tmp.path();
        let params = json!({"vb":0});
        log(root, "first", verdict, &params);
        let mirror = root.join("lab_runs.jsonl");
        let original = fs::read(&mirror).unwrap();
        let mut row: Value = serde_json::from_slice(&original).unwrap();
        row[key] = replacement.into();
        write(&mirror, format!("{row}\n"));
        if replacement == "PASS" {
            assert_eq!(fs::read(&mirror).unwrap().len(), original.len());
        }
        let before = snapshot(root);
        for flags in [0, MISSING] {
            assert!(rejects(root, &args(flags)).contains("--allow-shrink"));
            assert_eq!(snapshot(root), before);
        }
        assert_eq!(run(root, &args(SHRINK))["runs"], 1);
        offsets(root);
        gate(root, &params, key == "run_id");
        assert_eq!(run(root, &args(0))["runs"], 1);
    }
}

#[test]
fn changing_a_card_id_without_reducing_count_requires_shrink() {
    let tmp = tempdir().unwrap();
    let root = tmp.path();
    seed(root);
    let mirror = root.join("lab_cards.jsonl");
    let mut card: Value = serde_json::from_slice(&fs::read(&mirror).unwrap()).unwrap();
    card["card_id"] = "E".into();
    write(&mirror, format!("{card}\n"));
    for flags in [0, MISSING] {
        let before = snapshot(root);
        assert!(rejects(root, &args(flags)).contains("--allow-shrink"));
        assert_eq!(snapshot(root), before);
        assert!(!root.join("cards/E.json").exists());
    }
    assert_eq!(run(root, &args(SHRINK))["cards"], 1);
    assert!(!root.join("cards/D.json").exists());
    assert!(root.join("cards/E.json").exists());
    offsets(root);
}

#[test]
fn retry_screen_rejects_missing_or_unreconciled_mirrors_until_recovery() {
    let tmp = tempdir().unwrap();
    let source = tmp.path().join("source");
    seed(&source);
    for name in ["lab_runs.jsonl", "lab_cards.jsonl"] {
        let root = tmp.path().join(name);
        run(&root, &["init"]);
        let open = || recant_lab::RetryScreen::open(&root.join("lab.db"));
        open().unwrap();
        let mirror = root.join(name);
        fs::remove_file(&mirror).unwrap();
        assert!(open().err().unwrap().to_string().contains(name));
        fs::copy(source.join(name), &mirror).unwrap();
        let before = snapshot(&root);
        assert!(open().err().unwrap().to_string().contains(name));
        assert_eq!(snapshot(&root), before);
        let failed = name == "lab_runs.jsonl";
        let params = json!({"vb":0});
        gate(&root, &params, failed);
        assert_eq!(open().unwrap().blocked(&params).unwrap(), failed);
        offsets(&root);
        write(mirror, "");
        assert!(open().err().unwrap().to_string().contains(name));
    }
}

#[test]
fn rebuild_keeps_dead_cards_and_their_match_rules() {
    for (kind, measured) in [
        ("WIN", json!({})),
        ("HYP", json!({})),
        ("DEAD", json!({})),
        ("DEAD", json!({"match_rules":[]})),
        (
            "DEAD",
            json!({"match_rules":[{"all":[{"field":"vb","gte":4}]}]}),
        ),
    ] {
        let tmp = tempdir().unwrap();
        let root = tmp.path();
        seed(root);
        let mirror = root.join("lab_cards.jsonl");
        let mut card: Value = serde_json::from_slice(&fs::read(&mirror).unwrap()).unwrap();
        card["measured_json"] = json!({"match_rules":[{"all":[{"field":"vb","gte":2}]}]})
            .to_string()
            .into();
        write(&mirror, format!("{card}\n"));
        run(root, &args(0));
        let params = json!({"vb":3});
        gate(root, &params, true);
        card["kind"] = kind.into();
        card["measured_json"] = measured.to_string().into();
        write(&mirror, format!("{card}\n"));
        let before = snapshot(root);
        for flags in [0, MISSING] {
            assert!(rejects(root, &args(flags)).contains("--allow-shrink"));
            assert_eq!(snapshot(root), before);
        }
        run(root, &args(SHRINK));
        offsets(root);
        gate(root, &params, false);
    }
}

#[test]
fn rebuild_protects_normalized_dead_tags() {
    let tmp = tempdir().unwrap();
    let root = tmp.path();
    seed(root);
    let mirror = root.join("lab_cards.jsonl");
    let mut card: Value = serde_json::from_slice(&fs::read(&mirror).unwrap()).unwrap();
    let mut tags = |list: Value| {
        card["tags_json"] = list.to_string().into();
        write(&mirror, format!("{card}\n"));
    };
    let check = ["check-retry", "--tags", "edge-launch,slow-ramp"];
    tags(json!(["edge-launch", "slow-ramp"]));
    run(root, &args(0));
    tags(json!([" SLOW-RAMP ", "edge-launch"]));
    run(root, &args(0));
    assert!(checked(lab(root).args(check).output().unwrap(), 0).contains("BLOCKED"));
    for list in [json!(["edge-launch", "fast-ramp"]), json!(["edge-launch"])] {
        tags(list);
        let before = snapshot(root);
        assert!(rejects(root, &args(0)).contains("--allow-shrink"));
        assert_eq!(snapshot(root), before);
    }
    run(root, &args(SHRINK));
    assert!(checked(lab(root).args(check).output().unwrap(), 0).contains("CLEAR"));
}

#[test]
fn explicit_shrink_can_replace_a_corrupt_live_rule() {
    let tmp = tempdir().unwrap();
    let root = tmp.path();
    seed(root);
    db(root)
        .execute(
            "UPDATE cards SET measured_json=?1 WHERE card_id='D'",
            [json!({"match_rules":[{"all":[]}]}).to_string()],
        )
        .unwrap();
    rejects(root, &args(0));
    assert_eq!(run(root, &args(SHRINK))["cards"], 1);
    assert_eq!(run(root, &args(0))["cards"], 1);
    offsets(root);
}
