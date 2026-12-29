use super::*;
use std::fs::OpenOptions;
use std::io::Write;
use std::os::unix::fs::MetadataExt;

#[test]
fn concurrent_cold_start_and_mixed_writers_preserve_every_record() {
    let tmp = tempdir().unwrap();
    let root = tmp.path().join("cold");
    let mut children = vec![];
    for i in 0..24 {
        children.push(
            lab(&root)
                .args([
                    "log-run",
                    "--run-id",
                    &format!("run-{i}"),
                    "--domain",
                    "simulation",
                    "--params",
                    &json!({"step":i,"copies":32}).to_string(),
                    "--verdict",
                    "FAIL",
                ])
                .spawn()
                .unwrap(),
        );
    }
    for child in children {
        checked(child.wait_with_output().unwrap(), 0);
    }
    let mut children = vec![];
    for i in 0..8 {
        children.push(
            lab(&root)
                .args([
                    "link",
                    "--src",
                    "hyp",
                    "--dst",
                    &format!("run-{i}"),
                    "--relation",
                    "REFUTED_BY",
                ])
                .spawn()
                .unwrap(),
        );
        children.push(
            original(&root)
                .args([
                    "log-card",
                    "--kind",
                    "HYP",
                    "--card-id",
                    &format!("case-{i}"),
                    "--domain",
                    "simulation",
                    "--title",
                    "New data",
                    "--summary",
                    "Review run",
                ])
                .stdout(Stdio::piped())
                .stderr(Stdio::piped())
                .spawn()
                .unwrap(),
        );
    }
    for child in children {
        checked(child.wait_with_output().unwrap(), 0);
    }
    let result = run(&root, &["stats"]);
    assert_eq!(result["runs"], 24);
    assert_eq!(result["edges"], 8);
    assert_eq!(result["cards"], 8);
    offsets(&root);
    let rebuilt = run(&root, &["rebuild"]);
    for t in ["runs", "cards", "edges"] {
        assert_eq!(rebuilt[t], result[t]);
        assert_eq!(rebuilt[format!("replayed_{t}")], result[t]);
    }
}

#[cfg(target_os = "linux")]
#[test]
fn sigkill_after_fsync_before_sqlite_commit_recovers_on_read_and_write() {
    use rustix::event::{PollFd, PollFlags, Timespec, poll};
    use rustix::fs::inotify;
    use std::os::unix::process::ExitStatusExt;
    let tmp = tempdir().unwrap();
    let root = tmp.path();
    run(root, &["init"]);
    for i in 1..=2 {
        let conn = db(root);
        conn.execute_batch("BEGIN IMMEDIATE").unwrap();
        let watch = inotify::init(inotify::CreateFlags::CLOEXEC).unwrap();
        inotify::add_watch(
            &watch,
            root.join("lab_runs.jsonl"),
            inotify::WatchFlags::CLOSE_WRITE,
        )
        .unwrap();
        let params = json!({"turns":i});
        let id = format!("killed-{i}");
        let mut child = lab(root)
            .args([
                "log-run",
                "--run-id",
                &id,
                "--domain",
                "simulation",
                "--params",
                &params.to_string(),
                "--verdict",
                "FAIL",
            ])
            .spawn()
            .unwrap();
        let event = poll(
            &mut [PollFd::new(&watch, PollFlags::IN)],
            Some(&Timespec {
                tv_sec: 5,
                tv_nsec: 0,
            }),
        )
        .unwrap();
        if event == 0 {
            let _ = child.kill();
            panic!(
                "mirror was not synced before SQLite write: {:?}",
                child.wait_with_output().unwrap()
            );
        }
        let lock = fs::File::open(root.join(".lab.lock")).unwrap();
        assert!(lock.try_lock().is_err());
        child.kill().unwrap();
        assert_eq!(child.wait().unwrap().signal(), Some(9));
        assert_eq!(
            conn.query_row("SELECT count(*) FROM runs WHERE run_id=?", [&id], |r| r
                .get::<_, i64>(0))
                .unwrap(),
            0
        );
        drop(conn);
        if i == 2 {
            log(root, "after", "PASS", &json!({"turns":3}));
            assert_eq!(
                db(root)
                    .query_row("SELECT count(*) FROM runs", [], |r| r.get::<_, i64>(0))
                    .unwrap(),
                3
            );
        }
        gate(root, &params, true);
        offsets(root);
    }
}

#[test]
fn python_card_and_edge_crash_tails_recover_before_update() {
    let tmp = tempdir().unwrap();
    let root = tmp.path();
    run(root, &["init"]);
    let result = python()
        .arg("-c")
        .arg(
            r#"
import os, signal, sys
from pathlib import Path
from scripts.lab import db, schema
root=Path(sys.argv[1])
with db.store_lock(root):
    db.append_jsonl_durable(root/'lab_cards.jsonl', schema.normalize_card(dict(
        card_id='D',domain='layout',kind='DEAD',title='Spacing',summary='Bad gap',
        reopen_condition='Check new spacing rules',tags=['gap','distance'])))
    db.append_jsonl_durable(root/'lab_edges.jsonl', schema.normalize_edge(dict(
        src_id='D',dst_id='measurement',relation='REFUTED_BY')))
    os.kill(os.getpid(), signal.SIGKILL)
"#,
        )
        .arg(root)
        .output()
        .unwrap();
    assert!(result.status.code().is_none(), "{result:?}");
    rejects(root, &["log-card", "--card-id", "D", "--tags", "gap"]);
    let q = run(root, &["query", "--format", "json"]);
    assert_eq!(q["edges"][0]["src_id"], "D");
    assert_eq!(q["cards"][0]["tags"], json!(["gap", "distance"]));
    assert!(root.join("cards/D.json").exists());
    offsets(root);
}

#[test]
fn corrupt_or_incomplete_tails_roll_back_all_tables() {
    let tmp = tempdir().unwrap();
    let root = tmp.path();
    run(root, &["init"]);
    write(
        root.join("lab_runs.jsonl"),
        "{\"run_id\":\"r\",\"verdict\":\"FAIL\",\"domain\":\"test\"}\n",
    );
    for bad in [
        b"{\"card_id\":\"torn".as_slice(),
        b"{bad}\n",
        b"\xff\n",
        b"[]\n",
        b"{}\n",
    ] {
        write(root.join("lab_cards.jsonl"), bad);
        for args in [
            &["check-retry", "--strict"][..],
            &["init"],
            &["rebuild", "--allow-shrink", "--allow-missing"],
            &[
                "link",
                "--src",
                "a",
                "--dst",
                "b",
                "--relation",
                "FEEDS_INTO",
            ],
        ] {
            rejects(root, args);
        }
        assert_eq!(
            db(root)
                .query_row("SELECT count(*) FROM runs", [], |r| r.get::<_, i64>(0))
                .unwrap(),
            0
        );
        assert_eq!(fs::metadata(root.join("lab_edges.jsonl")).unwrap().len(), 0);
    }
    write(root.join("lab_cards.jsonl"), "");
    assert_eq!(run(root, &["stats"])["runs"], 1);
    let mut f = OpenOptions::new()
        .append(true)
        .open(root.join("lab_runs.jsonl"))
        .unwrap();
    f.write_all(b"{}").unwrap();
    f.sync_all().unwrap();
    rejects(root, &["query"]);
}

#[test]
fn missing_or_corrupt_store_never_silently_initializes() {
    let tmp = tempdir().unwrap();
    let missing = tmp.path().join("missing");
    rejects(&missing, &["check-retry", "--strict"]);
    rejects(&missing, &["query"]);
    assert!(!missing.exists());
    let root = tmp.path();
    log(root, "failed", "BLOCK", &json!({"rows":22}));
    let database = root.join("lab.db");
    fs::remove_file(&database).unwrap();
    rejects(root, &["init"]);
    rejects(
        root,
        &[
            "log-run",
            "--run-id",
            "x",
            "--verdict",
            "PASS",
            "--domain",
            "simulation",
        ],
    );
    assert!(!database.exists());
    run(root, &["rebuild"]);
    gate(root, &json!({"rows":22}), true);
    write(&database, "damaged");
    rejects(root, &["check-retry", "--strict"]);
    run(root, &["rebuild"]);
    fs::remove_file(root.join("lab_cards.jsonl")).unwrap();
    rejects(root, &["init"]);
    rejects(root, &["query"]);
    assert!(!root.join("lab_cards.jsonl").exists());
}

#[test]
fn rebuild_requires_each_applicable_permission_and_preserves_live_database() {
    let tmp = tempdir().unwrap();
    let root = tmp.path();
    log(root, "failed", "RUNAWAY", &json!({"rows":1}));
    let path = root.join("lab.db");
    let inode = path.metadata().unwrap().ino();
    let mirror = root.join("lab_runs.jsonl");
    let good = fs::read(&mirror).unwrap();
    fs::remove_file(&mirror).unwrap();
    assert!(rejects(root, &["rebuild", "--allow-shrink"]).contains("--allow-missing"));
    assert!(rejects(root, &["rebuild", "--allow-missing"]).contains("--allow-shrink"));
    assert!(!mirror.exists());
    write(&mirror, "");
    rejects(root, &["stats"]);
    rejects(root, &["rebuild", "--allow-missing"]);
    assert_eq!(path.metadata().unwrap().ino(), inode);
    write(&mirror, good);
    let dir = root.join("cards");
    fs::remove_dir(&dir).unwrap();
    write(&dir, "obstructed");
    rejects(root, &["rebuild"]);
    assert_eq!(path.metadata().unwrap().ino(), inode);
    fs::remove_file(&dir).unwrap();
    fs::remove_file(&mirror).unwrap();
    run(root, &["rebuild", "--allow-shrink", "--allow-missing"]);
    assert_ne!(path.metadata().unwrap().ino(), inode);
    assert_eq!(run(root, &["stats"])["runs"], 0);
    offsets(root);
}

#[test]
fn corrupt_db_needs_shrink_approval_for_empty_replacement() {
    let tmp = tempdir().unwrap();
    let root = tmp.path();
    run(root, &["init"]);
    write(root.join("lab.db"), "corrupt lab database");
    rejects(root, &["rebuild"]);
    assert_eq!(run(root, &["rebuild", "--allow-shrink"])["runs"], 0);
    offsets(root);
}

#[test]
fn corrupt_edge_tail_does_not_publish_any_pending_card() {
    let tmp = tempdir().unwrap();
    let root = tmp.path();
    run(root, &["init"]);
    write(
        root.join("lab_cards.jsonl"),
        concat!(
            r#"{"card_id":"H","kind":"HYP","domain":"test","title":"Spacing","summary":"Check new spacing"}"#,
            "\n"
        ),
    );
    write(root.join("lab_edges.jsonl"), "{");
    rejects(root, &["stats"]);
    assert!(!root.join("cards/H.json").exists());
    write(root.join("lab_edges.jsonl"), "");
    assert_eq!(run(root, &["stats"])["cards"], 1);
    assert!(root.join("cards/H.json").exists());
    offsets(root);
}

#[cfg(unix)]
#[test]
fn fifo_and_symlink_to_fifo_mirrors_fail_immediately_and_release_lock() {
    use std::os::unix::fs::symlink;
    use std::time::{Duration, Instant};

    let make_fifo = |p: &Path| {
        let status = Command::new("mkfifo").arg(p).status().unwrap();
        assert!(status.success(), "mkfifo failed for {}", p.display());
    };
    let assert_unlocked = |root: &Path| {
        let lock_path = root.join(".lab.lock");
        if !lock_path.exists() {
            return;
        }
        let deadline = Instant::now() + Duration::from_millis(500);
        loop {
            let lock = fs::File::open(&lock_path).unwrap();
            if lock.try_lock().is_ok() {
                drop(lock);
                return;
            }
            assert!(Instant::now() < deadline, ".lab.lock remained held");
            std::thread::sleep(Duration::from_millis(5));
        }
    };
    let limit = Duration::from_secs(2);
    let params = json!({"vdd": 1.8});
    let sample_run =
        json!({"run_id":"fifo-run","domain":"virtual-lab","verdict":"PASS","params":params});

    for (mirror, via_symlink) in [
        ("lab_runs.jsonl", false),
        ("lab_cards.jsonl", false),
        ("lab_runs.jsonl", true),
    ] {
        let tmp = tempdir().unwrap();
        let root = tmp.path().join("store");
        recant_lab::init(&root).unwrap();
        let target = root.join(mirror);
        fs::remove_file(&target).unwrap();
        if via_symlink {
            let real_fifo = tmp.path().join("backing.fifo");
            make_fifo(&real_fifo);
            symlink(&real_fifo, &target).unwrap();
        } else {
            make_fifo(&target);
        }

        let t0 = Instant::now();
        assert!(recant_lab::check_retry(&root, "virtual-lab", &params, &[]).is_err());
        assert!(t0.elapsed() < limit, "check_retry blocked on {mirror}");
        assert_unlocked(&root);

        let t1 = Instant::now();
        assert!(recant_lab::log_run_strict(&root, sample_run.clone(), &[], None).is_err());
        assert!(t1.elapsed() < limit, "log_run_strict blocked on {mirror}");
        assert_unlocked(&root);

        let t2 = Instant::now();
        assert!(recant_lab::rebuild(&root, false, false).is_err());
        assert!(t2.elapsed() < limit, "rebuild blocked on {mirror}");
        assert_unlocked(&root);

        let t3 = Instant::now();
        assert!(recant_lab::RetryScreen::open(&root.join("lab.db")).is_err());
        assert!(
            t3.elapsed() < limit,
            "RetryScreen::open blocked on {mirror}"
        );
    }

    for mirror in ["lab_runs.jsonl", "lab_cards.jsonl"] {
        let tmp = tempdir().unwrap();
        let cold = tmp.path().join("cold");
        fs::create_dir_all(&cold).unwrap();
        make_fifo(&cold.join(mirror));

        let t0 = Instant::now();
        assert!(recant_lab::init(&cold).is_err());
        assert!(t0.elapsed() < limit, "cold init blocked on {mirror}");
        assert_unlocked(&cold);

        let t1 = Instant::now();
        assert!(recant_lab::log_run_strict(&cold, sample_run.clone(), &[], None).is_err());
        assert!(
            t1.elapsed() < limit,
            "cold log_run_strict blocked on {mirror}"
        );
        assert_unlocked(&cold);
    }

    let tmp = tempdir().unwrap();
    let card_root = tmp.path().join("card-fifo");
    recant_lab::init(&card_root).unwrap();
    fs::remove_file(card_root.join("lab_cards.jsonl")).unwrap();
    make_fifo(&card_root.join("cards/D.json"));
    let t0 = Instant::now();
    assert!(recant_lab::rebuild(&card_root, true, true).is_err());
    assert!(t0.elapsed() < limit, "rebuild blocked on FIFO card file");
    assert_unlocked(&card_root);

    let db_tmp = tempdir().unwrap();
    let db_root = db_tmp.path().join("db-fifo");
    recant_lab::init(&db_root).unwrap();
    fs::remove_file(db_root.join("lab.db")).unwrap();
    make_fifo(&db_root.join("lab.db"));
    let t0 = Instant::now();
    assert!(recant_lab::check_retry(&db_root, "virtual-lab", &params, &[]).is_err());
    assert!(recant_lab::log_run_strict(&db_root, sample_run.clone(), &[], None).is_err());
    assert!(recant_lab::rebuild(&db_root, false, false).is_err());
    assert!(recant_lab::RetryScreen::open(&db_root.join("lab.db")).is_err());
    assert!(t0.elapsed() < limit, "operations blocked on FIFO lab.db");
    assert_unlocked(&db_root);

    for via_symlink in [false, true] {
        let init_card_tmp = tempdir().unwrap();
        let init_card_root = init_card_tmp.path().join("init-card-fifo");
        recant_lab::init(&init_card_root).unwrap();
        let card_path = init_card_root.join("cards/D.json");
        if via_symlink {
            let backing = init_card_tmp.path().join("card.fifo");
            make_fifo(&backing);
            symlink(&backing, &card_path).unwrap();
        } else {
            make_fifo(&card_path);
        }
        let t0 = Instant::now();
        assert!(recant_lab::check_retry(&init_card_root, "virtual-lab", &params, &[]).is_err());
        assert!(recant_lab::log_run(&init_card_root, sample_run.clone(), &[], None).is_err());
        assert!(
            recant_lab::log_run_strict(&init_card_root, sample_run.clone(), &[], None).is_err()
        );
        assert!(recant_lab::rebuild(&init_card_root, false, false).is_err());
        assert!(recant_lab::RetryScreen::open(&init_card_root.join("lab.db")).is_err());
        assert!(
            t0.elapsed() < limit,
            "operations blocked on initialized FIFO cards/D.json"
        );
        assert_unlocked(&init_card_root);
    }

    for sidecar in ["lab.db-journal", "lab.db-wal", "lab.db-shm"] {
        let sc_tmp = tempdir().unwrap();
        let sc_root = sc_tmp.path().join("sidecar-fifo");
        recant_lab::init(&sc_root).unwrap();
        let sc_path = sc_root.join(sidecar);
        let _ = fs::remove_file(&sc_path);
        make_fifo(&sc_path);
        let t0 = Instant::now();
        assert!(recant_lab::check_retry(&sc_root, "virtual-lab", &params, &[]).is_err());
        assert!(recant_lab::log_run_strict(&sc_root, sample_run.clone(), &[], None).is_err());
        assert!(recant_lab::rebuild(&sc_root, false, false).is_err());
        assert!(recant_lab::RetryScreen::open(&sc_root.join("lab.db")).is_err());
        assert!(t0.elapsed() < limit, "operations blocked on FIFO {sidecar}");
        assert_unlocked(&sc_root);
    }

    let cold_lock_tmp = tempdir().unwrap();
    let cold_lock_root = cold_lock_tmp.path().join("cold-lock-fifo");
    fs::create_dir_all(&cold_lock_root).unwrap();
    make_fifo(&cold_lock_root.join(".lab.lock"));
    let t0 = Instant::now();
    assert!(recant_lab::init(&cold_lock_root).is_err());
    assert!(recant_lab::log_run_strict(&cold_lock_root, sample_run, &[], None).is_err());
    assert!(recant_lab::rebuild(&cold_lock_root, true, true).is_err());
    assert!(t0.elapsed() < limit, "operations blocked on FIFO .lab.lock");
}
