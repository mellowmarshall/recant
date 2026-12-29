use super::*;
use crate::lab_gate::{LabGateError, default_run_id, extract_inputs, log_verdict, screen};
use std::{
    fs,
    path::{Path, PathBuf},
    sync::atomic::{AtomicU64, Ordering},
};

struct TempDir(PathBuf);

impl TempDir {
    fn new(label: &str) -> Self {
        static SEQ: AtomicU64 = AtomicU64::new(0);
        let id = SEQ.fetch_add(1, Ordering::Relaxed);
        let dir = std::env::temp_dir().join(format!(
            "vlab-lab-gate-{}-{}-{id}",
            label,
            std::process::id()
        ));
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

fn dead_edge_card() -> Value {
    json!({
        "card_id": "DEAD-EDGE-1",
        "kind": "DEAD",
        "domain": "virtual-lab",
        "title": "Slow edge launch ramp",
        "summary": "Edge launch fails for ramp >= 1 us",
        "root_cause": "Tank slips on slow edge rise",
        "reopen_condition": "Verified pre-launch phase park across corners",
        "tags": ["edge-launch", "slow-ramp"],
        "measured": {
            "match_rules": [{
                "name": "slow_edge",
                "all": [
                    {"field": "launch", "eq": "edge"},
                    {"field": "ramp_s", "gte": 1e-6}
                ]
            }]
        }
    })
}

fn dead_deck_vio_card() -> Value {
    json!({
        "card_id": "DEAD-VIO-1",
        "kind": "DEAD",
        "domain": "virtual-lab",
        "title": "High IO supply stress",
        "summary": "Deck vio >= 5 V overstresses standard IO",
        "root_cause": "Gate oxide overvoltage",
        "reopen_condition": "Verified thick-oxide IO cell across corners",
        "measured": {
            "match_rules": [{
                "name": "high_vio",
                "all": [{"field": "vio", "gte": 5}]
            }]
        }
    })
}

#[test]
fn extract_inputs_matches_ingest_params_and_preserves_deck_fields() {
    let mut flat = case();
    flat["tag"] = json!("run-a");
    flat["coil_json"] = json!("catalog/local.json");
    flat["vio"] = json!(5.5);
    flat["options"] = json!("trtol=7 reltol=3e-5");
    flat["steps"] = json!(400);
    flat["esd_ohm"] = json!(120.0);
    flat["well_ohm"] = json!(80.0);

    let mut inner = flat.clone();
    inner["tag"] = json!("run-b");
    inner["vdd"] = json!(1.80);
    inner["freq_hz"] = json!(1000000);
    let wrapped = json!({
        "domain": "virtual-lab",
        "pdk": "gf180",
        "tags": ["edge-launch", "Edge-Launch", "slow-ramp"],
        "case": inner
    });

    let a = extract_inputs(&flat, None).unwrap();
    let b = extract_inputs(&wrapped, None).unwrap();
    assert_eq!(a.domain, "virtual-lab");
    assert_eq!(a.pdk, "gf180");
    assert_eq!(a.corner, "TT");
    assert_eq!(b.tags, vec!["edge-launch", "slow-ramp"]);
    assert_eq!(a.params, b.params);
    assert_eq!(
        a.params,
        recant_lab::virtual_lab_params(&flat, None).unwrap()
    );
    assert_eq!(
        recant_lab::compute_params_hash(&a.params).unwrap(),
        recant_lab::compute_params_hash(&recant_lab::virtual_lab_params(&wrapped, None).unwrap())
            .unwrap()
    );
    assert_eq!(a.params["vio"], json!(5.5));
    assert_eq!(a.params["options"], json!("trtol=7 reltol=3e-5"));
    assert_eq!(a.params["steps"], json!(400));
    assert_eq!(a.params["esd_ohm"], json!(120));
    assert_eq!(a.params["well_ohm"], json!(80));
    assert!(a.params.get("coil_json").is_none());
    assert!(a.params.get("tag").is_none());

    let mut other_options = flat.clone();
    other_options["options"] = json!("trtol=3");
    let c = extract_inputs(&other_options, None).unwrap();
    assert_ne!(
        recant_lab::compute_params_hash(&a.params).unwrap(),
        recant_lab::compute_params_hash(&c.params).unwrap()
    );

    let inv = extract_inputs(&flat, Some(Path::new("invalid_pb0/dir_gated200ns_FF.json"))).unwrap();
    let ord = extract_inputs(&flat, Some(Path::new("runs/dir_gated200ns_FF.json"))).unwrap();
    let distant = extract_inputs(&flat, Some(Path::new("invalid_work/a/case.json"))).unwrap();
    assert_eq!(inv.params["netlist_variant"], json!("invalid_pb0"));
    assert!(ord.params.get("netlist_variant").is_none());
    assert!(distant.params.get("netlist_variant").is_none());
    assert_eq!(
        inv.params,
        recant_lab::virtual_lab_params(&flat, Some("invalid_pb0")).unwrap()
    );
    assert_eq!(ord.params, a.params);
    assert_eq!(distant.params, a.params);
    assert_ne!(
        recant_lab::compute_params_hash(&inv.params).unwrap(),
        recant_lab::compute_params_hash(&ord.params).unwrap()
    );

    let mut explicit_variant = flat.clone();
    explicit_variant["netlist_variant"] = json!("invalid_pb0");
    let exp = extract_inputs(&explicit_variant, Some(Path::new("runs/case.json"))).unwrap();
    assert_eq!(exp.params["netlist_variant"], json!("invalid_pb0"));
    assert_eq!(exp.params, inv.params);

    assert!(matches!(
        extract_inputs(&json!([]), None),
        Err(LabGateError::InvalidInput(_))
    ));
    assert!(matches!(
        extract_inputs(&json!({"case": case(), "tags": [123]}), None),
        Err(LabGateError::InvalidInput(_))
    ));
    let mut bad_flat = case();
    bad_flat["tags"] = json!(["a"]);
    assert!(matches!(
        extract_inputs(&bad_flat, None),
        Err(LabGateError::InvalidInput(_))
    ));
    let overflow: Value = serde_json::from_str(&format!(
        r#"{{"case":{}}}"#,
        case()
            .to_string()
            .replace("\"vdd\":1.8", "\"vdd\":1.8,\"quad_limit_deg\":1e999")
    ))
    .unwrap();
    assert!(matches!(
        extract_inputs(&overflow, None),
        Err(LabGateError::InvalidInput(_))
    ));
}

#[test]
fn missing_root_populated_mirrors_and_orphaned_sidecars_fail_closed() {
    let parent = TempDir::new("missing-root");
    let nonexistent = parent.path().join("does-not-exist");
    let c = case();
    assert!(matches!(
        screen(&nonexistent, &c, None),
        Err(LabGateError::CorruptOrUnreadableStore(_))
    ));

    let dir = TempDir::new("missing-db");
    let root = dir.path();
    let clear = screen(root, &c, None).unwrap();
    assert_eq!(clear["blocked"], false);
    assert_eq!(clear["dead_cards"], json!([]));
    assert_eq!(clear["failed_runs"], json!([]));

    for name in ["lab_runs.jsonl", "lab_cards.jsonl", "lab_edges.jsonl"] {
        let p = root.join(name);
        fs::write(&p, "").unwrap();
        assert_eq!(screen(root, &c, None).unwrap()["blocked"], false);
        fs::write(&p, b"{}\n").unwrap();
        let err = screen(root, &c, None).unwrap_err();
        assert!(
            matches!(err, LabGateError::MissingDbWithMirrors(_))
                && err.to_string().contains(name)
                && err.to_string().contains("recant-lab rebuild"),
            "{err}"
        );
        fs::remove_file(&p).unwrap();
        fs::create_dir(&p).unwrap();
        assert!(matches!(
            screen(root, &c, None),
            Err(LabGateError::MissingDbWithMirrors(_))
        ));
        fs::remove_dir(&p).unwrap();
    }

    for sidecar in ["lab.db-wal", "lab.db-shm", "lab.db-journal"] {
        let p = root.join(sidecar);
        fs::write(&p, b"wal-bytes").unwrap();
        let err = screen(root, &c, None).unwrap_err();
        assert!(
            matches!(err, LabGateError::MissingDbWithMirrors(_))
                && err.to_string().contains(sidecar)
                && err.to_string().contains("recant-lab rebuild"),
            "{err}"
        );
        assert!(matches!(
            log_verdict(
                root,
                "r-sidecar",
                &c,
                None,
                &json!({"passed": true}),
                false,
                None
            ),
            Err(LabGateError::MissingDbWithMirrors(_))
        ));
        fs::remove_file(&p).unwrap();
    }

    let cards = root.join("cards");
    fs::create_dir(&cards).unwrap();
    assert_eq!(screen(root, &c, None).unwrap()["blocked"], false);
    fs::write(cards.join("DEAD-1.json"), b"{}").unwrap();
    let err = screen(root, &c, None).unwrap_err();
    assert!(
        matches!(err, LabGateError::MissingDbWithMirrors(_))
            && err.to_string().contains("cards/*.json")
            && err.to_string().contains("recant-lab rebuild"),
        "{err}"
    );
    assert!(matches!(
        log_verdict(
            root,
            "r-cards",
            &c,
            None,
            &json!({"passed": true}),
            false,
            None
        ),
        Err(LabGateError::MissingDbWithMirrors(_))
    ));
}

#[cfg(unix)]
#[test]
fn unreadable_mirrors_fail_closed_with_or_without_db() {
    use std::fs::Permissions;
    use std::os::unix::fs::{MetadataExt, PermissionsExt};

    let dir = TempDir::new("unreadable");
    let root = dir.path();
    if root.metadata().unwrap().uid() == 0 {
        return;
    }
    let c = case();
    for name in ["lab_runs.jsonl", "lab_cards.jsonl"] {
        let p = root.join(name);
        fs::write(&p, "").unwrap();
        fs::set_permissions(&p, Permissions::from_mode(0o000)).unwrap();
        assert!(matches!(
            screen(root, &c, None),
            Err(LabGateError::MissingDbWithMirrors(_))
        ));
        fs::set_permissions(&p, Permissions::from_mode(0o600)).unwrap();
        fs::remove_file(&p).unwrap();
    }

    let db_dir = TempDir::new("unreadable-with-db");
    recant_lab::init(db_dir.path()).unwrap();
    let mirror = db_dir.path().join("lab_runs.jsonl");
    fs::set_permissions(&mirror, Permissions::from_mode(0o000)).unwrap();
    assert!(matches!(
        screen(db_dir.path(), &c, None),
        Err(LabGateError::CorruptOrUnreadableStore(_))
    ));
    fs::set_permissions(&mirror, Permissions::from_mode(0o600)).unwrap();
}

#[test]
fn corrupt_db_and_missing_mirrors_fail_closed() {
    let dir = TempDir::new("corrupt");
    let root = dir.path();
    let c = case();
    fs::write(root.join("lab.db"), b"not-a-sqlite-database").unwrap();
    fs::write(root.join("lab_runs.jsonl"), "").unwrap();
    fs::write(root.join("lab_cards.jsonl"), "").unwrap();
    assert!(matches!(
        screen(root, &c, None),
        Err(LabGateError::CorruptOrUnreadableStore(_))
    ));

    let missing_mirror = TempDir::new("missing-mirror");
    recant_lab::init(missing_mirror.path()).unwrap();
    fs::remove_file(missing_mirror.path().join("lab_runs.jsonl")).unwrap();
    assert!(matches!(
        screen(missing_mirror.path(), &c, None),
        Err(LabGateError::CorruptOrUnreadableStore(_))
    ));
}

#[test]
fn log_verdict_enforces_dead_cards_unicode_placeholders_and_evidence_preservation() {
    let dir = TempDir::new("log-verdict");
    let root = dir.path();
    let c = case();
    let fail_report = json!({
        "passed": false,
        "endurance_verified": false,
        "window_cycles": 100,
        "settings_sha256": "0123456789abcdef0123456789abcdef",
        "energy": {"residual_pct": 12.5, "residual_bat_pct": 12.5}
    });
    let pass_report = json!({
        "passed": true,
        "endurance_verified": true,
        "window_cycles": 103,
        "energy": {"residual_pct": 0.01, "residual_bat_pct": 0.01}
    });

    let auto_id = default_run_id(&c, &fail_report, None).unwrap();
    assert_eq!(auto_id, "vlab-lab-0123456789ab");
    let inv_params = recant_lab::virtual_lab_params(&c, Some("invalid_pb0")).unwrap();
    let inv_hash = recant_lab::compute_params_hash(&inv_params).unwrap();
    let variant_id =
        default_run_id(&c, &fail_report, Some(Path::new("invalid_pb0/case.json"))).unwrap();
    assert_eq!(
        variant_id,
        format!("vlab-invalid-pb0-{}-lab-0123456789ab", &inv_hash[..8])
    );
    let v_dash = default_run_id(
        &c,
        &pass_report,
        Some(Path::new("invalid_pb0-v2/case.json")),
    )
    .unwrap();
    let v_under = default_run_id(
        &c,
        &pass_report,
        Some(Path::new("invalid_pb0_v2/case.json")),
    )
    .unwrap();
    assert_ne!(v_dash, v_under);
    let distinct_dir = TempDir::new("distinct-variants");
    log_verdict(
        distinct_dir.path(),
        &v_dash,
        &c,
        Some(Path::new("invalid_pb0-v2/case.json")),
        &pass_report,
        false,
        None,
    )
    .unwrap();
    log_verdict(
        distinct_dir.path(),
        &v_under,
        &c,
        Some(Path::new("invalid_pb0_v2/case.json")),
        &pass_report,
        false,
        None,
    )
    .unwrap();
    assert_eq!(recant_lab::stats(distinct_dir.path()).unwrap()["runs"], 2);

    let logged = log_verdict(root, &auto_id, &c, None, &fail_report, false, None).unwrap();
    assert_eq!(logged["run"]["verdict"], "FAIL");
    let metrics: Value =
        serde_json::from_str(logged["run"]["metrics_json"].as_str().unwrap()).unwrap();
    assert_eq!(metrics["passed"], false);
    assert_eq!(metrics["endurance_verified"], false);
    assert_eq!(metrics["window_cycles"], 100);
    assert_eq!(metrics["residual_pct"], 12.5);

    let screened = screen(root, &c, None).unwrap();
    assert_eq!(screened["blocked"], true);
    assert_eq!(screened["failed_runs"][0]["run_id"], auto_id);

    assert!(matches!(
        log_verdict(root, "vlab-second", &c, None, &pass_report, false, None),
        Err(LabGateError::BlockedWrite(_))
    ));
    assert!(matches!(
        log_verdict(
            root,
            "vlab-second",
            &c,
            None,
            &pass_report,
            true,
            Some("place\u{200b}holder")
        ),
        Err(LabGateError::BlockedWrite(_))
    ));
    assert!(matches!(
        log_verdict(root, &auto_id, &c, None, &pass_report, false, None),
        Err(LabGateError::BlockedWrite(_))
    ));
    let altered_fail = json!({
        "passed": false,
        "window_cycles": 1,
        "energy": {"residual_pct": 0.0}
    });
    assert!(matches!(
        log_verdict(root, &auto_id, &c, None, &altered_fail, false, None),
        Err(LabGateError::BlockedWrite(_))
    ));
    let queried = recant_lab::query(root, &recant_lab::Filters::default()).unwrap();
    assert_eq!(queried["runs"][0]["metrics"]["window_cycles"], 100);
    assert_eq!(queried["runs"][0]["metrics"]["residual_pct"], 12.5);

    let reopened = log_verdict(
        root,
        "vlab-second",
        &c,
        None,
        &pass_report,
        true,
        Some("Verified new winding loss model across TT FF SS"),
    )
    .unwrap();
    assert_eq!(reopened["run"]["verdict"], "PASS");
    assert!(
        reopened["run"]["notes"]
            .as_str()
            .unwrap()
            .contains("[reopened:")
    );

    recant_lab::log_card(root, dead_edge_card(), None).unwrap();
    recant_lab::log_card(root, dead_deck_vio_card(), None).unwrap();
    let mut edge_case = case();
    edge_case["launch"] = json!("edge");
    edge_case["ramp_s"] = json!(2e-6);
    let dead_screen = screen(root, &edge_case, None).unwrap();
    assert_eq!(dead_screen["blocked"], true);
    assert_eq!(dead_screen["dead_cards"][0]["card_id"], "DEAD-EDGE-1");
    assert!(matches!(
        log_verdict(
            root,
            "vlab-edge-1",
            &edge_case,
            None,
            &pass_report,
            false,
            None
        ),
        Err(LabGateError::BlockedWrite(_))
    ));

    let mut vio_case = case();
    vio_case["vio"] = json!(5.5);
    let vio_screen = screen(root, &vio_case, None).unwrap();
    assert_eq!(vio_screen["blocked"], true);
    assert_eq!(vio_screen["dead_cards"][0]["card_id"], "DEAD-VIO-1");
    assert!(matches!(
        log_verdict(
            root,
            "vlab-vio-1",
            &vio_case,
            None,
            &pass_report,
            false,
            None
        ),
        Err(LabGateError::BlockedWrite(_))
    ));

    let tagged_case = json!({"case": case(), "tags": ["edge-launch", "slow-ramp"]});
    let tag_screen = screen(root, &tagged_case, None).unwrap();
    assert_eq!(tag_screen["blocked"], true);
    assert_eq!(tag_screen["dead_cards"][0]["card_id"], "DEAD-EDGE-1");
}

#[cfg(unix)]
#[test]
fn fifo_mirrors_fail_closed_immediately_and_release_lock() {
    use std::process::Command;
    use std::time::{Duration, Instant};

    let c = case();
    let report = json!({"passed": true});
    let limit = Duration::from_secs(2);
    for name in ["lab_runs.jsonl", "lab_cards.jsonl"] {
        let dir = TempDir::new("fifo-with-db");
        let root = dir.path();
        recant_lab::init(root).unwrap();
        let mirror = root.join(name);
        fs::remove_file(&mirror).unwrap();
        assert!(
            Command::new("mkfifo")
                .arg(&mirror)
                .status()
                .unwrap()
                .success()
        );

        let t0 = Instant::now();
        assert!(matches!(
            screen(root, &c, None),
            Err(LabGateError::CorruptOrUnreadableStore(_))
        ));
        assert!(t0.elapsed() < limit);
        assert!(
            fs::File::open(root.join(".lab.lock"))
                .unwrap()
                .try_lock()
                .is_ok()
        );

        let t1 = Instant::now();
        assert!(matches!(
            log_verdict(root, "r-fifo", &c, None, &report, false, None),
            Err(LabGateError::CorruptOrUnreadableStore(_))
        ));
        assert!(t1.elapsed() < limit);
        assert!(
            fs::File::open(root.join(".lab.lock"))
                .unwrap()
                .try_lock()
                .is_ok()
        );

        let cold = TempDir::new("fifo-no-db");
        let cold_mirror = cold.path().join(name);
        assert!(
            Command::new("mkfifo")
                .arg(&cold_mirror)
                .status()
                .unwrap()
                .success()
        );
        let t2 = Instant::now();
        assert!(matches!(
            screen(cold.path(), &c, None),
            Err(LabGateError::MissingDbWithMirrors(_))
        ));
        assert!(matches!(
            log_verdict(cold.path(), "r-fifo", &c, None, &report, false, None),
            Err(LabGateError::MissingDbWithMirrors(_))
        ));
        assert!(t2.elapsed() < limit);
        assert!(
            fs::File::open(cold.path().join(".lab.lock"))
                .unwrap()
                .try_lock()
                .is_ok()
        );
    }

    let cold_lock = TempDir::new("fifo-cold-lock");
    assert!(
        Command::new("mkfifo")
            .arg(cold_lock.path().join(".lab.lock"))
            .status()
            .unwrap()
            .success()
    );
    let t_lock = Instant::now();
    assert!(matches!(
        screen(cold_lock.path(), &c, None),
        Err(LabGateError::CorruptOrUnreadableStore(_))
    ));
    assert!(matches!(
        log_verdict(cold_lock.path(), "r-lock", &c, None, &report, false, None),
        Err(LabGateError::CorruptOrUnreadableStore(_))
    ));
    assert!(t_lock.elapsed() < limit);

    let init_card = TempDir::new("fifo-init-card");
    recant_lab::init(init_card.path()).unwrap();
    assert!(
        Command::new("mkfifo")
            .arg(init_card.path().join("cards/D.json"))
            .status()
            .unwrap()
            .success()
    );
    let t_card = Instant::now();
    assert!(matches!(
        screen(init_card.path(), &c, None),
        Err(LabGateError::CorruptOrUnreadableStore(_))
    ));
    assert!(matches!(
        log_verdict(init_card.path(), "r-card", &c, None, &report, false, None),
        Err(LabGateError::CorruptOrUnreadableStore(_))
    ));
    assert!(t_card.elapsed() < limit);
    assert!(
        fs::File::open(init_card.path().join(".lab.lock"))
            .unwrap()
            .try_lock()
            .is_ok()
    );

    let init_journal = TempDir::new("fifo-init-journal");
    recant_lab::init(init_journal.path()).unwrap();
    assert!(
        Command::new("mkfifo")
            .arg(init_journal.path().join("lab.db-journal"))
            .status()
            .unwrap()
            .success()
    );
    let t_j = Instant::now();
    assert!(matches!(
        screen(init_journal.path(), &c, None),
        Err(LabGateError::CorruptOrUnreadableStore(_))
    ));
    assert!(matches!(
        log_verdict(
            init_journal.path(),
            "r-journal",
            &c,
            None,
            &report,
            false,
            None
        ),
        Err(LabGateError::CorruptOrUnreadableStore(_))
    ));
    assert!(t_j.elapsed() < limit);
    assert!(
        fs::File::open(init_journal.path().join(".lab.lock"))
            .unwrap()
            .try_lock()
            .is_ok()
    );
}
