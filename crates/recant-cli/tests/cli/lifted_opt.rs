//! `--lift F --opt` (src/profile_opt.rs, #344): the lifted program
//! optimized under the lifter's entry contract and proved by the `lift`
//! certificate. Every lifted run of #52's tiers ([`RUNS`]) measured
//! before and after, with the regions kept and each verdict (opt-in: it
//! needs Z3); the CLI's label without Z3, the halves dropped, and the
//! usage errors (Tier 1).

use crate::profile::{LIFT_BUDGET, lift_ir, opts, suite_ir};
use crate::support::{Temp, no_tools, recant, recant_tools};
use recant_cli::args::ANALYZE_OPT_NEEDS_LIFT;
use recant_cli::certify::NO_Z3;
use recant_cli::exit::Exit;
use recant_cli::profile::{Class, Profile, profile};
use recant_cli::profile_opt::Proof;
use recant_cli::profile_pisa;
use recant_emu::step::DEFAULT_STEPS;
use recant_mir::ir::Module;
use recant_opt::pass::Method;
use recant_opt::pipeline::{optimize, optimize_under};
use std::collections::BTreeMap;

/// The kernels crate's root, compiled as the crate `kernels`.
const KERNELS: &str = concat!(
    env!("CARGO_MANIFEST_DIR"),
    "/../recant-lift-kernels/src/lib.rs"
);

/// The kernels' IR (no debug info), compiled once per test binary.
fn kernels_ir() -> &'static str {
    static IR: recant_meter::Once<String> = recant_meter::Once::new();
    IR.get_or_init(|| lift_ir::compile_crate(KERNELS, "kernels", 0))
}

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

/// The PISA-T steps of `m` from `store` (no halves).
fn pisa_steps(m: &Module, store: &[u32]) -> u64 {
    let c = recant_mir::wf::check(m).expect("well formed");
    let b = recant_backend::compile(&c).expect("compiles");
    let (l, _, _) = profile_pisa::run(&b, m, store, DEFAULT_STEPS, None, &mut ());
    assert!(l.finished());
    l.steps
}

/// One run's row.
struct Row {
    name: String,
    before: u64,
    after: u64,
    plain: u64,
    kept: BTreeMap<&'static str, usize>,
    updates: usize,
    proof: Proof,
}

/// The method's name in the table.
fn method(m: Method) -> &'static str {
    match m {
        Method::Slots => "slots",
        Method::Pmh => "PMH",
        Method::Serial => "step form",
    }
}

/// Measure run `(func, given)` from `files`.
fn row(files: &Files, func: &str, given: &[u32], n: usize) -> Row {
    let (file, ir) = files.of(func);
    let l = recant_lift::lift(ir, func).unwrap_or_else(|e| panic!("{func}: {e}"));
    let args = inputs(given, l.inputs.len());
    let o = opts(&args, FUEL, LIFT_BUDGET);
    let (before, _) = profile(file, Some(func), &o, false).expect(func);
    let (after, _): (Profile, _) = profile(file, Some(func), &o, true).expect(func);
    let proof = after.opt.clone().expect("a verdict");
    let (_, report) = optimize_under(&l.module, &l.contract());
    let mut kept = BTreeMap::new();
    for r in report.regions.iter().filter(|r| r.accepted) {
        let (m, _) = r.best.expect("a kept region has a method");
        *kept.entry(method(m)).or_insert(0) += 1;
    }
    let store = l.store(&args);
    match proof.optimized() {
        true => assert_eq!(after.pisa.get(Class::Uncompute), 0, "{func}: no halves"),
        false => assert_eq!(after.pisa, before.pisa, "{func}: run as lifted"),
    }
    Row {
        name: format!("{func} #{n}"),
        before: before.pisa.steps,
        after: after.pisa.steps,
        plain: pisa_steps(&optimize(&l.module).0, &store),
        kept,
        updates: report.updates.iter().filter(|u| u.accepted).count(),
        proof,
    }
}

/// The table, as markdown.
fn table(rows: &[Row]) -> String {
    let mut o = String::from(
        "| run | PISA-T as lifted | under the contract | ratio | plain --opt (no contract, not run by the CLI) | regions kept (method) | e-graph rewrites kept | lift certificate |\n|---|---|---|---|---|---|---|---|\n",
    );
    for r in rows {
        let kept: Vec<String> = r.kept.iter().map(|(m, n)| format!("{n} {m}")).collect();
        let proof = match &r.proof {
            Proof::Proved { rlimit } => format!("proved (rlimit {rlimit})"),
            Proof::Refused(why) => format!("refused: {}", why.replace('|', "/")),
            p => p.name().to_string(),
        };
        o += &format!(
            "| {} | {} | {} | {:.2}× | {} | {} | {} | {proof} |\n",
            r.name,
            r.before,
            r.after,
            r.before as f64 / r.after as f64,
            r.plain,
            kept.join(", "),
            r.updates,
        );
    }
    o
}

/// Every lifted run of the tiers, before and after `--opt` under the
/// contract, each optimized program through the CLI's own path
/// (`profile_opt::optimized`: proved by the `lift` certificate, or
/// refused and run as lifted). The table is printed; the summary is
/// pinned.
#[test]
#[ignore = "needs Z3 (scripts/smt/setup.sh): every lifted tier run under --lift --opt, each optimized program proved by the lift certificate"]
fn lifted_tier_runs_under_the_contract() {
    let files = Files::new();
    let mut seen: BTreeMap<&str, usize> = BTreeMap::new();
    let mut rows = Vec::new();
    // RECANT_344_RUNS=FROM..TO measures a part (a long run split by hand)
    let part = std::env::var("RECANT_344_RUNS").ok();
    let range = part
        .as_deref()
        .and_then(|p| p.split_once(".."))
        .map(|(a, b)| (a.parse().expect("FROM"), b.parse().expect("TO")));
    let (from, to) = range.unwrap_or((0, RUNS.len()));
    for (k, (func, given)) in RUNS.iter().enumerate() {
        let n = seen.entry(func).or_insert(0);
        if (from..to).contains(&k) {
            rows.push(row(&files, func, given, *n));
        }
        *n += 1;
    }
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
    // icbrt's proof spent 100,008,264 (cold cache), at the attempt rlimit
    // (`recant_smt::solver::ATTEMPT_RLIMIT`, 1e8), and isqrt's is unknown
    // there: a Z3 or encoding change can move either across it. Across it,
    // the CLI refuses the program and runs it as lifted (a lost rewrite,
    // never a wrong run), so these 6 runs are pinned to either verdict,
    // with its count; the summary is pinned over the other 74.
    let near = |r: &Row| {
        ["suite::arith::icbrt #", "suite::arith::isqrt #"]
            .iter()
            .any(|p| r.name.starts_with(p))
    };
    for r in rows.iter().filter(|r| near(r)) {
        match &r.proof {
            Proof::Proved { .. } => assert!(r.after < r.before, "{}", r.name),
            Proof::Refused(_) => assert_eq!(r.after, r.before, "{}", r.name),
            p => panic!("{}: {p:?}", r.name),
        }
    }
    let rest: Vec<&Row> = rows.iter().filter(|r| !near(r)).collect();
    let count = |name: &str| rest.iter().filter(|r| r.proof.name() == name).count();
    // the 14 refused hold a loop lifted in place, which the `lift`
    // certificate cannot state
    assert_eq!(
        (count("proved"), count("unchanged"), count("refused")),
        (41, 19, 14)
    );
    let fall: Vec<&&Row> = rest.iter().filter(|r| r.after < r.before).collect();
    assert_eq!(fall.len(), 39);
    assert!(fall.iter().all(|r| matches!(r.proof, Proof::Proved { .. })));
    let beyond = fall.iter().filter(|r| !r.name.contains("crc32"));
    let tenth = beyond.filter(|r| r.before * 10 >= r.after * 11).count();
    assert_eq!(tenth, 12, "runs past crc32 that fall by 1.1x or more");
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
    assert_eq!(at("kernels::crc32_byte #0"), (1180, 61));
    assert_eq!(at("suite::checksum::crc32c_byte #0"), (818, 61));
    assert_eq!(at("suite::bits::rev #0"), (1710, 333));
    assert_eq!(at("suite::arith::fix16_sadd #0"), (250, 151));
}

/// Without Z3, `profile --lift --opt` runs the optimized program with the
/// sampled check only, and says so: on stderr, and in the label after the
/// function. `crc32_step` takes the step form: 52 PISA-T steps as lifted
/// (26 forward, 25 uncompute, 1 control) and 17 optimized, all forward.
#[test]
fn without_the_solver_lift_opt_is_labelled_not_certified() {
    let ir = Temp::with("kernels.ll", kernels_ir());
    let file = ir.path().to_str().expect("UTF-8 path");
    let base = ["profile", file, "--lift", "kernels::crc32_step", "--store"];
    let lifted = recant_tools(&[&base[..], &["0xffffffff,1"]].concat(), &no_tools());
    assert_eq!(lifted.code, Exit::Ok, "{lifted:?}");
    assert!(
        lifted.out.contains("PISA-T        52        26        25"),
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
