use crate::report_helpers::{assert_strict_rfc8259, lowered};
use recant_mir::law_audit::{LAW_AUDIT_SCHEMA_VERSION, LawAuditConfig, LawVerdict, audit};
use recant_mir::{invert, parse};

fn failure(verdict: &LawVerdict) -> &str {
    let LawVerdict::Fail { reason } = verdict else {
        panic!("expected failure, got {verdict:?}");
    };
    reason
}

#[test]
fn reversible_calls_memory_and_both_park_modes_restore_every_vector() {
    let m = lowered(
        "x a z
         procedure mix x <=> m[a]; x += a; parkz z; wakez z
         procedure main call mix; park x; wake x; x ^= m[a]",
    );
    let cfg = LawAuditConfig::new(vec![vec![u32::MAX, 0, 0, 99], vec![3, 1, 0, 0, 42]], 20);
    let report = audit(&m, &cfg).unwrap();
    assert!(report.all_passed, "{report:?}");
    assert_eq!(report.restored, 2);
    assert_eq!(report.horizons, 0);
    assert!(matches!(report.l8, LawVerdict::NotApplicable { .. }));
    for (_, v) in &report.verdicts()[..5] {
        assert_eq!(**v, LawVerdict::Pass);
    }
}

#[test]
fn only_executed_horizons_exempt_reverse_restoration() {
    let m = lowered(
        "flag x procedure discard burn x
         procedure main if flag then call discard else x += 4 fi flag; x += 1",
    );
    let mut cfg = LawAuditConfig::new(vec![vec![0, 4]], 50);
    let clean = audit(&m, &cfg).unwrap();
    assert_eq!(clean.l1, LawVerdict::Pass);
    cfg.inputs.push(vec![1, 77]);
    let mixed = audit(&m, &cfg).unwrap();
    assert_eq!((mixed.restored, mixed.horizons), (1, 1));
    assert!(matches!(mixed.l1, LawVerdict::NotApplicable { .. }));
    assert!(mixed.all_passed, "{mixed:?}");
    let inverse = audit(&invert::module(&m), &cfg).unwrap();
    assert!(!inverse.all_passed);
    assert!(failure(&inverse.l1).contains("SHorizon"));
    let io = lowered("x procedure main in_end x; out_commit x");
    let report = audit(&io, &LawAuditConfig::new(vec![vec![0]], 4)).unwrap();
    assert!(report.all_passed);
    assert_eq!(report.horizons, 1);
}

#[test]
fn invalid_configs_and_truncated_or_faulting_runs_fail_closed() {
    let m = lowered("x a procedure main x ^= m[a]");
    for cfg in [
        LawAuditConfig::new(vec![], 5),
        LawAuditConfig::new(vec![vec![0, 1]], 0),
        LawAuditConfig::new(vec![vec![1]], 2),
    ] {
        assert!(audit(&m, &cfg).is_err());
    }
    let mut cfg = LawAuditConfig::new(vec![vec![2, 0, 9], vec![3, 0, 9]], 1);
    cfg.secret_vars.insert(2);
    assert!(audit(&m, &cfg).is_err());
    cfg.secret_vars = [0].into();
    cfg.secret_memory.insert(usize::MAX);
    assert!(audit(&m, &cfg).is_err());
    cfg.secret_memory.clear();
    let truncated = audit(&m, &cfg).unwrap();
    assert!(!truncated.all_passed);
    for v in [
        &truncated.l1,
        &truncated.l3,
        &truncated.l4,
        &truncated.l5,
        &truncated.l8,
    ] {
        assert!(failure(v).contains("SFuel"));
    }
    cfg.step_limit = 2;
    assert!(audit(&m, &cfg).unwrap().all_passed);
    cfg.inputs[1][1] = 1;
    let fault = audit(&m, &cfg).unwrap();
    assert!(!fault.all_passed);
    assert!(failure(&fault.l1).contains("SMem"));
    assert_eq!(fault.restored, 1);
}

#[test]
fn self_alias_in_update_or_memory_address_rejects_even_an_unused_procedure() {
    for op in ["+= %0", "^= mem %0"] {
        let text = format!(
            "vars x\n\nproc bad\nbegin(%0)\n  %1 := %0 {op}\n  end(%1)\n\nproc main\nbegin(%0)\n  end(%0)\n"
        );
        let m = parse::parse(&text).unwrap();
        let report = audit(&m, &LawAuditConfig::new(vec![vec![0]], 8)).unwrap();
        assert!(!report.all_passed);
        assert!(failure(&report.l1).contains("ill-formed"));
        assert!(failure(&report.l2).contains("self-aliasing instruction in bad"));
        assert_eq!(report.restored, 0);
    }
}

#[test]
fn parked_halt_and_unbounded_burn_fail_independent_laws() {
    let m = lowered("x procedure main park x");
    let report = audit(&m, &LawAuditConfig::new(vec![vec![7]], 8)).unwrap();
    assert!(!report.all_passed);
    assert_eq!(report.l1, LawVerdict::Pass);
    assert!(failure(&report.l4).contains("park"));
    let m =
        lowered("k b procedure main from b == 0 do burn b; b += 1; k += 0 loop skip until k == 1");
    let report = audit(&m, &LawAuditConfig::new(vec![vec![1, 0]], 64)).unwrap();
    assert!(!report.all_passed);
    assert!(failure(&report.l3).contains("unbounded burn"));
    assert!(failure(&report.l5).contains("unbounded"));
    assert_eq!(report.horizons, 1);
}

#[test]
fn pc_divergence_detects_equal_length_arms_empty_arms_and_trip_counts() {
    for (body, a, b) in [
        ("if s then x += 1 else x -= 1 fi s", 0, 1),
        ("if s then skip else skip fi s", 0, 1),
        ("from x == 0 do x += 1 loop skip until x == s", 1, 2),
    ] {
        let m = lowered(&format!("s x procedure f {body} procedure main call f"));
        let mut cfg = LawAuditConfig::new(vec![vec![a, 0], vec![b, 0]], 80);
        cfg.secret_vars.insert(0);
        let report = audit(&m, &cfg).unwrap();
        assert_eq!(report.restored, 2);
        assert!(!report.all_passed);
        assert!(
            failure(&report.l8).contains("PC trace diverged"),
            "{report:?}"
        );
    }
}

#[test]
fn address_divergence_detects_unchanged_reads_and_writes_in_uncalls() {
    for op in ["^=", "<=>"] {
        let m = lowered(&format!(
            "s x procedure f x {op} m[s] procedure main uncall f"
        ));
        let mut cfg = LawAuditConfig::new(vec![vec![0, 0, 0, 0], vec![1, 0, 0, 0]], 20);
        cfg.secret_vars.insert(0);
        let report = audit(&m, &cfg).unwrap();
        assert_eq!(report.restored, 2);
        assert!(!report.all_passed);
        assert!(failure(&report.l8).contains("memory access trace diverged"));
    }
}

#[test]
fn secret_memory_read_feeds_a_second_address() {
    let m = lowered("a x procedure main a ^= m[0]; x ^= m[a]");
    let mut cfg = LawAuditConfig::new(vec![vec![0, 0, 0, 4], vec![0, 0, 1, 4]], 8);
    cfg.secret_memory.insert(0);
    let report = audit(&m, &cfg).unwrap();
    assert!(!report.all_passed);
    assert!(failure(&report.l8).contains("memory access trace diverged"));
}

#[test]
fn static_dataflow_rejects_unsampled_branch_and_address_dependencies() {
    for (body, what) in [
        ("x += s; if x then skip else skip fi x", "branch"),
        ("x += s; s ^= m[x & 1]", "memory address"),
    ] {
        let m = lowered(&format!("s x procedure main {body}"));
        let mut cfg = LawAuditConfig::new(vec![vec![1, 0, 4, 4], vec![3, 0, 4, 4]], 20);
        cfg.secret_vars.insert(0);
        let report = audit(&m, &cfg).unwrap();
        assert_eq!(report.restored, 2);
        assert!(failure(&report.l8).contains(&format!("static secret dependency in {what}")));
    }
}

#[test]
fn pair_by_public_inputs_and_reject_missing_or_identical_variants() {
    let m = lowered("s a x procedure main if a then x += s else x ^= m[0] fi a");
    let mut cfg = LawAuditConfig::new(
        vec![
            vec![0, 0, 7, 1],
            vec![1, 1, 7, 2],
            vec![3, 0, 7, 4],
            vec![4, 1, 7, 5],
        ],
        32,
    );
    cfg.secret_vars.insert(0);
    cfg.secret_memory.insert(0);
    let report = audit(&m, &cfg).unwrap();
    assert!(report.all_passed, "{report:?}");
    assert_eq!(report.comparisons, 2);
    assert_eq!(report.l8, LawVerdict::Pass);
    cfg.inputs.pop();
    for _ in 0..2 {
        let unpaired = audit(&m, &cfg).unwrap();
        assert!(!unpaired.all_passed);
        assert!(failure(&unpaired.l8).contains("distinct secret variant"));
        cfg.inputs.push(cfg.inputs[1].clone());
    }
}

#[test]
fn law_certificates_are_canonical_and_do_not_emit_secret_words() {
    let mut m = lowered("s procedure main s += 1");
    m.main.name = format!("a|\\`λ\"{}", (0..32).map(char::from).collect::<String>());
    let mut cfg = LawAuditConfig::new(vec![vec![1_234_567], vec![2_345_678]], 16);
    cfg.secret_vars.insert(0);
    let r = audit(&m, &cfg).unwrap();
    assert_eq!(LAW_AUDIT_SCHEMA_VERSION, "1.0.0");
    assert!(r.all_passed);
    let json = r.to_json();
    assert_eq!(audit(&m, &cfg).unwrap().to_json(), json);
    assert!(!json.contains("1234567"));
    assert_strict_rfc8259(
        &json,
        r#"
assert doc['schema_version'] == '1.0.0' and doc['all_passed']
assert doc['comparisons'] == 1 and doc['restored'] == 2
assert doc['module_name'].endswith(''.join(map(chr,range(32))))
assert list(doc['laws']) == ['L1','L2','L3','L4','L5','L8']
for obj in [doc, doc['laws'], *doc['laws'].values()]:
    assert list(obj) == sorted(obj)
assert all(v == {'reason': None, 'status': 'Pass'} for v in doc['laws'].values())
"#,
    );
    let md = r.to_markdown();
    assert!(md.contains(r"a\|\\\`λ"));
    assert_eq!(md, r.to_markdown());
}

#[test]
fn static_taint_follows_call_results_and_reverse_activation_branches() {
    let mut cfg = LawAuditConfig::new(vec![vec![1, 0], vec![2, 0]], 24);
    cfg.secret_vars.insert(0);
    for src in [
        "s x procedure f x += s procedure main call f; if x then skip else skip fi x",
        "s x procedure f if s then skip else skip fi s procedure main uncall f",
    ] {
        let r = audit(&lowered(src), &cfg).unwrap();
        assert_eq!(r.restored, 2);
        assert!(failure(&r.l8).contains("static secret dependency in branch"));
    }
}

#[test]
fn paired_execution_finds_indirect_secret_memory_flows() {
    for (body, reason) in [
        ("if x then skip else skip fi x", "PC trace"),
        ("a ^= m[x]", "memory access trace"),
    ] {
        let m = lowered(&format!("a x procedure main x ^= m[a]; {body}"));
        let mut cfg = LawAuditConfig::new(vec![vec![0, 0, 0, 0], vec![0, 0, 1, 0]], 16);
        cfg.secret_memory.insert(0);
        let r = audit(&m, &cfg).unwrap();
        assert_eq!(r.restored, 2);
        assert!(!r.all_passed);
        assert!(failure(&r.l8).contains(reason));
    }
}

#[test]
fn head_fork_conditions_catch_forward_assertions_and_uncalled_branches() {
    for (src, inputs) in [
        (
            "s x procedure main if 1 then x += 1 else x += 2 fi (s & 1)",
            vec![vec![1, 0], vec![3, 0]],
        ),
        (
            "s x procedure main from (s & 1) do x += 1 loop skip until x == 1",
            vec![vec![1, 0], vec![3, 0]],
        ),
        (
            "s x procedure f if (s & 1) then x += 1 else x += 2 fi 1 procedure main uncall f",
            vec![vec![1, 1], vec![3, 1]],
        ),
        (
            "s x procedure f from x == 0 do x += 1 loop skip until (s & 1) procedure main uncall f",
            vec![vec![1, 1], vec![3, 1]],
        ),
    ] {
        let mut cfg = LawAuditConfig::new(inputs, 24);
        cfg.secret_vars.insert(0);
        let r = audit(&lowered(src), &cfg).unwrap();
        assert_eq!(r.restored, 2, "{src}: {r:?}");
        assert!(!r.all_passed, "{src}: {r:?}");
        assert!(
            failure(&r.l8).contains("static secret dependency in branch"),
            "{src}: {r:?}"
        );
    }
}

#[test]
fn constant_folded_secret_memory_addresses_seed_static_taint() {
    let m = lowered("a x procedure main a ^= m[0 + 0]; if a then x += 1 else x += 2 fi a");
    let mut cfg = LawAuditConfig::new(vec![vec![0, 0, 1], vec![0, 0, 3]], 20);
    cfg.secret_memory.insert(0);
    let r = audit(&m, &cfg).unwrap();
    assert_eq!(r.restored, 2);
    assert!(!r.all_passed);
    assert!(failure(&r.l8).contains("static secret dependency in branch"));
}

#[test]
fn static_taint_catches_null_zero_and_partial_arithmetic_channels() {
    let mut cfg = LawAuditConfig::new(vec![vec![1, 0], vec![3, 0]], 24);
    cfg.secret_vars.insert(0);
    for (src, kind) in [
        (
            "s x procedure main x += (s & 1) ^ 1; parkz x; wakez x; x -= (s & 1) ^ 1",
            "null check",
        ),
        (
            "s x procedure p parkz x; wakez x procedure main x += (s & 1) ^ 1; uncall p; x -= (s & 1) ^ 1",
            "null check",
        ),
        ("s x procedure main x += 10 / (s & 1)", "partial arithmetic"),
        ("s x procedure main x += 10 % (s & 1)", "partial arithmetic"),
        (
            "s x procedure main x += (s & 1) /$ (0 - 1)",
            "partial arithmetic",
        ),
    ] {
        let r = audit(&lowered(src), &cfg).unwrap();
        assert_eq!(r.restored, 2, "{src}: {r:?}");
        assert!(!r.all_passed, "{src}: {r:?}");
        assert!(
            failure(&r.l8).contains(&format!("static secret dependency in {kind}")),
            "{src}: {r:?}"
        );
    }
    for safe in [
        "s x procedure main park s; wake s; x += s / 2",
        "s x procedure main x += s /$ 2",
    ] {
        let r = audit(&lowered(safe), &cfg).unwrap();
        assert!(r.all_passed, "{safe}: {r:?}");
        assert_eq!(r.l8, LawVerdict::Pass);
    }
}
