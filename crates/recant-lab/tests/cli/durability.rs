use super::*;
use std::fs::{File, OpenOptions};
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
        let lock = File::open(root.join(".lab.lock")).unwrap();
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
fn no_single_flag_authorizes_missing_empty_mirror_or_shrink_alone() {
    let tmp = tempdir().unwrap();
    let root = tmp.path();
    log(root, "one", "FAIL", &json!({"width":4}));
    fs::remove_file(root.join("lab_edges.jsonl")).unwrap();
    for flag in ["--allow-shrink", "--allow-missing"] {
        rejects(root, &["rebuild", flag]);
        assert!(!root.join("lab_edges.jsonl").exists());
    }
    run(root, &["rebuild", "--allow-missing", "--allow-shrink"]);
    write(root.join("lab_runs.jsonl"), "");
    for flag in ["--allow-shrink", "--allow-missing"] {
        rejects(root, &["rebuild", flag]);
    }
    assert_eq!(
        db(root)
            .query_row("SELECT count(*) FROM runs", [], |r| r.get::<_, i64>(0))
            .unwrap(),
        1
    );
    assert_eq!(
        run(root, &["rebuild", "--allow-missing", "--allow-shrink"])["runs"],
        0
    );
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
