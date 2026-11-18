//! Product lemmas (`recant_smt::mul_lemmas`, #596) and `prove_by_cases_in`
//! lock recording (`recant_smt::cert_split`, `recant_smt::cert_lock_record`).

use crate::backend_memory_near::changed;
use crate::grammar::symbol;
use crate::support::{demangled, edit::edited, ir, prove as sprove};
use crate::target32::target32_ir::KERNELS32;
use recant_smt::cert::{self, Certificate, Claim, First, Outcome};
use recant_smt::cert_cache::Cache;
use recant_smt::cert_lift::{self, Io};
use recant_smt::cert_lock::{Lock, Replay, Status, hash, render, solver_line};
use recant_smt::cert_lock_record::{Recorder, merge};
use recant_smt::cert_lock_rules::check;
use recant_smt::cert_split::{self, Parts};
use recant_smt::mul_lemmas::{MAX_MUL32_PAIRS, abstract_product_lemmas, universal_mul32_check};
use recant_smt::smtlib::{Script, Sort, abstract_products, mul};
use recant_smt::solver::{ATTEMPT_RLIMIT as RLIM, LONG_RLIMIT, Z3};
use recant_smt::{backend_cert, llvm_ir, sim_lift};
use std::sync::Arc;

fn build_mul32_query(with_push: bool) -> String {
    let mut pre = Script::new();
    let x = pre.declare("x", Sort::Bv(32));
    pre.assert(&format!("(= {x} {x})"));
    pre.raw("(check-sat)\n(reset)\n");
    let mut cl = Script::new();
    cl.comment("synthetic mul32 query: | \" ; (let ((ignored 1)) ignored)");
    let a = cl.declare("a", Sort::Bv(32));
    let b = cl.declare("b", Sort::Bv(32));
    let p1 = cl.define("p", Sort::Bv(32), &mul(32, "(_ bv1 32)", &a));
    let p2 = cl.define("q", Sort::Bv(32), &mul(32, "(_ bv1 32)", &a));
    let p3 = cl.define("z", Sort::Bv(32), &mul(32, &b, "(_ bv0 32)"));
    let goal = format!("(not (and (= {p1} {a}) (= {p2} {a}) (= {p3} (_ bv0 32))))");
    if with_push {
        cl.raw(&format!("(push)\n(assert {goal})\n(check-sat)\n(pop)\n"));
    } else {
        cl.assert(&goal);
        cl.raw("(check-sat)\n");
    }
    format!("{}{}", pre.text(), cl.text())
}

fn mk_cert(
    claim: Claim,
    name: &str,
    query: &str,
    inputs: &[&str],
    lemmas: Vec<Certificate>,
) -> Certificate {
    Certificate {
        claim,
        name: name.into(),
        query: query.into(),
        inputs: inputs.iter().map(|s| (*s).into()).collect(),
        lemmas,
        refine: None,
    }
}

fn ops_signed_lift(ir_text: &str, name: &str) -> Certificate {
    let sym = symbol(ir_text, "10ops_signed(");
    let f = llvm_ir::read(ir_text, &sym).expect("read");
    let l = recant_lift::lift(ir_text, &sym).expect("lift");
    let c = l.checked().expect("checked");
    cert_lift::lift(&f, &c, &Io::of(&l), name).expect("cert")
}

#[test]
fn ops_signed_certificates_keep_exact_and_plain_abstract_queries_unchanged() {
    for (tag, ir_text) in [("x86_64", ir::ir_host()), ("rv32im", KERNELS32)] {
        let cert = ops_signed_lift(ir_text, "kernels::ops_signed");
        assert!(
            !cert.query.contains("declare-fun mul32"),
            "{tag}: exact query keeps mul32 defined as bvmul"
        );
        let plain = abstract_products(&cert.query).expect("has products");
        assert!(
            plain.contains("(declare-fun mul32 ((_ BitVec 32) (_ BitVec 32)) (_ BitVec 32))")
                && !plain.contains("(declare-const x (_ BitVec 32))\n(declare-const y"),
            "{tag}: plain abstract_products has no universal lemma check"
        );
        let with_lemmas = abstract_product_lemmas(&cert.query).expect("has mul32 lemmas");
        assert_eq!(with_lemmas.matches("(reset)\n").count(), 2, "{tag}");
        assert!(with_lemmas.contains(&universal_mul32_check()), "{tag}");
        assert!(cert.lemmas.is_empty(), "{tag}: no Certificate.lemmas added");
    }
    for n in [MAX_MUL32_PAIRS, MAX_MUL32_PAIRS + 1] {
        let mut many = String::new();
        for i in 0..n {
            many.push_str(&format!(
                "(define-fun m{i} () (_ BitVec 32) (mul32 (_ bv{i} 32) a))\n"
            ));
        }
        let q = build_mul32_query(true).replace(
            "(define-fun p0 () (_ BitVec 32) (mul32 (_ bv1 32) a))\n(define-fun q1 () (_ BitVec 32) (mul32 (_ bv1 32) a))\n(define-fun z2 () (_ BitVec 32) (mul32 b (_ bv0 32)))\n",
            &many,
        ).replace("(= p0 a) (= q1 a) (= z2 (_ bv0 32))", "(= m0 a)");
        assert_eq!(
            abstract_product_lemmas(&q).is_some(),
            n <= MAX_MUL32_PAIRS,
            "n={n}"
        );
    }
    let u = universal_mul32_check();
    assert_eq!(u.matches("(=> ").count(), 66);
    assert!(u.contains("(= x (_ bv1 32)) (= (bvmul x y) (bvshl y (_ bv0 32)))"));
    assert!(u.contains("(= y (_ bv2147483648 32)) (= (bvmul x y) (bvshl x (_ bv31 32)))"));
    for with_push in [true, false] {
        let out = abstract_product_lemmas(&build_mul32_query(with_push)).expect("built");
        assert_eq!(out.matches("(reset)\n").count(), 2);
        assert_eq!(
            out.lines()
                .filter(|l| l.starts_with("(assert (=> "))
                .count(),
            2 * 66
        );
        assert!(out.contains(
            "(=> (= a (_ bv1 32)) (= (mul32 (_ bv1 32) a) (bvshl (_ bv1 32) (_ bv0 32))))"
        ));
        assert!(out.contains(
            "(=> (= a (_ bv2147483648 32)) (= (mul32 (_ bv1 32) a) (bvshl (_ bv1 32) (_ bv31 32))))"
        ));
    }
}

#[test]
fn abstract_product_lemmas_refuses_unsound_or_unsupported_forms() {
    let base = build_mul32_query(true);
    let rep = |o: &str, n: &str| base.replace(o, n);
    let decl_a = "(declare-const a (_ BitVec 32))";
    assert!(abstract_product_lemmas(&abstract_products(&base).expect("ab")).is_none());
    assert!(abstract_product_lemmas(&rep(decl_a, "(declare-const a (_ BitVec 32))\n(declare-fun mul32 ((_ BitVec 32) (_ BitVec 32)) (_ BitVec 32))")).is_none());
    assert!(
        abstract_product_lemmas(&rep(
            decl_a,
            "(define-fun mul32 () (_ BitVec 32) (_ bv0 32))"
        ))
        .is_none()
    );
    for bad_expr in [
        "(let ((z (_ bv1 32))) (mul32 z a))",
        "(let((z (_ bv1 32))) (mul32 z a))",
        "(forall ((z (_ BitVec 32))) (= (mul32 z a) a))",
        "(forall((z (_ BitVec 32))) (= (mul32 z a) a))",
        "(exists((z (_ BitVec 32))) (= (mul32 z a) a))",
        "(match a ((z (mul32 z a))))",
        "(par (T) (= (mul32 a b) a))",
        "(mul32 a)",
        "(mul32 a b a)",
        "(mul32)",
        "mul32",
        "|a|",
        "\"str\"",
    ] {
        let q = base.replace("(mul32 (_ bv1 32) a)", bad_expr);
        assert!(
            abstract_product_lemmas(&q).is_none(),
            "accepted forbidden form: {bad_expr}"
        );
    }
    for bad_q in [
        base.replace(
            "(define-fun p0 () (_ BitVec 32)",
            "(define-fun p0 ((z (_ BitVec 32))) (_ BitVec 32)",
        ),
        base.replace(
            "(define-fun p0 () (_ BitVec 32)",
            "(define-fun p0((z (_ BitVec 32))) (_ BitVec 32)",
        ),
        rep("(push)\n", "(push)\n(declare-const z (_ BitVec 32))\n"),
        rep("(push)\n", "(push)\n(define-fun z () (_ BitVec 32) a)\n"),
        rep(decl_a, "  (declare-const a (_ BitVec 32))"),
        rep(decl_a, "(declare-const a (_ BitVec 32)) ; inline"),
        rep(decl_a, "(declare-const a\n(_ BitVec 32))"),
        base.replace("(mul32 ", "(bvadd ")
            .replace("; synthetic", "; (mul32 a b)"),
        rep(decl_a, "(declare-fun f (mul32) (_ BitVec 32))"),
        rep(decl_a, "(declare-fun f ((_ BitVec 32)) mul32)"),
        rep(decl_a, "(declare-fun mul32 ((_ BitVec 32)) (_ BitVec 32))"),
        rep(decl_a, "(define-fun p9 () mul32 (_ bv0 32))"),
        rep("(reset)\n", "(reset)\n(reset)\n"),
        rep("(set-logic QF_BV)", "(set-logic ALL)"),
        rep(decl_a, "(declare-const mul32 (_ BitVec 32))"),
        rep(decl_a, "(declare-const a mul32)"),
        rep(decl_a, "(exit)"),
        base.replace("(pop)\n", "(pop 2)\n"),
        base.replacen(
            "(check-sat)\n(reset)\n",
            "(check-sat)\n; tail\n(reset)\n",
            1,
        ),
        base.replacen(
            "(check-sat)\n(reset)\n",
            "(check-sat)\n(check-sat)\n(reset)\n",
            1,
        ),
        build_mul32_query(false)
            .replace("(check-sat)\n", "(check-sat)\n(check-sat)\n")
            .replacen(
                "(check-sat)\n(check-sat)\n(reset)\n",
                "(check-sat)\n(reset)\n",
                1,
            ),
    ] {
        assert!(abstract_product_lemmas(&bad_q).is_none());
    }
}

fn replay_with<Q: AsRef<str>>(
    entries: &[(Q, u64, &str)],
    tag: &str,
) -> (Z3, std::path::PathBuf, Cache) {
    let mut lock = Lock {
        solver: solver_line(),
        ..Lock::default()
    };
    for (q, rlim, out) in entries {
        lock.queries
            .insert((hash(q.as_ref()), *rlim), (*out).into());
    }
    let dir = std::env::temp_dir().join(format!("recant-596-{tag}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).expect("temp dir");
    let rec = Recorder::new(
        &dir,
        "whole_function_lift_certificates_agree_with_the_structural_check",
        "x86_64",
        false,
    )
    .expect("recorder");
    let z3 = Z3::replay_recording(
        Arc::new(Replay::of(&render(&lock)).expect("replay")),
        Arc::new(rec),
    );
    let cache = Cache::at(
        std::path::Path::new("/nonexistent/recant-596-cache"),
        "none",
    );
    (z3, dir, cache)
}

#[test]
fn abstract_product_lemmas_runs_only_after_plain_abstract_and_checks_all_answers() {
    let q = build_mul32_query(true);
    let plain = abstract_products(&q).expect("plain");
    let lemmas_q = abstract_product_lemmas(&q).expect("lemmas");
    let prem = q.split("(reset)\n").next().expect("premises");
    let cert = mk_cert(Claim::Lift, "synthetic", &q, &["a", "b"], Vec::new());
    let run = |tag: &str, first: First, entries: &[(&str, u64, &str)]| {
        let (z3, dir, cache) = replay_with(entries, tag);
        let v = cert::prove_first(&z3, &cache, &cert, RLIM, first).expect(tag);
        let merged = merge(&dir).expect("merged");
        assert_eq!(check(&merged), Vec::<String>::new(), "{tag}");
        let _ = std::fs::remove_dir_all(&dir);
        (v, merged.certs[0].status)
    };
    let (v1, s1) = run(
        "plain-ok",
        First::Abstract,
        &[(&plain, RLIM, "sat\nunsat\n"), (prem, RLIM, "sat\n")],
    );
    assert_eq!(
        (v1.outcome, s1, v1.query.as_str()),
        (Outcome::Proved, Status::Proved, plain.as_str())
    );

    let (v2, s2) = run(
        "lemmas-ok",
        First::Abstract,
        &[
            (&plain, RLIM, "sat\nunknown\n"),
            (&lemmas_q, RLIM, "sat\nunsat\nunsat\n"),
            (prem, RLIM, "sat\n"),
        ],
    );
    assert_eq!(
        (v2.outcome, s2, v2.abstracted, v2.query.as_str()),
        (Outcome::Proved, Status::Proved, true, lemmas_q.as_str())
    );

    let (v3, s3) = run(
        "bad-univ",
        First::Abstract,
        &[
            (&plain, RLIM, "sat\nunknown\n"),
            (&lemmas_q, RLIM, "sat\nsat\nunsat\n"),
            (&q, RLIM, "sat\nunknown\n"),
        ],
    );
    assert_eq!(
        (v3.outcome, s3),
        (Outcome::Unknown("sat, unknown".into()), Status::Undecided)
    );

    let (v4, s4) = run(
        "vacuous",
        First::Abstract,
        &[
            (&plain, RLIM, "sat\nunknown\n"),
            (&lemmas_q, RLIM, "sat\nunsat\nunsat\n"),
            (prem, RLIM, "unsat\n"),
        ],
    );
    assert_eq!((v4.outcome, s4), (Outcome::Vacuous, Status::Vacuous));

    let (v5, s5) = run(
        "exact-first",
        First::Exact,
        &[
            (&q, RLIM, "sat\nunknown\n"),
            (&plain, RLIM, "sat\nunknown\n"),
            (&lemmas_q, RLIM, "sat\nunsat\nunsat\n"),
            (prem, RLIM, "sat\n"),
        ],
    );
    assert_eq!((v5.outcome, s5), (Outcome::Proved, Status::Proved));
}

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

    for (tag, entries, want_status) in [
        (
            "split-proved",
            vec![
                (&lemma.query, RLIM, "sat\nunsat\n"),
                (&p_prem.query, RLIM, "sat\n"),
                (&p0.query, RLIM, "sat\nunsat\n"),
                (&p1.query, RLIM, "sat\nunsat\n"),
            ],
            Status::Proved,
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
        ),
        (
            "split-lemma-unknown",
            vec![(&lemma.query, RLIM, "sat\nunknown\n")],
            Status::Undecided,
        ),
    ] {
        let (z3, dir, cache) = replay_with(&entries, tag);
        let (v, _) = cert_split::prove_by_cases_in(&z3, &cache, &parent, &[], RLIM).expect(tag);
        assert_eq!(Status::of(&v.outcome), want_status, "{tag}");
        let merged = merge(&dir).expect("merged");
        assert_eq!(check(&merged), Vec::<String>::new(), "{tag}: lock rules");
        assert_eq!(
            merged
                .certs
                .iter()
                .find(|r| r.name == "split-parent")
                .expect("parent row")
                .status,
            want_status,
            "{tag}"
        );
        let _ = std::fs::remove_dir_all(&dir);
    }
}

#[test]
#[ignore = "needs Z3: scripts/smt/setup.sh"]
fn ops_signed_proves_and_refutes_near_misses_with_z3() {
    let z3 = crate::support::z3();
    let univ = z3.run_for(&universal_mul32_check(), RLIM).expect("z3 ran");
    assert_eq!(univ.stdout.trim(), "unsat", "universal QF_BV mul32 lemmas");

    // 1. RV32IM whole-run lift proves within RLIM via product lemmas.
    let rv_lift = ops_signed_lift(KERNELS32, "kernels::ops_signed");
    let v_rv = cert::prove(&z3, &rv_lift).expect("rv32 lift");
    assert_eq!(v_rv.outcome, Outcome::Proved, "rv32 lift: {v_rv:?}");
    assert!(v_rv.abstracted && v_rv.rlimit < RLIM);

    // 2. Host x86-64 whole-run lift, lift-sim, Backend, and BackendBack prove.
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

    // 3. Mutated near misses on ops_signed are refuted (soundness / non-vacuity).
    let rv_l = recant_lift::lift(KERNELS32, &symbol(KERNELS32, "10ops_signed(")).expect("lift");
    let (rv_c, no_cache) = (
        rv_l.checked().expect("checked"),
        Cache::at(std::path::Path::new("/nonexistent/near"), "none"),
    );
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
        let v = cert::prove_in(&z3, &no_cache, &bad_c, RLIM).expect(what);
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
