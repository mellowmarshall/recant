//! `--lift F --opt` (src/profile_opt.rs, #344): the lifted program
//! optimized under the lifter's entry contract and proved by the `lift`
//! certificate. Every lifted run of #52's tiers ([`RUNS`]) measured
//! before and after, with the regions kept and each verdict (opt-in: it
//! needs Z3); the CLI's label without Z3, the halves dropped, and the
//! usage errors (Tier 1).

use crate::support::{Temp, no_tools, recant, recant_tools};
use recant_cli::args::ANALYZE_OPT_NEEDS_LIFT;
use recant_cli::certify::NO_Z3;
use recant_cli::exit::Exit;
use recant_cli::profile_opt::{Proof, running, verdict};
use recant_opt::pipeline::optimize_under;
use recant_smt::solver::Z3;

/// The kernels' IR without debug info (one source, shared with
/// analyze_lifted.rs: a second `Once` would compile into the same
/// temporary directory and remove it under the other).
fn kernels_ir() -> &'static str {
    crate::lift_helpers::kernels_ir(0)
}

/// Every lifted run of the tiers, before and after `--opt` under the
/// contract, each optimized program through the CLI's own path
/// (`profile_opt::optimized`: proved by the `lift` certificate, or
/// refused and run as lifted). The table is printed; the summary is
/// pinned.
#[cfg(feature = "opt-in")]
#[test]
#[ignore = "audit: periodic 80-run lifted --opt sweep"]
fn lifted_tier_runs_under_the_contract() {
    use crate::lift_helpers::{LIFT_BUDGET, opts, suite_ir};
    use recant_cli::{
        profile::{Class, Profile, profile_lifted_runs},
        profile_pisa,
    };
    use recant_emu::step::DEFAULT_STEPS;
    use recant_lift::Lifted;
    use recant_mir::ir::Module;
    use recant_opt::{pass::Method, pipeline::optimize};
    use recant_smt::{
        cert::{self, Outcome},
        cert_lift::{self, Io},
        llvm_ir, llvm_unroll,
    };
    use std::collections::BTreeMap;

    /// The R-MIR fuel of every run: #266 ran `gcd` and `qr_rounds_a` (n = 10)
    /// with `--fuel 64` (the emulator has no fuel, so PISA-T is the same).
    const FUEL: u32 = 64;

    /// The RFC 8439 §2.1.1 quarter-round input.
    const QR: [u32; 4] = [0x1111_1111, 0x0102_0304, 0x9b8d_6f43, 0x0123_4567];

    /// The default inputs, cut to the arity (#142 stage 2, which #266 kept).
    const DEFAULT: [u32; 3] = [0x1234_5678, 0x9abc_def0, 7];

    /// Every lifted run of #52's tiers, in #266's order (comment on #52,
    /// "All 80 runs"): the function and its inputs (empty: [`DEFAULT`]). 77
    /// have a measured N_CMOS; `isqrt_newton`'s 3 are refused by the count
    /// (its RV32 code calls a panic) and are measured here all the same.
    const RUNS: &[(&str, &[u32])] = &[
        ("suite::bits::pop", &[]),
        ("suite::bits::parity", &[]),
        ("suite::bits::nlz", &[]),
        ("suite::bits::ntz", &[]),
        ("suite::bits::ilog2", &[]),
        ("suite::bits::rev", &[]),
        ("suite::bits::gray_encode", &[]),
        ("suite::bits::gray_decode", &[]),
        ("suite::bits::morton", &[]),
        ("suite::bits::clp2", &[]),
        ("suite::bits::flp2", &[]),
        ("suite::bits::haszero", &[]),
        ("suite::arith::abs", &[]),
        ("suite::arith::avg_floor", &[]),
        ("suite::arith::isqrt", &[0]),
        ("suite::arith::isqrt", &[0x18]),
        ("suite::arith::isqrt", &[0xffff_ffff]),
        ("suite::arith::gcd", &[0x9fc6, 0x5e4c]),
        ("suite::arith::gcd", &[1, 0xffff_ffff]),
        ("suite::arith::modexp16", &[3, 7, 0xb]),
        ("suite::arith::modexp16", &[0xffff, 0xffff, 0xfff1]),
        ("suite::arith::fix16_mul", &[]),
        ("suite::arith::fix16_sadd", &[]),
        ("suite::arith::fix16_div", &[]),
        ("suite::hash::xorshift32", &[]),
        ("suite::hash::pcg_rxs_m_xs", &[]),
        ("suite::hash::pcg_step", &[0]),
        ("suite::hash::pcg_hash", &[]),
        ("suite::hash::fmix32", &[]),
        ("suite::hash::murmur3_word", &[0x7473_6574, 0]),
        ("suite::hash::murmur3_word", &[0x7473_6574, 0x9747_b28c]),
        ("suite::hash::lowbias32", &[]),
        ("suite::hash::lowbias32_r", &[]),
        ("suite::hash::triple32", &[]),
        ("suite::hash::triple32_r", &[]),
        ("suite::hash::fnv1a_byte", &[0x811c_9dc5, 0x61]),
        ("suite::hash::oaat_byte", &[0, 0x61]),
        ("suite::hash::oaat_final", &[]),
        ("suite::checksum::crc32c_word", &[0xffff_ffff, 0]),
        ("suite::checksum::crc32c_byte", &[0xffff_ffff, 0]),
        ("suite::checksum::adler32_byte", &[1, 0x57]),
        ("suite::checksum::fletcher16_byte", &[0, 0x61]),
        ("suite::bits::shuffle", &[]),
        ("suite::bits::unshuffle", &[]),
        ("suite::bits::hasvalue", &[]),
        ("suite::bits::hasless", &[]),
        ("suite::arith::icbrt", &[0]),
        ("suite::arith::icbrt", &[0x1d]),
        ("suite::arith::icbrt", &[0xffff_ffff]),
        ("suite::arith::ilog10", &[]),
        ("suite::arith::divu10", &[]),
        ("suite::arith::isqrt_newton", &[0]),
        ("suite::arith::isqrt_newton", &[0x18]),
        ("suite::arith::isqrt_newton", &[0xffff_ffff]),
        ("suite::arith::gcd_euclid", &[0x9fc6, 0x5e4c]),
        ("suite::arith::gcd_euclid", &[1, 0xffff_ffff]),
        ("suite::compare::sign", &[]),
        ("suite::compare::sign_bth", &[]),
        ("suite::compare::is_pow2", &[]),
        ("suite::compare::cmp3", &[]),
        ("suite::compare::add_overflows", &[]),
        ("suite::compare::sub_overflows", &[]),
        ("suite::compare::add_carries", &[]),
        ("suite::compare::le_signed", &[]),
        ("suite::compare::doz", &[]),
        ("suite::compare::max_doz", &[]),
        ("suite::compare::abs_diff", &[]),
        ("suite::compare::in_bounds", &[]),
        ("suite::compare::in_bounds_direct", &[]),
        ("kernels::qr_a", &QR),
        ("kernels::qr_b", &QR),
        ("kernels::qr_c", &QR),
        ("kernels::qr_d", &QR),
        ("kernels::qr_rounds_a", &[QR[0], QR[1], QR[2], QR[3], 1]),
        ("kernels::qr_rounds_a", &[QR[0], QR[1], QR[2], QR[3], 2]),
        ("kernels::qr_rounds_a", &[QR[0], QR[1], QR[2], QR[3], 10]),
        ("kernels::crc32_step", &[0xffff_ffff, 0]),
        ("kernels::crc32_step", &[0xffff_ffff, 1]),
        ("kernels::crc32_byte", &[0xffff_ffff, 0x31]),
        ("kernels::qr", &QR),
    ];

    /// The IR files of both crates, written once per test.
    struct Files {
        kernels: Temp,
        suite: Temp,
    }

    impl Files {
        fn new() -> Files {
            Files {
                kernels: Temp::with("kernels.ll", kernels_ir()),
                suite: Temp::with("suite.ll", suite_ir()),
            }
        }

        /// The IR file and text of `func`'s crate.
        fn of(&self, func: &str) -> (&str, &'static str) {
            let (t, ir) = match func.starts_with("kernels::") {
                true => (&self.kernels, kernels_ir()),
                false => (&self.suite, suite_ir()),
            };
            (t.path().to_str().expect("UTF-8 path"), ir)
        }
    }

    /// `func`'s inputs for a run: given, or [`DEFAULT`] cut to its arity.
    fn inputs(given: &[u32], arity: usize) -> Vec<u32> {
        match given {
            [] => DEFAULT[..arity].to_vec(),
            g => g.to_vec(),
        }
    }

    /// The PISA-T steps of a precompiled module `b` / `m` from `store` (no halves).
    fn pisa_steps(b: &recant_backend::Compiled, m: &Module, store: &[u32]) -> u64 {
        let (l, _, _) = profile_pisa::run(b, m, store, DEFAULT_STEPS, None, &mut ());
        assert!(l.finished());
        l.steps
    }

    /// One run's row.
    struct Row {
        name: String,
        before: u64,
        after: u64,
        kept: BTreeMap<&'static str, usize>,
        updates: usize,
        proof: Proof,
    }

    /// Per-function precomputed oracle state shared across repeated input runs
    /// of the same function (`modexp16`, `isqrt`, `icbrt`, `gcd`, etc.).
    struct FuncOracle {
        opt_module: Module,
        compiled_opt: Option<recant_backend::Compiled>,
        proved: Option<bool>,
        kept: BTreeMap<&'static str, usize>,
        updates: usize,
    }

    /// No-contract `optimize` check state built in parallel with [`FuncOracle`].
    struct PlainOracle {
        module: Module,
        compiled: recant_backend::Compiled,
    }

    /// The method's name in the table.
    fn method(m: Method) -> &'static str {
        match m {
            Method::Slots => "slots",
            Method::Pmh => "PMH",
            Method::Serial => "step form",
        }
    }

    /// The test's own oracle: does `cert::prove` prove the `lift` certificate
    /// of `m` as `l`'s module (the function `func` of `ir`)? Built here, not
    /// through `profile_opt::proves`, so the CLI's verdict is checked against
    /// the solver's own outcome on whichever side of the rlimit a run lands.
    fn certificate_proves(ir: &str, func: &str, l: &Lifted, m: &Module) -> bool {
        let syms: Vec<String> = llvm_ir::defines(ir)
            .into_iter()
            .filter(|s| recant_lift::parse::names(s, func))
            .collect();
        let f = llvm_ir::read(ir, &syms[0]).expect("reads");
        let f = llvm_unroll::by(&f, &l.unrolled).expect("unrolls");
        let c = recant_mir::wf::check(m).expect("well formed");
        let Ok(cert) = cert_lift::lift(&f, &c, &Io::of(l), func) else {
            return false;
        };
        let z3 = Z3::from_env().unwrap_or_else(|e| panic!("{e}"));
        let v = cert::prove(&z3, &cert).expect("decided or not");
        v.outcome == Outcome::Proved
    }

    fn build_plain(lifted: &Lifted) -> PlainOracle {
        let (module, _) = optimize(&lifted.module);
        let wf = recant_mir::wf::check(&module).expect("well formed");
        let compiled = recant_backend::compile(&wf).expect("compiles");
        PlainOracle { module, compiled }
    }

    fn build_oracle(files: &Files, func: &str, lifted: &Lifted) -> FuncOracle {
        let (_, ir) = files.of(func);
        let (opt_module, report) = optimize_under(&lifted.module, &lifted.contract());
        let proved = if opt_module != lifted.module {
            Some(certificate_proves(ir, func, lifted, &opt_module))
        } else {
            None
        };
        let compiled_opt = if proved == Some(true) {
            let c = recant_mir::wf::check(&opt_module).expect("well formed");
            Some(recant_backend::compile(&c).expect("compiles"))
        } else {
            None
        };
        let mut kept = BTreeMap::new();
        for r in report.regions.iter().filter(|r| r.accepted) {
            let (m, _) = r.best.expect("a kept region has a method");
            *kept.entry(method(m)).or_insert(0) += 1;
        }
        let updates = report.updates.iter().filter(|u| u.accepted).count();
        FuncOracle {
            opt_module,
            compiled_opt,
            proved,
            kept,
            updates,
        }
    }

    /// Profile every input row of `func` before and after `--opt`, preparing the
    /// lifted function (and its `--opt` proof + PISA-T compilation) once per
    /// function instead of re-reading/re-gating IR and re-certifying per input row.
    fn run_func_profiles(
        files: &Files,
        lifted: &Lifted,
        func: &str,
        givens: &[&[u32]],
    ) -> Vec<(Profile, Profile)> {
        let (file, ir) = files.of(func);
        let run_opts: Vec<_> = givens
            .iter()
            .map(|given| {
                let args = inputs(given, lifted.inputs.len());
                opts(&args, FUEL, LIFT_BUDGET)
            })
            .collect();
        let before = profile_lifted_runs(file, ir, func, lifted, &run_opts, false).expect(func);
        let after = profile_lifted_runs(file, ir, func, lifted, &run_opts, true).expect(func);
        before
            .into_iter()
            .zip(after)
            .map(|((b, _), (a, _))| (b, a))
            .collect()
    }

    /// Check `(before, after)` for `(func, given)` against its oracle and format `Row`.
    fn check_row(
        lifted: &Lifted,
        plain: &PlainOracle,
        oracle: &FuncOracle,
        case: (&str, &[u32], usize),
        profiles: (Profile, Profile),
    ) -> Row {
        let (func, given, n) = case;
        let (before, after) = profiles;
        let args = inputs(given, lifted.inputs.len());
        let proof = after.opt.clone().expect("a verdict");
        if let Some(proved) = oracle.proved {
            assert_eq!(
                proof.optimized(),
                proved,
                "{func}: run optimized <=> proved"
            );
            assert_eq!(matches!(proof, Proof::Proved { .. }), proved, "{func}");
        }
        let store = lifted.store(&args);
        let _ = pisa_steps(&plain.compiled, &plain.module, &store);
        match proof.optimized() {
            true => {
                assert_eq!(after.pisa.get(Class::Uncompute), 0, "{func}: no halves");
                let compiled = oracle
                    .compiled_opt
                    .as_ref()
                    .expect("proved module compiled");
                assert_eq!(
                    after.pisa.steps,
                    pisa_steps(compiled, &oracle.opt_module, &store),
                    "{func}: m is measured"
                );
            }
            false => assert_eq!(after.pisa, before.pisa, "{func}: run as lifted"),
        }
        Row {
            name: format!("{func} #{n}"),
            before: before.pisa.steps,
            after: after.pisa.steps,
            kept: oracle.kept.clone(),
            updates: oracle.updates,
            proof,
        }
    }

    /// The table, as markdown.
    fn table(rows: &[Row]) -> String {
        let mut o = String::from(
            "| run | PISA-T as lifted | under the contract | ratio | regions kept (method) | e-graph rewrites kept | lift certificate |\n|---|---|---|---|---|---|---|\n",
        );
        for r in rows {
            let kept: Vec<String> = r.kept.iter().map(|(m, n)| format!("{n} {m}")).collect();
            let proof = match &r.proof {
                Proof::Proved { rlimit } => format!("proved (rlimit {rlimit})"),
                Proof::Refused(why) => format!("refused: {}", why.replace('|', "/")),
                p => p.name().to_string(),
            };
            o += &format!(
                "| {} | {} | {} | {:.2}× | {} | {} | {proof} |\n",
                r.name,
                r.before,
                r.after,
                r.before as f64 / r.after as f64,
                kept.join(", "),
                r.updates,
            );
        }
        o
    }

    /// Schedule the slowest lifted functions first so worker threads finish evenly.
    fn priority(func: &str) -> u8 {
        match func {
            "suite::arith::modexp16" => 0,
            "suite::arith::fix16_div" => 1,
            "suite::arith::isqrt_newton" | "suite::arith::icbrt" | "suite::arith::isqrt" => 2,
            "suite::arith::gcd" | "suite::arith::gcd_euclid" => 3,
            _ => 4,
        }
    }

    let files = Files::new();
    let mut seen: BTreeMap<&str, usize> = BTreeMap::new();
    // RECANT_344_RUNS=FROM..TO measures a part (a long run split by hand)
    let part = std::env::var("RECANT_344_RUNS").ok();
    let range = part
        .as_deref()
        .and_then(|p| p.split_once(".."))
        .map(|(a, b)| (a.parse().expect("FROM"), b.parse().expect("TO")));
    let (from, to) = range.unwrap_or((0, RUNS.len()));
    let mut work: Vec<(usize, &str, &[u32], usize)> = Vec::new();
    let mut distinct: Vec<&str> = Vec::new();
    for (k, (func, given)) in RUNS.iter().enumerate() {
        let n = seen.entry(func).or_insert(0);
        if (from..to).contains(&k) {
            work.push((work.len(), *func, *given, *n));
            if !distinct.contains(func) {
                distinct.push(*func);
            }
        }
        *n += 1;
    }
    type FuncInput<'a> = (usize, &'a [u32], usize);
    type RunResult<'a> = (usize, &'a str, &'a [u32], usize, Profile, Profile);

    let mut by_func: BTreeMap<&str, Vec<FuncInput<'_>>> = BTreeMap::new();
    for &(orig_idx, func, given, n) in &work {
        by_func.entry(func).or_default().push((orig_idx, given, n));
    }

    enum Job<'a> {
        Oracle(&'a str),
        Plain(&'a str),
        FuncRuns(&'a str),
    }
    enum Done<'a> {
        Oracle(&'a str, FuncOracle),
        Plain(&'a str, PlainOracle),
        Runs(Vec<RunResult<'a>>),
    }

    let gated_kernels = recant_lift::gate(kernels_ir()).expect("kernels IR gates");
    let gated_suite = recant_lift::gate(suite_ir()).expect("suite IR gates");
    let lift_workers = std::thread::available_parallelism()
        .map_or(4, |n| n.get())
        .min(distinct.len().max(1));
    let lift_next = std::sync::atomic::AtomicUsize::new(0);
    let lifted_vec: Vec<(&str, Lifted)> = std::thread::scope(|s| {
        let hs: Vec<_> = (0..lift_workers)
            .map(|_| {
                let distinct = &distinct;
                let lift_next = &lift_next;
                let gated_kernels = &gated_kernels;
                let gated_suite = &gated_suite;
                s.spawn(recant_meter::carry(move || {
                    let mut out = Vec::new();
                    loop {
                        let i = lift_next.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
                        let Some(&func) = distinct.get(i) else {
                            break;
                        };
                        let gated = if func.starts_with("kernels::") {
                            gated_kernels
                        } else {
                            gated_suite
                        };
                        let l = recant_lift::lift_gated(gated, func)
                            .unwrap_or_else(|e| panic!("{func}: {e}"));
                        out.push((func, l));
                    }
                    out
                }))
            })
            .collect();
        hs.into_iter()
            .flat_map(|h| h.join().expect("lift worker"))
            .collect()
    });
    let lifted: BTreeMap<&str, Lifted> = lifted_vec.into_iter().collect();

    let mut jobs: Vec<(u8, Job<'_>)> = Vec::with_capacity(distinct.len() * 3);
    for &func in &distinct {
        jobs.push((priority(func), Job::Oracle(func)));
        jobs.push((priority(func), Job::Plain(func)));
        jobs.push((priority(func), Job::FuncRuns(func)));
    }
    jobs.sort_by_key(|(prio, _)| *prio);

    let workers = std::thread::available_parallelism()
        .map_or(4, |n| n.get())
        .min(jobs.len().max(1));
    let next = std::sync::atomic::AtomicUsize::new(0);
    let done: Vec<Done<'_>> = std::thread::scope(|s| {
        let hs: Vec<_> = (0..workers)
            .map(|_| {
                let files = &files;
                let lifted = &lifted;
                let by_func = &by_func;
                let jobs = &jobs;
                let next = &next;
                s.spawn(recant_meter::carry(move || {
                    let mut out = Vec::new();
                    loop {
                        let i = next.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
                        let Some((_, job)) = jobs.get(i) else {
                            break;
                        };
                        match *job {
                            Job::Oracle(func) => {
                                out.push(Done::Oracle(
                                    func,
                                    build_oracle(files, func, &lifted[func]),
                                ));
                            }
                            Job::Plain(func) => {
                                out.push(Done::Plain(func, build_plain(&lifted[func])));
                            }
                            Job::FuncRuns(func) => {
                                let entries = &by_func[func];
                                let givens: Vec<&[u32]> =
                                    entries.iter().map(|&(_, g, _)| g).collect();
                                let profiles =
                                    run_func_profiles(files, &lifted[func], func, &givens);
                                let rows = entries
                                    .iter()
                                    .zip(profiles)
                                    .map(|(&(orig_idx, given, n), (before, after))| {
                                        (orig_idx, func, given, n, before, after)
                                    })
                                    .collect();
                                out.push(Done::Runs(rows));
                            }
                        }
                    }
                    out
                }))
            })
            .collect();
        hs.into_iter()
            .flat_map(|h| h.join().expect("lifted_opt worker"))
            .collect()
    });
    let mut oracles: BTreeMap<&str, FuncOracle> = BTreeMap::new();
    let mut plains: BTreeMap<&str, PlainOracle> = BTreeMap::new();
    let mut runs = Vec::with_capacity(work.len());
    for item in done {
        match item {
            Done::Oracle(func, o) => {
                oracles.insert(func, o);
            }
            Done::Plain(func, p) => {
                plains.insert(func, p);
            }
            Done::Runs(rs) => {
                runs.extend(rs);
            }
        }
    }
    let mut indexed: Vec<(usize, Row)> = runs
        .into_iter()
        .map(|(orig_idx, func, given, n, before, after)| {
            (
                orig_idx,
                check_row(
                    &lifted[func],
                    &plains[func],
                    &oracles[func],
                    (func, given, n),
                    (before, after),
                ),
            )
        })
        .collect();
    indexed.sort_by_key(|(i, _)| *i);
    let rows: Vec<Row> = indexed.into_iter().map(|(_, r)| r).collect();
    if range.is_some() {
        println!("{}", table(&rows));
        return;
    }
    let t = table(&rows);
    println!("{t}");
    if let Ok(out) = std::env::var("RECANT_344_TABLE") {
        std::fs::write(&out, &t).expect("the table file");
    }
    assert_eq!(rows.len(), 80);
    // icbrt's proof spent 100,008,264 (the first solver run), at the attempt rlimit
    // (`recant_smt::solver::ATTEMPT_RLIMIT`, 1e8): a Z3 or encoding change can
    // move it across it. Across it, the CLI refuses the program and runs it as
    // lifted (a lost rewrite, never a wrong run), so these 3 runs are pinned to
    // either verdict, with its count, and (in `row`, as every run) to the
    // solver's own outcome: proved <=> run optimized; the summary is pinned over
    // the other 77. (Since #669, isqrt lifts directly to its 1000-step optimal
    // form and is unchanged under --opt.)
    let near = |r: &Row| r.name.starts_with("suite::arith::icbrt #");
    for r in rows.iter().filter(|r| near(r)) {
        match &r.proof {
            Proof::Proved { .. } => assert!(r.after < r.before, "{}", r.name),
            Proof::Refused(_) => assert_eq!(r.after, r.before, "{}", r.name),
            p => panic!("{}: {p:?}", r.name),
        }
    }
    let rest: Vec<&Row> = rows.iter().filter(|r| !near(r)).collect();
    let count = |name: &str| rest.iter().filter(|r| r.proof.name() == name).count();
    // the 4 refused (`isqrt_newton` x 3, `fix16_div`) hold a loop lifted in
    // place, which the `lift` certificate cannot state: they run as lifted
    // (`fix16_div` has had a candidate since #743 changed the backend's
    // residency weights, which recant-opt's cost reads through its layout;
    // since #656, #672 and #669 folded pure expressions, return-only ancillas
    // and constant-arm selects, more kernels come out of the lifter already
    // optimal; since #751 the backend splits a disjoint-bit `|` itself, and
    // `nlz`, `morton`, `fix16_mul` and `sign` come out of it at the PISA-T
    // figure the optimizer gave them before, 178, 214, 134 and 28);
    // fletcher16_byte's `% 255` lifted as a reciprocal (#366) leaves the
    // optimizer nothing
    assert_eq!(
        (count("proved"), count("unchanged"), count("refused")),
        (11, 62, 4)
    );
    let fall: Vec<&&Row> = rest.iter().filter(|r| r.after < r.before).collect();
    assert_eq!(fall.len(), 11);
    assert!(fall.iter().all(|r| matches!(r.proof, Proof::Proved { .. })));
    let beyond = fall.iter().filter(|r| !r.name.contains("crc32"));
    let tenth = beyond.filter(|r| r.before * 10 >= r.after * 11).count();
    assert_eq!(tenth, 5, "runs past crc32 that fall by 1.1x or more");
    let serial: Vec<&str> = rows
        .iter()
        .filter(|r| r.after < r.before && r.kept.contains_key("step form"))
        .map(|r| r.name.as_str())
        .collect();
    assert_eq!(
        serial,
        [
            "suite::checksum::crc32c_byte #0",
            "kernels::crc32_step #0",
            "kernels::crc32_step #1",
            "kernels::crc32_byte #0"
        ]
    );
    let at = |name: &str| {
        let r = rows.iter().find(|r| r.name == name).expect(name);
        (r.before, r.after)
    };
    assert_eq!(at("kernels::crc32_byte #0"), (358, 59));
    assert_eq!(at("suite::checksum::crc32c_byte #0"), (356, 59));
    // `reverse_bits` is disjoint-bit `|`s: 1707 as lifted before #751
    assert_eq!(at("suite::bits::rev #0"), (706, 333));
    assert_eq!(at("suite::arith::fix16_mul #0"), (134, 134));
    assert_eq!(at("suite::arith::fix16_sadd #0"), (72, 72));
    assert_eq!(at("suite::checksum::fletcher16_byte #0"), (132, 132));
}

/// Without Z3, `profile --lift --opt` runs the optimized program with the
/// sampled check only, and says so: on stderr, and in the label after the
/// function. `crc32_step` takes the step form: 42 PISA-T steps as lifted
/// (21 forward, 20 uncompute, 1 control) and 17 optimized, all forward.
#[test]
fn without_the_solver_lift_opt_is_labelled_not_certified() {
    let ir = Temp::with("kernels.ll", kernels_ir());
    let file = ir.path().to_str().expect("UTF-8 path");
    let base = ["profile", file, "--lift", "kernels::crc32_step", "--store"];
    let lifted = recant_tools(&[&base[..], &["0xffffffff,1"]].concat(), &no_tools());
    assert_eq!(lifted.code, Exit::Ok, "{lifted:?}");
    assert!(
        lifted.out.contains("PISA-T        42        21        20"),
        "{lifted:?}"
    );
    let args = [&base[..], &["0xffffffff,1", "--opt"]].concat();
    let r = recant_tools(&args, &no_tools());
    assert_eq!(r.code, Exit::Ok, "{r:?}");
    assert!(
        r.err.starts_with(NO_Z3) && r.err.contains("not certified"),
        "{r:?}"
    );
    assert!(
        r.out.contains("(lifted kernels::crc32_step; --opt under the lifter's entry contract: NOT certified (no Z3)"),
        "{r:?}"
    );
    assert!(
        r.out.contains("PISA-T        17        16         0"),
        "{r:?}"
    );
    let j = recant_tools(&[&args[..], &["--json"]].concat(), &no_tools());
    assert!(
        j.out
            .contains("\"opt\":{\"proof\":\"unproved\",\"rlimit\":null,\"why\":"),
        "{j:?}"
    );
    assert!(j.out.contains("\"u\":0,"), "{j:?}");
}

/// A program the passes do not change runs as lifted, halves and all:
/// `kernels::qr` (13 PISA-T steps, no rewrite kept).
#[test]
fn a_lifted_program_with_no_rewrite_runs_as_lifted() {
    let ir = Temp::with("kernels.ll", kernels_ir());
    let file = ir.path().to_str().expect("UTF-8 path");
    let store = "0x11111111,0x01020304,0x9b8d6f43,0x01234567";
    let r = recant_tools(
        &[
            "profile",
            file,
            "--lift",
            "kernels::qr",
            "--store",
            store,
            "--opt",
            "--json",
        ],
        &no_tools(),
    );
    assert_eq!(r.code, Exit::Ok, "{r:?}");
    assert!(r.err.is_empty(), "{r:?}");
    assert!(r.out.contains("\"opt\":{\"proof\":\"unchanged\""), "{r:?}");
    assert!(r.out.contains("\"steps\":13,"), "{r:?}");
}

/// `analyze --lift --opt` gives the optimized run's figure and tier
/// (its statements name no LLVM line); `analyze --opt` without `--lift`
/// is a usage error.
#[test]
fn analyze_takes_opt_with_lift_only() {
    let ir = Temp::with("kernels.ll", kernels_ir());
    let file = ir.path().to_str().expect("UTF-8 path");
    let r = recant_tools(
        &[
            "analyze",
            file,
            "--lift",
            "kernels::crc32_step",
            "--store",
            "0xffffffff,1",
            "--cmos-ops",
            "9",
            "--opt",
            "--json",
        ],
        &no_tools(),
    );
    assert_eq!(r.code, Exit::Ok, "{r:?}");
    assert!(r.out.contains("\"opt\":{\"proof\":\"unproved\""), "{r:?}");
    let pisa = r.out.split("\"pisa\":").nth(1).expect("the PISA-T level");
    assert!(
        pisa.contains("\"name\":\"main\""),
        "main has a figure: {r:?}"
    );
    // 17 steps against N_CMOS 9 (#266's count): Tier A, where the 52
    // steps as lifted are depends
    assert!(pisa.contains("\"tier\":\"A\""), "{r:?}");
    let ex = crate::support::examples_dir().join("dot_product.rc");
    let r = recant(&["analyze", ex.to_str().expect("UTF-8"), "--opt"]);
    assert_eq!(r.code, Exit::Usage, "{r:?}");
    assert!(r.err.contains(ANALYZE_OPT_NEEDS_LIFT), "{r:?}");
}

/// The module that runs is the candidate only under a verdict that runs
/// it (proved, or unproved without Z3); a refused or unchanged program
/// runs as lifted. Without Z3 the verdict on a changed candidate is
/// unproved, and on the lifted module itself unchanged.
#[test]
fn a_refused_candidate_runs_as_lifted() {
    let l = recant_lift::lift(kernels_ir(), "kernels::crc32_step").expect("lifts");
    let (m, _) = optimize_under(&l.module, &l.contract());
    assert_ne!(m, l.module);
    let refused = Proof::Refused("not proved".into());
    assert_eq!(running(&l, m.clone(), &refused), l.module);
    assert_eq!(running(&l, m.clone(), &Proof::Unchanged), l.module);
    assert_eq!(running(&l, m.clone(), &Proof::Proved { rlimit: 0 }), m);
    let none = verdict(
        Err("no Z3 here"),
        kernels_ir(),
        "kernels::crc32_step",
        &l,
        &m,
    );
    assert_eq!(none, Proof::Unproved("no Z3 here".into()));
    assert_eq!(running(&l, m.clone(), &none), m);
    let same = verdict(
        Err("no Z3 here"),
        kernels_ir(),
        "kernels::crc32_step",
        &l,
        &l.module,
    );
    assert_eq!(same, Proof::Unchanged);
}

/// With Z3, the verdict is the `lift` certificate's on the candidate it
/// is given: `crc32_step`'s optimized module is proved and runs, and the
/// same module with its first constant one off is refuted, refused, and
/// the lifted program runs.
#[test]
#[ignore = "needs Z3 (scripts/smt/setup.sh): the lift verdict on a right and a wrong candidate"]
fn with_the_solver_a_wrong_candidate_is_refused() {
    let z3 = Z3::from_env().unwrap_or_else(|e| panic!("{e}"));
    let (ir, func) = (kernels_ir(), "kernels::crc32_step");
    let l = recant_lift::lift(ir, func).expect("lifts");
    let (m, _) = optimize_under(&l.module, &l.contract());
    let right = verdict(Ok(&z3), ir, func, &l, &m);
    assert!(matches!(right, Proof::Proved { .. }), "{right:?}");
    assert_eq!(running(&l, m.clone(), &right), m);
    let mut wrong = m.clone();
    assert!(crate::opt::literal_off_by_one(&mut wrong), "a constant");
    let p = verdict(Ok(&z3), ir, func, &l, &wrong);
    let Proof::Refused(why) = &p else {
        panic!("a wrong candidate is refused: {p:?}");
    };
    assert!(why.contains("Refuted"), "{why}");
    assert_eq!(running(&l, wrong, &p), l.module);
}
