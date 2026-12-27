//! Split `each_check` lock recording (`recant_smt::cert_split::prove_in`,
//! `recant_smt::cert_lock_rules::derive`).

use crate::ops_signed_lemmas::{mk_cert, replay_with};
use recant_smt::cert::{Certificate, Claim, Outcome};
use recant_smt::cert_lock::{CertRow, Lock, Status, cert_hash, hash, solver_line};
use recant_smt::cert_lock_record::merge;
use recant_smt::cert_lock_rules::{check, derive};
use recant_smt::cert_split;
use recant_smt::solver::{ATTEMPT_RLIMIT as RLIM, LONG_RLIMIT};
use std::collections::BTreeMap;

pub(crate) fn mk_each(name: &str, claim: Claim, lemmas: Vec<Certificate>) -> Certificate {
    mk_cert(
        claim,
        name,
        "(set-logic QF_BV)\n(declare-const x (_ BitVec 8))\n(check-sat)\n(reset)\n(set-logic QF_BV)\n(declare-const x (_ BitVec 8))\n(push)\n(assert (not (= x x)))\n(check-sat)\n(pop)\n(push)\n(assert (not (= (bvadd x (_ bv0 8)) x)))\n(check-sat)\n(pop)\n",
        &["x"],
        lemmas,
    )
}

#[test]
#[ignore = "audit: periodic kernel SMT proof"]
fn opt_in_each_check_split_records_valid_lock_rows_and_preserves_disagreement_rules() {
    let lemma = mk_cert(
        Claim::LiftRule,
        "each-lemma",
        "(set-logic QF_BV)\n(declare-const w (_ BitVec 8))\n(check-sat)\n(reset)\n(set-logic QF_BV)\n(declare-const w (_ BitVec 8))\n(assert (not (= w w)))\n(check-sat)\n",
        &["w"],
        Vec::new(),
    );
    let not_each = mk_cert(
        Claim::LiftSim,
        "not-each",
        "(set-logic QF_BV)\n(declare-const x (_ BitVec 8))\n(check-sat)\n(reset)\n(set-logic QF_BV)\n(declare-const x (_ BitVec 8))\n(assert (not (= x x)))\n(check-sat)\n",
        &["x"],
        vec![lemma.clone()],
    );
    let (z3_bad, dir_bad, cache_bad) = replay_with(&[(&lemma.query, RLIM, "sat\nunsat\n")], "bad");
    let err = cert_split::prove_in(&z3_bad, &cache_bad, &not_each, RLIM).expect_err("not each");
    assert!(err.contains("not one check per claim"), "{err}");
    let merged_bad = merge(&dir_bad).expect("merged");
    assert!(merged_bad.certs.is_empty() && merged_bad.queries.is_empty());
    let _ = std::fs::remove_dir_all(&dir_bad);

    let parent = mk_each("each-parent", Claim::LiftSim, vec![lemma.clone()]);
    let bare = mk_each("each-parent", Claim::LiftSim, Vec::new());
    let split = cert_split::split(&bare).expect("two claims");
    let c0 = split.part(0);
    let c1 = split.part(1);
    assert_eq!(c0.name, "each-parent claim 0");
    assert_eq!(c1.name, "each-parent claim 1");
    let c0_val = format!("{}(get-value (x))\n", c0.query);
    let c1_val = format!("{}(get-value (x))\n", c1.query);
    let expected_parts = vec![('r', (cert_hash(&c0), RLIM)), ('r', (cert_hash(&c1), RLIM))];

    let (ok, sat2, vac, unk, cx) = (
        "sat\nunsat\n",
        "sat\nsat\n",
        "unsat\nunsat\n",
        "sat\nunknown\n",
        "sat\nsat\n((x #x01))\n",
    );
    let (lq, q0, q1, v0, v1) = (
        lemma.query.as_str(),
        c0.query.as_str(),
        c1.query.as_str(),
        c0_val.as_str(),
        c1_val.as_str(),
    );
    for (tag, entries, want_status, has_parts) in [
        (
            "each-proved",
            vec![(lq, RLIM, ok), (q0, RLIM, ok), (q1, RLIM, ok)],
            Status::Proved,
            true,
        ),
        (
            "each-refuted",
            vec![
                (lq, RLIM, ok),
                (q0, RLIM, ok),
                (q1, RLIM, sat2),
                (v1, LONG_RLIMIT, cx),
            ],
            Status::Refuted,
            true,
        ),
        (
            "each-refuted-then-unknown",
            vec![
                (lq, RLIM, ok),
                (q0, RLIM, sat2),
                (v0, LONG_RLIMIT, cx),
                (q1, RLIM, unk),
            ],
            Status::Refuted,
            true,
        ),
        (
            "each-undecided",
            vec![(lq, RLIM, ok), (q0, RLIM, ok), (q1, RLIM, unk)],
            Status::Undecided,
            true,
        ),
        (
            "each-vacuous",
            vec![(lq, RLIM, ok), (q0, RLIM, vac), (q1, RLIM, vac)],
            Status::Vacuous,
            true,
        ),
        (
            "each-refuted-then-vacuous",
            vec![
                (lq, RLIM, ok),
                (q0, RLIM, sat2),
                (v0, LONG_RLIMIT, cx),
                (q1, RLIM, vac),
            ],
            Status::Vacuous,
            true,
        ),
        (
            "each-vacuous-then-undecided",
            vec![(lq, RLIM, ok), (q0, RLIM, vac), (q1, RLIM, unk)],
            Status::Vacuous,
            true,
        ),
        (
            "each-lemma-unknown",
            vec![(lq, RLIM, unk)],
            Status::Undecided,
            false,
        ),
    ] {
        let (z3, dir, cache) = replay_with(&entries, tag);
        let v = cert_split::prove_in(&z3, &cache, &parent, RLIM).expect(tag);
        assert_eq!(Status::of(&v.outcome), want_status, "{tag}");
        if tag == "each-undecided" {
            assert!(matches!(&v.outcome, Outcome::Unknown(s) if s.starts_with("claim 1:")));
        }
        let merged = merge(&dir).expect("merged");
        assert_eq!(check(&merged), Vec::<String>::new(), "{tag}: lock rules");
        let parent_row = merged
            .certs
            .iter()
            .find(|r| r.name == "each-parent")
            .expect("parent row");
        assert_eq!(parent_row.key, (cert_hash(&parent), RLIM), "{tag}: key");
        assert_eq!(parent_row.status, want_status, "{tag}");
        assert!(parent_row.asked.is_empty(), "{tag}: asked");
        let want_parts = if has_parts {
            expected_parts.clone()
        } else {
            Vec::new()
        };
        assert_eq!(parent_row.parts, want_parts, "{tag}: parts");
        let _ = std::fs::remove_dir_all(&dir);
    }

    let st_cert = mk_cert(
        Claim::LiftStruct,
        "each-parent",
        "(set-logic QF_BV)\n(declare-const y (_ BitVec 8))\n(check-sat)\n(reset)\n(set-logic QF_BV)\n(declare-const y (_ BitVec 8))\n(assert (not (= y (_ bv0 8))))\n(check-sat)\n",
        &["y"],
        Vec::new(),
    );
    let st_val = format!("{}(get-value (y))\n", st_cert.query);
    let (z3, dir, cache) = replay_with(
        &[
            (&st_cert.query, RLIM, "sat\nsat\n"),
            (&st_val, LONG_RLIMIT, "sat\nsat\n((y #x01))\n"),
            (&lemma.query, RLIM, "sat\nunsat\n"),
            (&c0.query, RLIM, "sat\nunsat\n"),
            (&c1.query, RLIM, "sat\nsat\n"),
            (&c1_val, LONG_RLIMIT, "sat\nsat\n((x #x01))\n"),
        ],
        "each-both-refuted",
    );
    let vst = recant_smt::cert::prove_in(&z3, &cache, &st_cert, RLIM).expect("st");
    let vsim = cert_split::prove_in(&z3, &cache, &parent, RLIM).expect("sim");
    assert!(matches!(vst.outcome, Outcome::Refuted(_)));
    assert!(matches!(vsim.outcome, Outcome::Refuted(_)));
    let merged = merge(&dir).expect("merged");
    assert_eq!(
        check(&merged),
        Vec::<String>::new(),
        "no false disagreement"
    );
    let _ = std::fs::remove_dir_all(&dir);

    let q_unk = (hash("q-unk"), RLIM);
    let p_vac = (hash("p-vac"), RLIM);
    let p_prv = (hash("p-prv"), RLIM);
    let p_ref = (hash("p-ref"), RLIM);
    let mut lock = Lock {
        solver: solver_line(),
        ..Lock::default()
    };
    lock.queries.insert(q_unk.clone(), "sat\nunknown\n".into());
    let statuses = BTreeMap::from([
        (p_vac.clone(), Status::Vacuous),
        (p_prv.clone(), Status::Proved),
        (p_ref.clone(), Status::Refuted),
    ]);
    let mk_row = |asked: Vec<(String, u64)>, parts: Vec<(char, (String, u64))>| CertRow {
        test: "t".into(),
        claim: "LiftBound".into(),
        target: "x86_64".into(),
        name: "b".into(),
        ordinal: 0,
        key: (hash("parent"), RLIM),
        status: Status::Undecided,
        asked,
        lemmas: Vec::new(),
        parts,
    };
    for (asked, parts) in [
        (
            vec![q_unk.clone()],
            vec![
                ('r', p_vac.clone()),
                ('r', p_prv.clone()),
                ('c', p_prv.clone()),
            ],
        ),
        (Vec::new(), vec![('c', p_vac), ('r', p_prv.clone())]),
        (Vec::new(), vec![('c', p_ref), ('r', p_prv.clone())]),
    ] {
        assert_eq!(
            derive(&mk_row(asked, parts), &lock, &statuses),
            Ok(Status::Undecided)
        );
    }
    assert_eq!(
        derive(
            &mk_row(vec![q_unk], vec![('r', p_prv.clone()), ('c', p_prv)]),
            &lock,
            &statuses,
        ),
        Ok(Status::Proved)
    );
    let p_missing = (hash("p-missing"), RLIM);
    let p_vac2 = (hash("p-vac"), RLIM);
    let p_ref2 = (hash("p-ref"), RLIM);
    assert!(
        derive(
            &mk_row(Vec::new(), vec![('r', p_vac2.clone()), ('r', p_missing)]),
            &lock,
            &statuses,
        )
        .is_err(),
        "missing child after Vacuous must be refused"
    );
    assert_eq!(
        derive(
            &mk_row(
                Vec::new(),
                vec![('r', p_vac2.clone()), ('r', p_ref2.clone())]
            ),
            &lock,
            &statuses,
        ),
        Ok(Status::Vacuous)
    );
    assert_eq!(
        derive(
            &mk_row(Vec::new(), vec![('r', p_ref2), ('r', p_vac2)]),
            &lock,
            &statuses,
        ),
        Ok(Status::Vacuous)
    );
    let p_prv2 = (hash("p-prv"), RLIM);
    let p_missing2 = (hash("p-missing-after-s"), RLIM);
    assert!(
        derive(
            &mk_row(
                vec![(hash("q-unk"), RLIM)],
                vec![('s', p_prv2), ('r', p_missing2)],
            ),
            &lock,
            &statuses,
        )
        .is_err(),
        "extra child after fallback 's' part must be refused"
    );
}

#[test]
#[ignore = "audit: periodic kernel SMT proof"]
fn opt_in_derive_rejects_fallback_unknown_part_kinds_and_dangling_asked_with_unproved_lemma() {
    let q_unk = (hash("q-unk"), RLIM);
    let q_prv = (hash("q-prv"), RLIM);
    let q_bad = (hash("q-bad"), RLIM);
    let q_missing = (hash("q-missing"), RLIM);
    let p_prv = (hash("p-prv"), RLIM);
    let p_ref = (hash("p-ref"), RLIM);
    let p_missing = (hash("p-missing"), RLIM);
    let l_unk = (hash("l-unk"), RLIM);
    let l_ref = (hash("l-ref"), RLIM);
    let l_missing = (hash("l-missing"), RLIM);

    let mut lock = Lock {
        solver: solver_line(),
        ..Lock::default()
    };
    lock.queries.insert(q_unk.clone(), "sat\nunknown\n".into());
    lock.queries.insert(q_prv.clone(), "sat\nunsat\n".into());
    lock.queries.insert(q_bad.clone(), "(\n".into());

    let statuses = BTreeMap::from([
        (p_prv.clone(), Status::Proved),
        (p_ref.clone(), Status::Refuted),
        (l_unk.clone(), Status::Undecided),
        (l_ref.clone(), Status::Refuted),
    ]);

    let mk_row = |asked: Vec<(String, u64)>,
                  lemmas: Vec<(String, u64)>,
                  parts: Vec<(char, (String, u64))>| CertRow {
        test: "t".into(),
        claim: "LiftBound".into(),
        target: "x86_64".into(),
        name: "b".into(),
        ordinal: 0,
        key: (hash("parent"), RLIM),
        status: Status::Undecided,
        asked,
        lemmas,
        parts,
    };

    for parts in [
        vec![('r', p_prv.clone()), ('s', p_prv.clone())],
        vec![('c', p_prv.clone()), ('s', p_prv.clone())],
        vec![
            ('r', p_prv.clone()),
            ('s', p_prv.clone()),
            ('c', p_prv.clone()),
        ],
        vec![('s', p_prv.clone()), ('s', p_prv.clone())],
        vec![('s', p_prv.clone()), ('r', p_prv.clone())],
    ] {
        let err = derive(
            &mk_row(vec![q_unk.clone()], Vec::new(), parts.clone()),
            &lock,
            &statuses,
        )
        .expect_err(&format!("multi-part fallback must be refused: {parts:?}"));
        assert!(
            err.contains("fallback"),
            "unexpected error for {parts:?}: {err}"
        );
    }

    for parts in [
        vec![('r', p_prv.clone()), ('x', p_prv.clone())],
        vec![('x', p_prv.clone())],
    ] {
        let err = derive(
            &mk_row(vec![q_unk.clone()], Vec::new(), parts.clone()),
            &lock,
            &statuses,
        )
        .expect_err(&format!("unknown part kind must be refused: {parts:?}"));
        assert!(
            err.contains("unknown kind"),
            "unexpected error for {parts:?}: {err}"
        );
    }

    assert_eq!(
        derive(
            &mk_row(vec![q_unk.clone()], Vec::new(), vec![('s', p_prv.clone())]),
            &lock,
            &statuses,
        ),
        Ok(Status::Proved)
    );
    assert_eq!(
        derive(
            &mk_row(vec![q_unk.clone()], Vec::new(), vec![('s', p_ref)]),
            &lock,
            &statuses,
        ),
        Ok(Status::Refuted)
    );
    let err = derive(
        &mk_row(vec![q_prv.clone()], Vec::new(), vec![('s', p_prv)]),
        &lock,
        &statuses,
    )
    .expect_err("proved row with fallback must be refused");
    assert!(err.contains("proved by its own query"), "{err}");
    let err = derive(
        &mk_row(vec![q_unk], Vec::new(), vec![('s', p_missing)]),
        &lock,
        &statuses,
    )
    .expect_err("fallback referencing missing child must be refused");
    assert!(err.contains("does not have"), "{err}");

    for lemma in [l_unk.clone(), l_ref] {
        let err = derive(
            &mk_row(vec![q_missing.clone()], vec![lemma.clone()], Vec::new()),
            &lock,
            &statuses,
        )
        .expect_err("dangling asked query alongside unproved lemma must be refused");
        assert!(err.contains("does not have"), "{err}");
    }
    let err = derive(
        &mk_row(vec![q_bad], vec![l_unk.clone()], Vec::new()),
        &lock,
        &statuses,
    )
    .expect_err("malformed asked output alongside unproved lemma must be refused");
    assert!(err.contains("solver prints"), "{err}");

    assert_eq!(
        derive(
            &mk_row(vec![q_prv], vec![l_unk.clone()], Vec::new()),
            &lock,
            &statuses
        ),
        Ok(Status::Undecided)
    );
    assert_eq!(
        derive(
            &mk_row(Vec::new(), vec![l_unk.clone()], Vec::new()),
            &lock,
            &statuses
        ),
        Ok(Status::Undecided)
    );
    let err = derive(
        &mk_row(Vec::new(), vec![l_unk, l_missing], Vec::new()),
        &lock,
        &statuses,
    )
    .expect_err("missing lemma after unproved lemma must be refused");
    assert!(err.contains("does not have"), "{err}");
}
