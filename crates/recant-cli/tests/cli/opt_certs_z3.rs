//! #25's certificates proved by the pinned Z3 (Tier 3; scripts/smt/setup.sh
//! fetches it), each kind in a cold cache of its own removed when the test
//! ends: `--opt` run as the CLI runs it with the solver, every rewrite it
//! keeps proved before it is kept (`recant_cli::certify::proves`'s rule),
//! giving exactly the Tier 1 module; every optimized program's `rewrite`
//! certificates against its original, and its `backend-sim`,
//! `backend-back-sim` and `invert-sim` ones; and every wrong rewrite
//! refuted in its one changed block, the others proved. Each certificate's
//! time and rlimit is printed, with a summary per kind.

use crate::opt_certs::{Built, INVERT_UNMADE, all_built, counts, inverted, sims_at};
use crate::opt_corpus::{UNDECIDED, certs};
use recant_mir::ir::Module;
use recant_opt::pipeline::optimize_checked;
use recant_smt::cert::{self, Certificate, Outcome, Verdict};
use recant_smt::cert_cache::Cache;
use recant_smt::solver::{self, Z3};

/// A cold certificate cache, removed when dropped (passed or not).
struct Cold(Cache, std::path::PathBuf);

impl Cold {
    fn new(kind: &str) -> Cold {
        let dir = std::path::Path::new(env!("CARGO_TARGET_TMPDIR"))
            .join(format!("opt25-{kind}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        Cold(Cache::at(&dir, &solver::pin()), dir)
    }
}

impl Drop for Cold {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.1);
    }
}

/// The simulation certificates of the optimized programs the pinned Z3
/// does not prove (kernel, claim, index in `Built::sims`), each with the
/// same claim of the unoptimized program unproved too (checked): the
/// solver runs out of its memory limit on them.
const SIM_UNPROVED: [(&str, &str, usize); 1] = [("suite::arith::fix16_div", "InvertSim", 2)];

/// Each wrong rewrite's verdict (`opt_certs::wrong`; the interpreter
/// shows each changes a run): `refuted`, or `undecided` within
/// `solver::ATTEMPT_RLIMIT`, which `--opt` refuses all the same (it keeps
/// only proved rewrites).
const WRONG: [(&str, &str); 19] = [
    ("siphash_round", "refuted"),
    ("fft8_q15", "refuted"),
    ("q16_sat", "refuted"),
    ("ekf_1d_q16", "refuted"),
    ("kernels::ops_signed", "undecided"),
    ("kernels::ops_inplace", "refuted"),
    ("kernels::ops_unsigned", "refuted"),
    ("kernels::refused_wide", "refuted"),
    ("kernels::qr_b", "refuted"),
    ("kernels::qr_d", "refuted"),
    ("kernels::q16::wrap_angle", "refuted"),
    ("kernels::quant::rounding_divide_by_pot", "refuted"),
    (
        "kernels::quant::saturating_rounding_doubling_high_mul",
        "refuted",
    ),
    ("suite::bits::rev", "refuted"),
    ("suite::arith::isqrt_newton", "refuted"),
    ("suite::arith::avg_floor", "refuted"),
    ("suite::compare::add_carries", "refuted"),
    ("suite::compare::le_signed", "refuted"),
    ("suite::checksum::crc32c_byte", "refuted"),
];

/// The pinned solver.
fn z3() -> Z3 {
    Z3::from_env().unwrap_or_else(|e| panic!("{e}"))
}

/// Decide `cs` in `cache`, printing each verdict as `kind`: the verdict,
/// or the solver's error (out of its memory limit, `solver::MEMORY_MB`).
fn decide(kind: &str, cache: &Cache, cs: &[Certificate]) -> Vec<Result<Verdict, String>> {
    let z3 = z3();
    let vs = recant_smt::cert_par::each(cs, |c| {
        cert::prove_in(&z3, cache, c, solver::ATTEMPT_RLIMIT)
    });
    for (c, v) in cs.iter().zip(&vs) {
        let what = match v.as_ref().map(|v| &v.outcome) {
            Ok(Outcome::Proved) => "PROVED",
            Ok(Outcome::Refuted(_)) => "REFUTED",
            Ok(Outcome::Vacuous) => "VACUOUS",
            Ok(Outcome::Unknown(_)) => "UNKNOWN",
            Err(e) if e.contains("out of memory") => "OUT OF MEMORY",
            Err(_) => "ERROR",
        };
        let (secs, rlimit) = v.as_ref().map_or((0.0, 0), |v| (v.secs, v.rlimit));
        println!(
            "{kind}: {:<60} {:?} {what} in {secs:.3} s, rlimit {rlimit}, {} bytes",
            c.name,
            c.claim,
            c.query.len()
        );
    }
    let ok: Vec<Verdict> = vs.iter().filter_map(|v| v.clone().ok()).collect();
    summary(kind, &ok);
    vs
}

/// Is `v` a proof?
fn proved(v: &Result<Verdict, String>) -> bool {
    matches!(
        v,
        Ok(Verdict {
            outcome: Outcome::Proved,
            ..
        })
    )
}

/// One line for `vs`: how many, the solver time, the summed and largest
/// rlimit.
fn summary(kind: &str, vs: &[Verdict]) {
    let secs: f64 = vs.iter().map(|v| v.secs).sum();
    let sum: u64 = vs.iter().map(|v| v.rlimit).sum();
    let max = vs.iter().map(|v| v.rlimit).max().unwrap_or(0);
    println!(
        "{kind}: {} certificates, {secs:.3} s solver time, rlimit {sum} in all, largest {max}",
        vs.len()
    );
}

/// `--opt` on `b`'s kernel as the CLI runs it with the solver: each
/// candidate kept only when its certificates are made and proved in
/// `cache`. The module, and each made candidate's number (from 1, as
/// `opt_corpus::certified` counts) with its verdicts.
fn cli_opt(b: &Built, cache: &Cache) -> (Module, Vec<(usize, String, Verdict)>) {
    let z3 = z3();
    let (mut out, mut n) = (Vec::new(), 0);
    let name = &b.kernel.name;
    let (m, _) = optimize_checked(&b.kernel.module, &mut |before, after| {
        n += 1;
        let Ok(cs) = certs(before, after, &format!("{name} c{n}")) else {
            return false;
        };
        cs.iter().all(|c| {
            let v = cert::prove_in(&z3, cache, c, solver::ATTEMPT_RLIMIT).expect("runs");
            let ok = matches!(v.outcome, Outcome::Proved);
            out.push((n, c.name.clone(), v));
            ok
        })
    });
    (m, out)
}

#[test]
#[ignore = "needs Z3: scripts/smt/setup.sh"]
fn every_opt_rewrite_and_its_program_prove_cold_in_z3_and_wrong_ones_are_refuted() {
    let start = std::time::Instant::now();
    let bs = all_built(false);
    println!("counts: {:?}", bs.iter().map(counts).collect::<Vec<_>>());
    println!("invert-sim not made: {INVERT_UNMADE:?}");
    let cold = Cold::new("rewrite");
    let runs = recant_smt::cert_par::each(&bs, |b| cli_opt(b, &cold.0));
    let mut kept = Vec::new();
    let mut undecided = Vec::new();
    for (b, (m, vs)) in bs.iter().zip(runs) {
        let k = b.kernel.name.as_str();
        for (n, name, v) in vs {
            let what = match &v.outcome {
                Outcome::Proved => "PROVED",
                Outcome::Unknown(_) => "UNDECIDED (refused)",
                other => panic!("{name}: {other:?}"),
            };
            println!(
                "rewrite: {name:<60} {what} in {:.3} s, rlimit {}",
                v.secs, v.rlimit
            );
            match v.outcome {
                Outcome::Proved => kept.push(v),
                _ => undecided.push((k, n)),
            }
        }
        assert!(m == b.opt.module, "{k}: the CLI's module");
    }
    assert_eq!(undecided, UNDECIDED.to_vec(), "the undecided candidates");
    summary("rewrite", &kept);
    let all = |f: &dyn Fn(&Built) -> &Vec<Certificate>| -> Vec<Certificate> {
        bs.iter().flat_map(|b| f(b).iter().cloned()).collect()
    };
    let whole = all(&|b| &b.whole);
    let cold = Cold::new("whole");
    for (c, v) in whole.iter().zip(decide("whole", &cold.0, &whole)) {
        assert!(proved(&v), "whole {}: {v:?}", c.name);
    }
    let cold = Cold::new("sim");
    let mut unproved = Vec::new();
    for b in bs.iter().filter(|b| !b.sims.is_empty()) {
        let k = b.kernel.name.as_str();
        let vs = decide("sim", &cold.0, &b.sims);
        let bad: Vec<usize> = (0..vs.len()).filter(|i| !proved(&vs[*i])).collect();
        if bad.is_empty() {
            continue;
        }
        // the same claims of the unoptimized program, for the same targets
        let ts = inverted(k, &b.kernel.module, &b.opt.module);
        let orig = sims_at(
            &b.kernel.module,
            b.kernel.msize,
            &format!("{k} original"),
            &ts,
        );
        let picked: Vec<Certificate> = bad.iter().map(|i| orig[*i].clone()).collect();
        let os = decide("sim-original", &cold.0, &picked);
        for (i, o) in bad.into_iter().zip(os) {
            let c = &b.sims[i];
            println!("sim unproved: {} {:?}; unoptimized: {o:?}", c.name, c.claim);
            assert!(!proved(&o), "{}: the unoptimized program's proves", c.name);
            unproved.push((k, format!("{:?}", c.claim), i));
        }
    }

    let cold = Cold::new("wrong");
    let mut wrong = Vec::new();
    for b in bs.iter().filter(|b| !b.wrong.is_empty()) {
        let vs = decide("wrong", &cold.0, &b.wrong);
        let yes = vs.iter().filter(|v| proved(v)).count();
        assert_eq!(yes, vs.len() - 1, "{}: one block put off", b.kernel.name);
        let what = match vs.iter().find(|v| !proved(v)) {
            Some(Ok(Verdict {
                outcome: Outcome::Refuted(_),
                ..
            })) => "refuted",
            Some(Ok(Verdict {
                outcome: Outcome::Unknown(_),
                ..
            })) => "undecided",
            other => panic!("{}: {other:?}", b.kernel.name),
        };
        wrong.push((b.kernel.name.as_str(), what));
    }
    let refuted = wrong.iter().filter(|w| w.1 == "refuted").count();
    println!(
        "wrong rewrites: {wrong:?}; {refuted} refuted; whole test {:.1} s",
        start.elapsed().as_secs_f64()
    );
    assert_eq!(wrong, WRONG.to_vec(), "the wrong rewrites' verdicts");
    let want: Vec<(&str, String, usize)> = SIM_UNPROVED
        .iter()
        .map(|(k, c, i)| (*k, c.to_string(), *i))
        .collect();
    assert_eq!(unproved, want, "the simulation certificates not proved");
}
