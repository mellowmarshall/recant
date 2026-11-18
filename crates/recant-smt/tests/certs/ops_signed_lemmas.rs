//! Product lemmas (`recant_smt::mul_lemmas`, #596) Tier 1 tests.

use crate::grammar::symbol;
use crate::support::ir;
use crate::target32::target32_ir::KERNELS32;
use recant_smt::cert::{self, Certificate, Claim, First, Outcome};
use recant_smt::cert_cache::Cache;
use recant_smt::cert_lift::{self, Io};
use recant_smt::cert_lock::{Lock, Replay, Status, hash, render, solver_line};
use recant_smt::cert_lock_record::{Recorder, merge};
use recant_smt::cert_lock_rules::check;
use recant_smt::llvm_ir;
use recant_smt::mul_lemmas::{
    MAX_MUL32_PAIRS, abstract_product_lemmas, mul32_laws, universal_mul32_check,
};
use recant_smt::smtlib::{MAX_QUERY_BYTES, Script, Sort, abstract_products, mul};
use recant_smt::solver::{ATTEMPT_RLIMIT as RLIM, Z3};
use std::sync::Arc;

pub(crate) fn build_mul32_query(with_push: bool) -> String {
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

pub(crate) fn mk_cert(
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

pub(crate) fn ops_signed_lift(ir_text: &str, name: &str) -> Certificate {
    let sym = symbol(ir_text, "10ops_signed(");
    let f = llvm_ir::read(ir_text, &sym).expect("read");
    let l = recant_lift::lift(ir_text, &sym).expect("lift");
    let c = l.checked().expect("checked");
    cert_lift::lift(&f, &c, &Io::of(&l), name).expect("cert")
}

pub(crate) fn replay_with<Q: AsRef<str>>(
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
fn universal_and_ground_laws_match_exact_66_law_substitution() {
    let mut expected = vec![
        "(=> (= x (_ bv0 32)) (= (bvmul x y) (_ bv0 32)))".to_string(),
        "(=> (= y (_ bv0 32)) (= (bvmul x y) (_ bv0 32)))".to_string(),
    ];
    for k in 0..32u32 {
        let p = 1u32 << k;
        expected.push(format!(
            "(=> (= x (_ bv{p} 32)) (= (bvmul x y) (bvshl y (_ bv{k} 32))))"
        ));
        expected.push(format!(
            "(=> (= y (_ bv{p} 32)) (= (bvmul x y) (bvshl x (_ bv{k} 32))))"
        ));
    }
    assert_eq!(mul32_laws("x", "y", "(bvmul x y)"), expected);
    let want_univ = format!(
        "(set-logic QF_BV)\n(declare-const x (_ BitVec 32))\n(declare-const y (_ BitVec 32))\n(assert (not (and {})))\n(check-sat)\n(reset)\n",
        expected.join(" ")
    );
    assert_eq!(universal_mul32_check(), want_univ);

    let single_q = build_mul32_query(true)
        .replace(
            "(define-fun p0 () (_ BitVec 32) (mul32 (_ bv1 32) a))\n(define-fun q1 () (_ BitVec 32) (mul32 (_ bv1 32) a))\n(define-fun z2 () (_ BitVec 32) (mul32 b (_ bv0 32)))\n",
            "(define-fun p0 () (_ BitVec 32) (mul32 a b))\n",
        )
        .replace("(= p0 a) (= q1 a) (= z2 (_ bv0 32))", "(= p0 a)");
    let out = abstract_product_lemmas(&single_q).expect("single pair");
    let ground: Vec<&str> = out
        .lines()
        .filter(|l| l.starts_with("(assert (=> "))
        .collect();
    let want_ground: Vec<String> = expected
        .iter()
        .map(|law| {
            let sub = law
                .replace("(bvmul x y)", "__PROD__")
                .replace(" x ", " a ")
                .replace("(= x ", "(= a ")
                .replace(" y ", " b ")
                .replace("(= y ", "(= b ")
                .replace("__PROD__", "(mul32 a b)");
            format!("(assert {sub})")
        })
        .collect();
    assert_eq!(
        ground,
        want_ground.iter().map(String::as_str).collect::<Vec<_>>()
    );
}

#[test]
fn ops_signed_certificates_keep_exact_and_plain_abstract_queries_unchanged() {
    for (tag, ir_text) in [("x86_64", ir::ir_host()), ("rv32im", KERNELS32)] {
        let cert = ops_signed_lift(ir_text, "kernels::ops_signed");
        assert!(!cert.query.contains("declare-fun mul32"), "{tag}");
        let plain = abstract_products(&cert.query).expect("has products");
        assert!(
            plain.contains("(declare-fun mul32 ((_ BitVec 32) (_ BitVec 32)) (_ BitVec 32))")
                && !plain.contains("(declare-const x (_ BitVec 32))\n(declare-const y"),
            "{tag}"
        );
        let with_lemmas = abstract_product_lemmas(&cert.query).expect("has mul32 lemmas");
        assert_eq!(with_lemmas.matches("(reset)\n").count(), 2, "{tag}");
        assert!(with_lemmas.contains(&universal_mul32_check()), "{tag}");
        assert!(cert.lemmas.is_empty(), "{tag}");
    }
    for n in [MAX_MUL32_PAIRS, MAX_MUL32_PAIRS + 1] {
        let mut many = String::new();
        for i in 0..n {
            many.push_str(&format!(
                "(define-fun m{i} () (_ BitVec 32) (mul32 (_ bv{i} 32) a))\n"
            ));
        }
        let q = build_mul32_query(true)
            .replace(
                "(define-fun p0 () (_ BitVec 32) (mul32 (_ bv1 32) a))\n(define-fun q1 () (_ BitVec 32) (mul32 (_ bv1 32) a))\n(define-fun z2 () (_ BitVec 32) (mul32 b (_ bv0 32)))\n",
                &many,
            )
            .replace("(= p0 a) (= q1 a) (= z2 (_ bv0 32))", "(= m0 a)");
        assert_eq!(abstract_product_lemmas(&q).is_some(), n <= MAX_MUL32_PAIRS);
    }
    // Same first operand `a` with two distinct second operands must keep both pairs (2 * 66).
    let same_lhs_q =
        build_mul32_query(false).replace("(mul32 b (_ bv0 32))", "(mul32 (_ bv1 32) b)");
    let same_lhs_out = abstract_product_lemmas(&same_lhs_q).expect("same lhs");
    assert_eq!(
        same_lhs_out
            .lines()
            .filter(|l| l.starts_with("(assert (=> "))
            .count(),
        2 * 66
    );
    for with_push in [true, false] {
        let out = abstract_product_lemmas(&build_mul32_query(with_push)).expect("built");
        assert_eq!(out.matches("(reset)\n").count(), 2);
        assert_eq!(
            out.lines()
                .filter(|l| l.starts_with("(assert (=> "))
                .count(),
            2 * 66
        );
    }
    // Oversized expanded output (> MAX_QUERY_BYTES) while input < MAX_QUERY_BYTES is refused.
    let long_sym = format!("a{}", "x".repeat(40_000));
    let mut fixed_defs = format!("(declare-const {long_sym} (_ BitVec 32))\n");
    for i in 0..MAX_MUL32_PAIRS {
        fixed_defs.push_str(&format!(
            "(define-fun m{i} () (_ BitVec 32) (mul32 (_ bv{i} 32) {long_sym}))\n"
        ));
    }
    let over_q = build_mul32_query(true)
        .replace(
            "(define-fun p0 () (_ BitVec 32) (mul32 (_ bv1 32) a))\n(define-fun q1 () (_ BitVec 32) (mul32 (_ bv1 32) a))\n(define-fun z2 () (_ BitVec 32) (mul32 b (_ bv0 32)))\n",
            &fixed_defs,
        )
        .replace("(= p0 a) (= q1 a) (= z2 (_ bv0 32))", "(= m0 a)");
    assert!(over_q.len() < MAX_QUERY_BYTES);
    assert!(abstract_product_lemmas(&over_q).is_none());
}

#[test]
fn abstract_product_lemmas_refuses_unsound_or_unsupported_forms() {
    let base = build_mul32_query(true);
    let rep = |o: &str, n: &str| base.replace(o, n);
    let decl_a = "(declare-const a (_ BitVec 32))";
    assert!(abstract_product_lemmas(&abstract_products(&base).expect("ab")).is_none());
    assert!(abstract_product_lemmas(&rep(
        decl_a,
        "(declare-const a (_ BitVec 32))\n(declare-fun mul32 ((_ BitVec 32) (_ BitVec 32)) (_ BitVec 32))"
    ))
    .is_none());
    assert!(
        abstract_product_lemmas(&rep(
            decl_a,
            "(define-fun mul32 () (_ BitVec 32) (_ bv0 32))"
        ))
        .is_none()
    );
    for bad_expr in [
        "(mul32 (! a :named na) b)",
        "(mul32 a (! b :named nb))",
        "(mul32 (bvadd (! a :named na) b) a)",
        "(mul32 ((! f :named nf) a) b)",
        "(let ((z (_ bv1 32))) (mul32 z a))",
        "(let((z (_ bv1 32))) (mul32 z a))",
        "(forall ((z (_ BitVec 32))) (= (mul32 z a) a))",
        "(forall((z (_ BitVec 32))) (= (mul32 z a) a))",
        "(exists((z (_ BitVec 32))) (= (mul32 z a) a))",
        "(match a ((z (mul32 z a))))",
        "(par (T) (= (mul32 a b) a))",
        "(mul32 a)",
        "(mul32 a b a)",
        "(mul32 a b (bvnot a))",
        "(mul32)",
        "mul32",
        "(bvadd mul32 a)",
        "|a|",
        "\"str\"",
        "(mul32 a;b b)",
        "(mul32 a ;)",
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
        rep(decl_a, "xdeclare-const a (_ BitVec 32))"),
        rep(decl_a, "(declare-const a (_ BitVec 32)) ; inline"),
        rep(decl_a, "(declare-const a (_ BitVec 32))\n(pop)"),
        rep(decl_a, "(declare-const z (_ BitVec;32 32))"),
        base.replace("(push)\n", "(push 1)\n"),
        base.replace("(check-sat)\n(pop)\n", "(check-sat a)\n(pop)\n"),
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
fn depth_and_exact_output_byte_boundaries_are_enforced() {
    use recant_smt::mul_lemmas::MAX_SEXP_DEPTH;
    let base = build_mul32_query(true);
    let mk_nested = |depth: usize| {
        let k = depth - 2;
        let open = "(bvnot ".repeat(k);
        let close = ")".repeat(k);
        base.replace(
            "(mul32 (_ bv1 32) a)",
            &format!("(mul32 (_ bv1 32) {open}a{close})"),
        )
    };
    assert!(abstract_product_lemmas(&mk_nested(MAX_SEXP_DEPTH)).is_some());
    assert!(abstract_product_lemmas(&mk_nested(MAX_SEXP_DEPTH + 1)).is_none());
    let deep = mk_nested(20_000);
    std::thread::Builder::new()
        .stack_size(512 * 1024)
        .spawn(recant_meter::carry(move || {
            assert!(abstract_product_lemmas(&deep).is_none())
        }))
        .expect("spawn small-stack thread")
        .join()
        .expect("no stack overflow");

    // Nested mul32 preserves inner-first pair order: `(a, b)` before `((mul32 a b), a)`.
    let nested_mul = base.replace(
        "(mul32 (_ bv1 32) a)",
        "(bvadd (mul32 (mul32 a b) a) (mul32 b a))",
    );
    let nested_out = abstract_product_lemmas(&nested_mul).expect("nested mul32");
    let first_inner = nested_out
        .find("(= (mul32 a b) (_ bv0 32))))\n")
        .expect("inner");
    let first_outer = nested_out
        .find("(= (mul32 (mul32 a b) a) (_ bv0 32))))\n")
        .expect("outer");
    let first_sib = nested_out
        .find("(= (mul32 b a) (_ bv0 32))))\n")
        .expect("sibling");
    assert!(first_inner < first_outer && first_outer < first_sib);

    // Malformed S-expressions refused cleanly.
    for bad in [
        base.replace("(declare-const a (_ BitVec 32))", "()"),
        base.replace(
            "(declare-const a (_ BitVec 32))",
            "((declare-const) a (_ BitVec 32))",
        ),
        base.replace(
            "(declare-const a (_ BitVec 32))",
            "(declare-const (a) (_ BitVec 32))",
        ),
        base.replace(
            "(declare-const a (_ BitVec 32))",
            "(declare-const a (_ BitVec 32)) ",
        ),
        base.replace("(declare-const a (_ BitVec 32))", "(push)(pop)"),
        base.replace("(declare-const a (_ BitVec 32))", "(declare-const a)"),
        base.replace(
            "(declare-const a (_ BitVec 32))",
            "(declare-const z ((_ BitVec 32)",
        ),
        base.replace("(mul32 (_ bv1 32) a)", "(mul32 () a)"),
        base.replace("(push)\n", "(push)\n(assert)\n"),
        base.replace("(push)\n", "(push)\n(assert (bvnot a)\n"),
    ] {
        assert!(abstract_product_lemmas(&bad).is_none());
    }
    let mk_sort_depth = |d: usize| {
        let k = d - 1;
        base.replace(
            "(declare-const a (_ BitVec 32))",
            &format!(
                "(declare-const a (_ BitVec 32))\n(declare-const z {}BitVec{})",
                "(".repeat(k),
                ")".repeat(k)
            ),
        )
    };
    assert!(abstract_product_lemmas(&mk_sort_depth(MAX_SEXP_DEPTH)).is_some());
    assert!(abstract_product_lemmas(&mk_sort_depth(MAX_SEXP_DEPTH + 1)).is_none());
    let mut wide_pairs = String::from("(assert (and");
    for i in 0..33 {
        let _ = std::fmt::Write::write_fmt(
            &mut wide_pairs,
            format_args!(" (= (mul32 a (_ bv{i} 32)) a)"),
        );
    }
    wide_pairs.push_str("))");
    assert!(
        abstract_product_lemmas(&base.replace(
            "(define-fun p0 () (_ BitVec 32) (mul32 (_ bv1 32) a))",
            &wide_pairs
        ))
        .is_none()
    );

    // Exact MAX_QUERY_BYTES vs MAX_QUERY_BYTES + 1 boundary via comment padding in premises.
    let sample = abstract_product_lemmas(&base).expect("sample");
    let slack = MAX_QUERY_BYTES - sample.len();
    let pad_exact = format!("; {}\n", "p".repeat(slack - 3));
    let q_exact = format!("{pad_exact}{base}");
    let out_exact = abstract_product_lemmas(&q_exact).expect("exact MAX_QUERY_BYTES");
    assert_eq!(out_exact.len(), MAX_QUERY_BYTES);
    let q_over = format!("; {}\n{base}", "p".repeat(slack - 2));
    assert!(q_over.len() < MAX_QUERY_BYTES);
    assert!(abstract_product_lemmas(&q_over).is_none());

    // Exact input-byte guard (`query.len() == MAX_QUERY_BYTES` accepted when dmul shrinks,
    // `MAX_QUERY_BYTES + 1` refused before abstract_products runs).
    let dmul_long = format!(
        "(define-fun dmul ((x (_ BitVec 128))) (_ BitVec 128) (bvadd {} x))\n",
        "x ".repeat(10_000)
    );
    let with_dmul = format!("{dmul_long}{base}");
    let fill = MAX_QUERY_BYTES - with_dmul.len();
    let in_exact = format!("; {}\n{with_dmul}", "q".repeat(fill - 3));
    assert_eq!(in_exact.len(), MAX_QUERY_BYTES);
    assert!(abstract_product_lemmas(&in_exact).is_some());
    let in_over = format!("; {}\n{with_dmul}", "q".repeat(fill - 2));
    assert_eq!(in_over.len(), MAX_QUERY_BYTES + 1);
    assert!(abstract_product_lemmas(&in_over).is_none());
}
