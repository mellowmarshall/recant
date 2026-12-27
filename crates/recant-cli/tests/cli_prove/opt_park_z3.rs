//! #1049's certificates proved by the pinned Z3 (Tier 3;
//! scripts/smt/setup.sh fetches it), in a cold cache of their own removed
//! when the test ends (`opt_park.rs` has the programs): `--opt` run as the
//! CLI runs it with the solver on each real program that parks, every
//! rewrite kept only when its certificates (forward and backward, with
//! park flags and memory) prove, giving exactly the sampled module; each
//! optimized program's certificates against its original; the near misses
//! and mutants decided. Each certificate's time and rlimit is printed.

use crate::opt_corpus::certs;
#[cfg(feature = "opt-in")]
use crate::opt_park::real;
use crate::opt_park::{
    MERGED, MOVED, NEAR, Parked, backend_certs, kernel, lowered, wrong_in_the_parked_span,
};
use recant_mir::ir::Module;
use recant_opt::pipeline::{optimize, optimize_checked};
use recant_smt::cert::{self, Certificate, Outcome, Verdict};
use recant_smt::cert_cache::Cache;
use recant_smt::solver::{self, Z3};

/// `c` decided in `cache` with `first` order, printed.
fn decide_with(z3: &Z3, cache: &Cache, c: &Certificate, first: cert::First) -> Verdict {
    let v =
        cert::prove_first(z3, cache, c, solver::ATTEMPT_RLIMIT, first).expect("the solver runs");
    let what = match &v.outcome {
        Outcome::Proved => "PROVED",
        Outcome::Refuted(_) => "REFUTED",
        Outcome::Vacuous => "VACUOUS",
        Outcome::Unknown(_) => "UNKNOWN",
    };
    println!(
        "{:<48} {what} in {:.3} s, rlimit {}, {} bytes",
        c.name,
        v.secs,
        v.rlimit,
        c.query.len()
    );
    v
}

/// `c` decided in `cache`, printed.
fn decide(z3: &Z3, cache: &Cache, c: &Certificate) -> Verdict {
    decide_with(z3, cache, c, cert::First::Abstract)
}

/// The outcome of each certificate of `after` against `before`, by name:
/// `P` proved, `R` refuted, `?` anything else.
fn outcomes(z3: &Z3, cache: &Cache, before: &Module, after: &Module, name: &str) -> String {
    let cs = certs(before, after, name).expect("made");
    cs.iter()
        .map(|c| match decide(z3, cache, c).outcome {
            Outcome::Proved => 'P',
            Outcome::Refuted(_) => 'R',
            _ => '?',
        })
        .collect()
}

fn prove_parked_programs(z3: &Z3, cache: &Cache, programs: &[Parked]) -> (usize, usize) {
    let (mut made, mut kept) = (0, 0);
    for p in programs {
        let mut n = 0;
        let (m, _) = optimize_checked(&p.module, &mut |before, after| {
            n += 1;
            let cs = certs(before, after, &format!("{} c{n}", p.name)).expect("made");
            made += cs.len();
            let ok = cs
                .iter()
                .all(|c| decide(z3, cache, c).outcome == Outcome::Proved);
            kept += usize::from(ok);
            ok
        });
        assert!(
            m == optimize(&p.module).0,
            "{}: every rewrite proves",
            p.name
        );
        let whole = outcomes(z3, cache, &p.module, &m, &format!("{} whole", p.name));
        assert!(whole.chars().all(|c| c == 'P'), "{}: {whole}", p.name);
    }
    println!("{kept} rewrites kept, {made} certificates proved");
    (kept, made)
}

#[test]
#[ignore = "needs Z3: scripts/smt/setup.sh"]
fn with_the_solver_parked_programs_prove_cold_both_ways_and_mutants_are_refuted() {
    let z3 = Z3::from_env().unwrap_or_else(|e| panic!("{e}"));
    let cache = Cache::standard();
    let sample = [kernel("siphash_round", true), kernel("fft8_q15", true)];
    assert_eq!(prove_parked_programs(&z3, &cache, &sample), (7, 14));
    // a merge across `burn` changes the words forward (the inverse stops at
    // the horizon either way); across `park b`/`wake b` it is right
    for (src, merged, want) in [(NEAR[1], MERGED[0], "RP"), (NEAR[2], MERGED[1], "PP")] {
        let got = outcomes(&z3, &cache, &lowered(src), &lowered(merged), "merge");
        assert_eq!(got, want, "{src}");
    }
    // an update moved past `burn c`: refuted forward; past `wake b`: no
    // certificate (the park-flag check refuses it, `opt_park.rs`)
    let got = outcomes(
        &z3,
        &cache,
        &lowered(MOVED[1].0),
        &lowered(MOVED[1].1),
        "moved",
    );
    assert_eq!(got, "RP");
    // a wrong constant while `gains.ki` is parked: that block refuted both
    // ways, every other block proved
    let (p, bad) = wrong_in_the_parked_span();
    let got = outcomes(&z3, &cache, &p.module, &bad, "wrong");
    assert_eq!(got.matches('R').count(), 2, "{got}");
    assert_eq!(got.matches('P').count(), got.len() - 2, "{got}");

    let fft = &sample[1];
    let (fft_opt, _) = optimize(&fft.module);
    for (tag, md) in [
        ("fft8_q15 parked", &fft.module),
        ("fft8_q15 parked+opt", &fft_opt),
    ] {
        for cert in backend_certs(tag, md, fft.msize) {
            let v = decide_with(&z3, &cache, &cert, cert::First::Exact);
            assert_eq!(v.outcome, Outcome::Proved, "{}: {v:?}", cert.name);
        }
    }
    crate::opt_park_cli_z3::verify_with_solver();
    crate::rewrite_frame::verify_with_solver();
}

#[cfg(feature = "opt-in")]
#[test]
#[ignore = "audit: periodic full parked --opt rewrite sweep"]
fn parked_programs_full_sweep_proves_both_ways() {
    let z3 = Z3::from_env().unwrap_or_else(|e| panic!("{e}"));
    let cache = Cache::standard();
    assert_eq!(prove_parked_programs(&z3, &cache, &real()), (34, 68));
}
