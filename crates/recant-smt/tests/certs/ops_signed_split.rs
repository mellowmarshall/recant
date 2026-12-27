//! Split-claim lock recording (`recant_smt::cert_split`, #596) and Z3 `ops_signed`
//! proofs and near-miss refutations.

#[cfg(feature = "opt-in")]
use crate::backend_memory_near::changed;
#[cfg(feature = "opt-in")]
use crate::grammar::symbol;
#[cfg(feature = "opt-in")]
use crate::ops_signed_lemmas::ops_signed_lift;
use crate::ops_signed_lemmas::{mk_cert, replay_with};
#[cfg(feature = "opt-in")]
use crate::support::{demangled, edit::edited, ir, prove as sprove};
#[cfg(feature = "opt-in")]
use crate::target32::target32_ir::KERNELS32;
use recant_smt::cert::Claim;
#[cfg(feature = "opt-in")]
use recant_smt::cert::{self, Outcome};
#[cfg(feature = "opt-in")]
use recant_smt::cert_cache::Cache;
#[cfg(feature = "opt-in")]
use recant_smt::cert_lift::{self, Io};
use recant_smt::cert_lock::{Status, cert_hash};
use recant_smt::cert_lock_record::merge;
use recant_smt::cert_lock_rules::check;
use recant_smt::cert_split::{self, Parts};
#[cfg(feature = "opt-in")]
use recant_smt::mul_lemmas::universal_mul32_check;
use recant_smt::solver::{ATTEMPT_RLIMIT as RLIM, LONG_RLIMIT};
#[cfg(feature = "opt-in")]
use recant_smt::{backend_cert, llvm_ir, sim_lift};

#[test]
fn prove_by_cases_records_valid_lock_rows_across_verdicts() {
    let empty_and = mk_cert(
        Claim::Backend,
        "empty-and",
        "(set-logic QF_BV)\n(declare-const x (_ BitVec 8))\n(check-sat)\n(reset)\n(set-logic QF_BV)\n(declare-const x (_ BitVec 8))\n(assert (not (and)))\n(check-sat)\n",
        &["x"],
        Vec::new(),
    );
    assert!(
        Parts::of(&empty_and).is_none(),
        "empty (and) must be refused"
    );

    let lemma = mk_cert(
        Claim::Rule,
        "lemma",
        "(set-logic QF_BV)\n(declare-const x (_ BitVec 8))\n(check-sat)\n(reset)\n(set-logic QF_BV)\n(declare-const x (_ BitVec 8))\n(assert (not (= x x)))\n(check-sat)\n",
        &["x"],
        Vec::new(),
    );
    let parent = mk_cert(
        Claim::Backend,
        "split-parent",
        "(set-logic QF_BV)\n(declare-const x (_ BitVec 8))\n(check-sat)\n(reset)\n(set-logic QF_BV)\n(declare-const x (_ BitVec 8))\n(assert (not (and (= x x) (= (bvadd x (_ bv0 8)) x))))\n(check-sat)\n",
        &["x"],
        vec![lemma.clone()],
    );
    let parts = Parts::of(&parent).expect("two parts");
    let p_prem = parts.premises();
    let mut p0 = parts.part(0);
    p0.lemmas.clear();
    let mut p1 = parts.part(1);
    p1.lemmas.clear();
    let p1_with_val = format!("{}(get-value (x))\n", p1.query);
    let expected_parts = vec![('r', (cert_hash(&p0), RLIM)), ('r', (cert_hash(&p1), RLIM))];

    for (tag, entries, want_status, has_parts) in [
        (
            "split-proved",
            vec![
                (&lemma.query, RLIM, "sat\nunsat\n"),
                (&p_prem.query, RLIM, "sat\n"),
                (&p0.query, RLIM, "sat\nunsat\n"),
                (&p1.query, RLIM, "sat\nunsat\n"),
            ],
            Status::Proved,
            true,
        ),
        (
            "split-refuted",
            vec![
                (&lemma.query, RLIM, "sat\nunsat\n"),
                (&p_prem.query, RLIM, "sat\n"),
                (&p0.query, RLIM, "sat\nunsat\n"),
                (&p1.query, RLIM, "sat\nsat\n"),
                (&p1_with_val, LONG_RLIMIT, "sat\nsat\n((x #x01))\n"),
            ],
            Status::Refuted,
            true,
        ),
        (
            "split-undecided",
            vec![
                (&lemma.query, RLIM, "sat\nunsat\n"),
                (&p_prem.query, RLIM, "sat\n"),
                (&p0.query, RLIM, "sat\nunsat\n"),
                (&p1.query, RLIM, "sat\nunknown\n"),
            ],
            Status::Undecided,
            true,
        ),
        (
            "split-vacuous",
            vec![
                (&lemma.query, RLIM, "sat\nunsat\n"),
                (&p_prem.query, RLIM, "unsat\n"),
                (&p0.query, RLIM, "sat\nunsat\n"),
                (&p1.query, RLIM, "sat\nunsat\n"),
            ],
            Status::Vacuous,
            false,
        ),
        (
            "split-premises-unknown",
            vec![
                (&lemma.query, RLIM, "sat\nunsat\n"),
                (&p_prem.query, RLIM, "unknown\n"),
                (&p0.query, RLIM, "sat\nunsat\n"),
                (&p1.query, RLIM, "sat\nunsat\n"),
            ],
            Status::Undecided,
            false,
        ),
        (
            "split-lemma-unknown",
            vec![(&lemma.query, RLIM, "sat\nunknown\n")],
            Status::Undecided,
            false,
        ),
    ] {
        let (z3, dir, cache) = replay_with(&entries, tag);
        let (v, _) = cert_split::prove_by_cases_in(&z3, &cache, &parent, &[], RLIM).expect(tag);
        assert_eq!(Status::of(&v.outcome), want_status, "{tag}");
        let merged = merge(&dir).expect("merged");
        assert_eq!(check(&merged), Vec::<String>::new(), "{tag}: lock rules");
        let parent_row = merged
            .certs
            .iter()
            .find(|r| r.name == "split-parent")
            .expect("parent row");
        assert_eq!(parent_row.status, want_status, "{tag}");
        let want_parts = if has_parts {
            expected_parts.clone()
        } else {
            Vec::new()
        };
        assert_eq!(parent_row.parts, want_parts, "{tag}: parts");
        let _ = std::fs::remove_dir_all(&dir);
    }
}

#[cfg(feature = "opt-in")]
#[test]
#[ignore = "audit: periodic kernel SMT proof"]
fn opt_in_ops_signed_proves_and_refutes_near_misses_with_z3() {
    let z3 = crate::support::z3();
    let cache = Cache::standard();
    let univ = cache
        .output(&z3, &universal_mul32_check(), RLIM)
        .expect("z3 ran");
    assert_eq!(univ.stdout.trim(), "unsat", "universal QF_BV mul32 lemmas");

    let rv_lift = ops_signed_lift(KERNELS32, "kernels::ops_signed");
    let v_rv = cert::prove(&z3, &rv_lift).expect("rv32 lift");
    assert_eq!(v_rv.outcome, Outcome::Proved, "rv32 lift: {v_rv:?}");
    assert!(v_rv.abstracted && v_rv.rlimit < RLIM);

    let host_ir = ir::ir_host();
    let host_sym = symbol(host_ir, "10ops_signed(");
    let host_f = llvm_ir::read(host_ir, &host_sym).expect("read");
    let host_l = recant_lift::lift(host_ir, &host_sym).expect("lift");
    let host_c = host_l.checked().expect("checked");
    let host_lift = cert_lift::lift(
        &host_f,
        &host_c,
        &Io::of(&host_l),
        "lifted kernels::ops_signed",
    )
    .expect("lift");
    let v_hl = cert::prove(&z3, &host_lift).expect("host lift");
    assert_eq!(v_hl.outcome, Outcome::Proved, "host lift: {v_hl:?}");
    assert!(v_hl.abstracted && v_hl.rlimit < RLIM);

    let host_sim = sim_lift::lift(&host_f, &host_l, "lifted kernels::ops_signed").expect("sim");
    let v_hs = cert::prove(&z3, &host_sim).expect("host lift-sim");
    assert_eq!(v_hs.outcome, Outcome::Proved, "host lift-sim: {v_hs:?}");
    assert!(v_hs.rlimit < RLIM);

    let (_, built_l) = crate::support::lifted()
        .into_iter()
        .find(|(s, _)| demangled(s) == "kernels::ops_signed")
        .expect("ops_signed lifted");
    let checked = built_l.checked().expect("checked");
    let compiled = recant_backend::compile(&checked).expect("compiled");
    let b_fwd =
        backend_cert::backend(&checked, &compiled, "lifted kernels::ops_signed").expect("backend");
    let b_bwd =
        backend_cert::backend_back(&compiled, "lifted kernels::ops_signed").expect("backend_back");
    assert_eq!(
        sprove(&z3, &b_fwd).expect("backend").outcome,
        Outcome::Proved
    );
    assert_eq!(
        sprove(&z3, &b_bwd).expect("backend_back").outcome,
        Outcome::Proved
    );

    let rv_l = recant_lift::lift(KERNELS32, &symbol(KERNELS32, "10ops_signed(")).expect("lift");
    let rv_c = rv_l.checked().expect("checked");
    for (what, old, new) in [
        ("shl->lshr", "shl i32 %a, %s1", "lshr i32 %a, %s1"),
        ("b|1->b|3", "or i32 %b, 1", "or i32 %b, 3"),
        (
            "select-swap",
            "select i1 %_26, i32 2, i32 0",
            "select i1 %_26, i32 0, i32 2",
        ),
    ] {
        let m_ir = edited(KERNELS32, "10ops_signed(", old, new);
        let bad_f = llvm_ir::read(&m_ir, &symbol(&m_ir, "10ops_signed(")).expect("read");
        let bad_c =
            cert_lift::lift(&bad_f, &rv_c, &Io::of(&rv_l), "kernels::ops_signed").expect("built");
        let v = cert::prove_in(&z3, &cache, &bad_c, RLIM).expect(what);
        assert!(
            matches!(v.outcome, Outcome::Refuted(_)),
            "{what}: {:?}",
            v.outcome
        );
    }
    let bad_p = changed(&compiled, &|a| a.replacen(", 31\n", ", 15\n", 1));
    assert_ne!(bad_p.asm, compiled.asm);
    let bad_b =
        backend_cert::backend(&checked, &bad_p, "lifted kernels::ops_signed").expect("built");
    assert!(matches!(
        sprove(&z3, &bad_b).expect("decided").outcome,
        Outcome::Refuted(_)
    ));
}
