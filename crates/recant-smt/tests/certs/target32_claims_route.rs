//! RV32IM strategy-table routing (`support::BY_CLAIMS`, `support::LONG`,
//! `target32::listed_name`) and Z3 proofs + near-miss refutations for the 3
//! claims decided in #607.

#[cfg(feature = "opt-in")]
use crate::grammar::symbol;
use crate::ops_signed_lemmas::{mk_cert, replay_with};
#[cfg(feature = "opt-in")]
use crate::support::edit::edited;
use crate::support::prove_cases;
use crate::target32::listed_name;
#[cfg(feature = "opt-in")]
use crate::target32::target32_ir::OTHERS32;
use crate::target32_claims::mk_each;
use recant_smt::cert::{Certificate, Claim, Outcome};
#[cfg(feature = "opt-in")]
use recant_smt::cert_cache::Cache;
#[cfg(feature = "opt-in")]
use recant_smt::cert_lift::{self, Io};
use recant_smt::cert_split;
use recant_smt::solver::{ATTEMPT_RLIMIT as RLIM, LONG_RLIMIT};
#[cfg(feature = "opt-in")]
use recant_smt::{llvm_ir, sim_lift};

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

#[cfg(feature = "opt-in")]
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

#[cfg(feature = "opt-in")]
#[test]
#[ignore = "audit: periodic kernel SMT proof"]
fn opt_in_rv32im_newly_decided_claims_prove_and_refute_near_misses_with_z3() {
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

    let cache = Cache::standard();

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
        cert_split::prove_in(&z3, &cache, &icbrt_bad_sim, RLIM).expect("icbrt near-miss");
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
    let v_isqrt_bad_sim = cert_split::prove_in(&z3, &cache, &isqrt_bad_sim, LONG_RLIMIT)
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
    let v_isqrt_bad_lift = recant_smt::cert::prove_in(&z3, &cache, &isqrt_bad_lift, LONG_RLIMIT)
        .expect("isqrt lift near-miss");
    assert_eq!(
        cex_rmir_pair(&v_isqrt_bad_lift, &isqrt_l),
        (1_073_741_824, 32_768)
    );
}
