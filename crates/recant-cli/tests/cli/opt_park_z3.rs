//! #1049's certificates proved by the pinned Z3 (Tier 3;
//! scripts/smt/setup.sh fetches it), in a cold cache of their own removed
//! when the test ends (`opt_park.rs` has the programs): `--opt` run as the
//! CLI runs it with the solver on each real program that parks, every
//! rewrite kept only when its certificates (forward and backward, with
//! park flags and memory) prove, giving exactly the sampled module; each
//! optimized program's certificates against its original; the near misses
//! and mutants decided. Each certificate's time and rlimit is printed.

use crate::opt_corpus::certs;
use crate::opt_park::{MERGED, MOVED, NEAR, lowered, real, wrong_in_the_parked_span};
use recant_mir::ir::Module;
use recant_opt::pipeline::{optimize, optimize_checked};
use recant_smt::cert::{self, Certificate, Outcome, Verdict};
use recant_smt::cert_cache::Cache;
use recant_smt::solver::{self, Z3};

/// A cold certificate cache, removed when dropped (passed or not).
struct Cold(Cache, std::path::PathBuf);

impl Cold {
    fn new(kind: &str) -> Cold {
        let dir = std::path::Path::new(env!("CARGO_TARGET_TMPDIR"))
            .join(format!("opt1049-{kind}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        Cold(Cache::at(&dir, &solver::pin()), dir)
    }
}

impl Drop for Cold {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.1);
    }
}

/// `c` decided in `cache`, printed.
fn decide(z3: &Z3, cache: &Cache, c: &Certificate) -> Verdict {
    let v = cert::prove_in(z3, cache, c, solver::ATTEMPT_RLIMIT).expect("the solver runs");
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

#[test]
#[ignore = "needs Z3: scripts/smt/setup.sh"]
fn with_the_solver_parked_programs_prove_cold_both_ways_and_mutants_are_refuted() {
    let z3 = Z3::from_env().unwrap_or_else(|e| panic!("{e}"));
    let cold = Cold::new("rewrite");
    let (mut made, mut kept) = (0, 0);
    for p in real() {
        // the CLI's rule (`recant_cli::certify::proves`), in the cold cache
        let mut n = 0;
        let (m, _) = optimize_checked(&p.module, &mut |before, after| {
            n += 1;
            let cs = certs(before, after, &format!("{} c{n}", p.name)).expect("made");
            made += cs.len();
            let ok = cs
                .iter()
                .all(|c| decide(&z3, &cold.0, c).outcome == Outcome::Proved);
            kept += usize::from(ok);
            ok
        });
        assert!(
            m == optimize(&p.module).0,
            "{}: every rewrite proves",
            p.name
        );
        let whole = outcomes(&z3, &cold.0, &p.module, &m, &format!("{} whole", p.name));
        assert!(whole.chars().all(|c| c == 'P'), "{}: {whole}", p.name);
    }
    println!("{kept} rewrites kept, {made} certificates proved");
    assert_eq!((kept, made), (32, 64));
    // a merge across `burn` changes the words forward (the inverse stops at
    // the horizon either way); across `park b`/`wake b` it is right
    for (src, merged, want) in [(NEAR[1], MERGED[0], "RP"), (NEAR[2], MERGED[1], "PP")] {
        let got = outcomes(&z3, &cold.0, &lowered(src), &lowered(merged), "merge");
        assert_eq!(got, want, "{src}");
    }
    // an update moved past `burn c`: refuted forward; past `wake b`: no
    // certificate (the park-flag check refuses it, `opt_park.rs`)
    let got = outcomes(
        &z3,
        &cold.0,
        &lowered(MOVED[1].0),
        &lowered(MOVED[1].1),
        "moved",
    );
    assert_eq!(got, "RP");
    // a wrong constant while `gains.ki` is parked: that block refuted both
    // ways, every other block proved
    let (p, bad) = wrong_in_the_parked_span();
    let got = outcomes(&z3, &cold.0, &p.module, &bad, "wrong");
    assert_eq!(got.matches('R').count(), 2, "{got}");
    assert_eq!(got.matches('P').count(), got.len() - 2, "{got}");
}
