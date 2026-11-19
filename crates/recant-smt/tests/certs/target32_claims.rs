//! Split `each_check` lock recording (`recant_smt::cert_split::prove_in`,
//! `recant_smt::cert_lock_rules::derive`), RV32IM strategy-table routing
//! (`support::BY_CLAIMS`, `support::LONG`, `target32::listed_name`), and Z3
//! proofs + near-miss refutations for the 3 claims decided in #607.

use crate::grammar::symbol;
use crate::ops_signed_lemmas::{mk_cert, replay_with};
use crate::support::{edit::edited, prove_cases};
use crate::target32::{listed_name, target32_ir::OTHERS32};
use recant_smt::cert::{Certificate, Claim, Outcome};
use recant_smt::cert_cache::Cache;
use recant_smt::cert_lift::{self, Io};
use recant_smt::cert_lock::{CertRow, Lock, Status, cert_hash, hash, solver_line};
use recant_smt::cert_lock_record::merge;
use recant_smt::cert_lock_rules::{check, derive};
use recant_smt::cert_split;
use recant_smt::solver::{ATTEMPT_RLIMIT as RLIM, LONG_RLIMIT};
use recant_smt::{llvm_ir, sim_lift};
use std::collections::BTreeMap;

fn mk_each(name: &str, claim: Claim, lemmas: Vec<Certificate>) -> Certificate {
    mk_cert(
        claim,
        name,
        "(set-logic QF_BV)\n(declare-const x (_ BitVec 8))\n(check-sat)\n(reset)\n(set-logic QF_BV)\n(declare-const x (_ BitVec 8))\n(push)\n(assert (not (= x x)))\n(check-sat)\n(pop)\n(push)\n(assert (not (= (bvadd x (_ bv0 8)) x)))\n(check-sat)\n(pop)\n",
        &["x"],
        lemmas,
    )
}

#[test]
fn each_check_split_records_valid_lock_rows_and_preserves_disagreement_rules() {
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

    // LiftStruct Refuted + split LiftSim (claim 0 Proved, claim 1 Refuted) on
    // the same function name must NOT trigger a false disagreement.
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

    // `derive` rules for non-empty `asked` (`lift_pieces::by_halves`) and `'c'`
    // coverage parts: a `Vacuous` half when `asked` is non-empty or on a `'c'`
    // part yields `Undecided`, never `Vacuous` or `Refuted`.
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
    // #616: a Vacuous `'r'` part with empty `asked` must still validate every
    // remaining child reference before returning `Ok(Status::Vacuous)`.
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
fn derive_rejects_non_first_fallback_unknown_part_kinds_and_dangling_asked_with_unproved_lemma() {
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

    // #622: `'s'` fallback alongside any other part must be refused regardless of position,
    // even when every child row is present and Proved.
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

    // Unknown part kinds must be refused even when all child rows are Proved.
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

    // Valid single-part `'s'` fallback still derives its child's status, refuses when already
    // proved by its own query, and refuses a missing child.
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

    // #622: unproved lemmas must NOT skip validating `asked` queries or their outputs.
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

    // An unproved lemma still forces `base` to Undecided even when `asked` holds a proved query,
    // and valid unproved-lemma rows with empty `asked` still derive Undecided.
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

fn assert_routes_proved(
    cert: &Certificate,
    terms: &[String],
    entries: &[(&str, u64, &str)],
    tag: &str,
) {
    let (z3, dir, _) = replay_with(entries, tag);
    let out = prove_cases(&z3, cert, terms).expect(tag).outcome;
    assert_eq!(out, Outcome::Proved, "{tag}");
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn listed_name_and_prove_cases_route_rv32im_claims_to_their_plans() {
    for (what, claim, want) in [
        (
            "kernels::refused_wide",
            Claim::Lift,
            "kernels::refused_wide",
        ),
        (
            "kernels::refused_wide",
            Claim::LiftSim,
            "kernels::refused_wide",
        ),
        (
            "kernels::ops_signed",
            Claim::LiftSim,
            "lifted kernels::ops_signed",
        ),
        (
            "kernels::ops_signed",
            Claim::Backend,
            "lifted kernels::ops_signed",
        ),
        (
            "suite::arith::isqrt",
            Claim::Lift,
            "suite suite::arith::isqrt",
        ),
        (
            "suite::checksum::crc32c_word",
            Claim::BackendSim,
            "suite suite::checksum::crc32c_word",
        ),
        (
            "suite::arith::isqrt",
            Claim::BackendBack,
            "suite suite::arith::isqrt",
        ),
        (
            "suite::arith::icbrt",
            Claim::LiftSim,
            "suite suite::arith::icbrt",
        ),
        (
            "suite::arith::isqrt",
            Claim::LiftSim,
            "suite suite::arith::isqrt",
        ),
        ("suite::arith::icbrt", Claim::Lift, "suite::arith::icbrt"),
    ] {
        assert_eq!(listed_name(what, claim), want, "{what} {claim:?}");
    }

    let tables = [
        crate::support::LONG,
        crate::support::EXACT_FIRST,
        crate::support::BY_PARTS,
        crate::support::BY_CLAIMS,
    ];
    for t in tables {
        for &(m, claim, _) in t {
            if let Some(w) = m
                .strip_prefix("lifted ")
                .or_else(|| m.strip_prefix("suite "))
            {
                assert!(
                    !tables
                        .iter()
                        .any(|u| u.iter().any(|&(n, k, _)| n == w && k == claim))
                );
            }
        }
    }

    let icbrt_sim = mk_each("suite suite::arith::icbrt", Claim::LiftSim, Vec::new());
    let ic_sp = cert_split::split(&icbrt_sim).expect("split");
    let (ic0, ic1) = (ic_sp.part(0), ic_sp.part(1));
    assert_routes_proved(
        &icbrt_sim,
        &[],
        &[
            (&ic0.query, RLIM, "sat\nunsat\n"),
            (&ic1.query, RLIM, "sat\nunsat\n"),
        ],
        "route-icbrt-sim",
    );

    let isqrt_sim = mk_each("suite suite::arith::isqrt", Claim::LiftSim, Vec::new());
    let is_sp = cert_split::split(&isqrt_sim).expect("split");
    let (is0, is1) = (is_sp.part(0), is_sp.part(1));
    assert_routes_proved(
        &isqrt_sim,
        &[],
        &[
            (&is0.query, LONG_RLIMIT, "sat\nunsat\n"),
            (&is1.query, LONG_RLIMIT, "sat\nunsat\n"),
        ],
        "route-isqrt-sim",
    );

    let isqrt_lift = mk_cert(
        Claim::Lift,
        "suite suite::arith::isqrt",
        "(set-logic QF_BV)\n(declare-const x (_ BitVec 8))\n(check-sat)\n(reset)\n(set-logic QF_BV)\n(declare-const x (_ BitVec 8))\n(assert (not (= x x)))\n(check-sat)\n",
        &["x"],
        Vec::new(),
    );
    assert_routes_proved(
        &isqrt_lift,
        &[],
        &[(&isqrt_lift.query, LONG_RLIMIT, "sat\nunsat\n")],
        "route-isqrt-lift",
    );

    let ops_back = mk_cert(
        Claim::Backend,
        "lifted kernels::ops_signed",
        "(set-logic QF_BV)\n(declare-const x (_ BitVec 8))\n(declare-const g Bool)\n(check-sat)\n(reset)\n(set-logic QF_BV)\n(declare-const x (_ BitVec 8))\n(declare-const g Bool)\n(assert (not (and (= x x) (= (bvadd x (_ bv0 8)) x))))\n(check-sat)\n",
        &["x"],
        Vec::new(),
    );
    let terms = vec!["g".to_string()];
    let bp = cert_split::Parts::by_cases(&ops_back, &terms).expect("by_cases");
    let (pm, p0, p1, p2, p3) = (
        bp.premises(),
        bp.part(0),
        bp.part(1),
        bp.part(2),
        bp.part(3),
    );
    assert_routes_proved(
        &ops_back,
        &terms,
        &[
            (&pm.query, LONG_RLIMIT, "sat\n"),
            (&p0.query, LONG_RLIMIT, "sat\nunsat\n"),
            (&p1.query, LONG_RLIMIT, "sat\nunsat\n"),
            (&p2.query, LONG_RLIMIT, "sat\nunsat\n"),
            (&p3.query, LONG_RLIMIT, "sat\nunsat\n"),
        ],
        "route-by-parts",
    );
}

fn cex_rmir_pair(v: &recant_smt::cert::Verdict, l: &recant_lift::Lifted) -> (u32, u32) {
    let Outcome::Refuted(cex) = &v.outcome else {
        panic!("expected Refuted, got {:?}", v.outcome);
    };
    let recant_smt::model::Val::Bv(arg) = cex[0].1 else {
        panic!("word");
    };
    let end = recant_mir::interp::run(
        &l.checked().expect("checked"),
        recant_mir::ir::Dir::Forward,
        recant_lift::FUEL,
        1 << 12,
        &l.store(&[arg as u32]),
    )
    .expect("rmir");
    (arg as u32, end[l.out()])
}

#[test]
#[ignore = "needs Z3: scripts/smt/setup.sh"]
fn rv32im_newly_decided_claims_prove_and_refute_near_misses_with_z3() {
    let z3 = crate::support::z3();
    let suite = OTHERS32[0].1;

    for (at, what) in [
        ("5icbrt(", "suite::arith::icbrt"),
        ("5isqrt(", "suite::arith::isqrt"),
    ] {
        let sym = symbol(suite, at);
        let f = llvm_ir::read(suite, &sym).expect("read");
        let l = recant_lift::lift(suite, &sym).expect("lift");
        let mut sim = sim_lift::lift(&f, &l, what).expect("lift-sim");
        sim.name = listed_name(what, sim.claim);
        let vs = crate::support::prove(&z3, &sim).expect("sim prove");
        println!(
            "rv32 {what} LiftSim proved: rlimit {} ({:.2}s)",
            vs.rlimit, vs.secs
        );
        assert_eq!(vs.outcome, Outcome::Proved, "{what} LiftSim");
        if what == "suite::arith::isqrt" {
            let c = l.checked().expect("checked");
            let mut lift = cert_lift::lift(&f, &c, &Io::of(&l), what).expect("lift");
            lift.name = listed_name(what, lift.claim);
            let vl = crate::support::prove(&z3, &lift).expect("lift prove");
            println!(
                "rv32 {what} Lift proved: rlimit {} ({:.2}s)",
                vl.rlimit, vl.secs
            );
            assert_eq!(vl.outcome, Outcome::Proved, "{what} Lift");
        }
    }

    // Single-line RV32IM IR near-misses against the unedited lifted R-MIR,
    // using a non-existent cache path so near-miss queries never enter `Cache::standard()`.
    let no_cache = Cache::at(std::path::Path::new("/nonexistent/near607"), "none");

    let icbrt_sym = symbol(suite, "5icbrt(");
    let icbrt_l = recant_lift::lift(suite, &icbrt_sym).expect("lift");
    let icbrt_bad_ir = edited(
        suite,
        "5icbrt(",
        "icmp ugt i32 %0, 1073741823",
        "icmp ugt i32 %0, 1073741824",
    );
    let icbrt_bad_f = llvm_ir::read(&icbrt_bad_ir, &icbrt_sym).expect("read near-miss");
    let mut icbrt_bad_sim =
        sim_lift::lift(&icbrt_bad_f, &icbrt_l, "suite::arith::icbrt").expect("lift-sim");
    icbrt_bad_sim.name = listed_name("suite::arith::icbrt", Claim::LiftSim);
    let v_icbrt_bad =
        cert_split::prove_in(&z3, &no_cache, &icbrt_bad_sim, RLIM).expect("icbrt near-miss");
    assert_eq!(cex_rmir_pair(&v_icbrt_bad, &icbrt_l), (1_073_741_824, 1024));

    let isqrt_sym = symbol(suite, "5isqrt(");
    let isqrt_l = recant_lift::lift(suite, &isqrt_sym).expect("lift");
    let isqrt_c = isqrt_l.checked().expect("checked");
    let isqrt_bad_ir = edited(
        suite,
        "5isqrt(",
        "icmp ult i32 %0, 1073741824",
        "icmp ule i32 %0, 1073741824",
    );
    let isqrt_bad_f = llvm_ir::read(&isqrt_bad_ir, &isqrt_sym).expect("read near-miss");
    let mut isqrt_bad_sim =
        sim_lift::lift(&isqrt_bad_f, &isqrt_l, "suite::arith::isqrt").expect("lift-sim");
    isqrt_bad_sim.name = listed_name("suite::arith::isqrt", Claim::LiftSim);
    let v_isqrt_bad_sim = cert_split::prove_in(&z3, &no_cache, &isqrt_bad_sim, LONG_RLIMIT)
        .expect("isqrt sim near-miss");
    assert_eq!(
        cex_rmir_pair(&v_isqrt_bad_sim, &isqrt_l),
        (1_073_741_824, 32_768)
    );

    let mut isqrt_bad_lift = cert_lift::lift(
        &isqrt_bad_f,
        &isqrt_c,
        &Io::of(&isqrt_l),
        "suite::arith::isqrt",
    )
    .expect("lift");
    isqrt_bad_lift.name = listed_name("suite::arith::isqrt", Claim::Lift);
    let v_isqrt_bad_lift = recant_smt::cert::prove_in(&z3, &no_cache, &isqrt_bad_lift, LONG_RLIMIT)
        .expect("isqrt lift near-miss");
    assert_eq!(
        cex_rmir_pair(&v_isqrt_bad_lift, &isqrt_l),
        (1_073_741_824, 32_768)
    );
}
