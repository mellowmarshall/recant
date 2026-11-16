//! What the certificate tests share: the real programs (the examples of
//! spec/lang/examples and every function of the lifter's fixture that
//! lifts), the differential suite's table (`suite`), deterministic words,
//! and the solver.

#[path = "../../../recant-lift/tests/support/edit.rs"]
pub mod edit;
#[path = "../../../recant-lift/tests/support/ir.rs"]
pub mod ir;
#[allow(dead_code)] // the lifter's refusals serve recant-lift
#[path = "../../../recant-lift/tests/support/locals_ir.rs"]
pub mod locals_ir;
#[path = "../../../recant-lift/tests/support/low64_ir.rs"]
pub mod low64_ir;
#[path = "../../../recant-lift/tests/support/stores_ir.rs"]
pub mod stores_ir;
#[path = "../../../recant-lift/tests/support/suite.rs"]
pub mod suite;
#[path = "../../../recant-lift/tests/support/suite_vectors.rs"]
pub mod suite_vectors;
#[path = "../../../recant-lift/tests/support/tables_ir.rs"]
pub mod tables_ir;
#[allow(dead_code)] // the lifter's refusals serve recant-lift
#[path = "../../../recant-lift/tests/support/two64_div_ir.rs"]
pub mod two64_div_ir;
#[allow(dead_code)] // the lifter's refusals serve recant-lift
#[path = "../../../recant-lift/tests/support/two64_ir.rs"]
pub mod two64_ir;

use recant_lift::Lifted;
use recant_mir::ir::Module;
use recant_mir::lower::lower;
use recant_mir::wf::Checked;
use recant_smt::cert::{self, Certificate, Claim, Verdict};
use recant_smt::cert_cache::Cache;
use recant_smt::cert_lock::Replay;
use recant_smt::cert_lock_record::Recorder;
use recant_smt::cert_split;
use recant_smt::rmir::Target;
use recant_smt::solver::{self, Answer, Z3};
use recant_syntax::ast::Program;
use recant_syntax::runs::{Run, runs};
use std::path::PathBuf;

/// An example of spec/lang/examples.
pub struct Example {
    /// The file name.
    pub file: String,
    /// The program.
    pub program: Program,
    /// Its R-MIR.
    pub module: Module,
    /// Its run lines.
    pub runs: Vec<Run>,
}

/// Every example, sorted by file name.
pub fn examples() -> Vec<Example> {
    let out = examples_in("");
    assert!(out.len() >= 8, "the examples are there: {}", out.len());
    out
}

/// Every example of spec/lang/examples/memory (memory, park and burn),
/// sorted by file name.
pub fn memory_examples() -> Vec<Example> {
    let out = examples_in("memory");
    assert_eq!(out.len(), MEMORY_EXAMPLES, "the memory examples");
    out
}

/// The examples of the directory `sub` of spec/lang/examples.
fn examples_in(sub: &str) -> Vec<Example> {
    let dir = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../../spec/lang/examples")
        .join(sub);
    let mut out: Vec<Example> = std::fs::read_dir(&dir)
        .expect("spec/lang/examples exists")
        .map(|e| e.expect("entry").path())
        .filter(|p| p.extension().is_some_and(|x| x == "rc"))
        .map(|p| {
            let file = p
                .file_name()
                .expect("a file")
                .to_string_lossy()
                .into_owned();
            let src = std::fs::read_to_string(&p).expect("readable");
            let program = recant_syntax::parse(&src).unwrap_or_else(|d| panic!("{file}: {d:?}"));
            let module = lower(&program).unwrap_or_else(|d| panic!("{file}: {d:?}"));
            let runs = runs(&src).unwrap_or_else(|e| panic!("{file}: {e}"));
            Example {
                file,
                program,
                module,
                runs,
            }
        })
        .collect();
    out.sort_by(|a, b| a.file.cmp(&b.file));
    out
}

/// Every procedure of a checked module as a target, with its name: the
/// table, then `main`.
pub fn targets(c: &Checked) -> Vec<(String, Target)> {
    let m = c.module();
    let mut out: Vec<(String, Target)> = (0..m.procs.len())
        .map(|i| (m.procs[i].name.clone(), Target::Proc(i)))
        .collect();
    out.push((m.main.name.clone(), Target::Main));
    out
}

/// `m` with `target` as its `main`, for the interpreter, which runs `main`.
pub fn as_main(m: &Module, target: Target) -> Module {
    let mut out = m.clone();
    if let Target::Proc(i) = target {
        out.main = m.procs[i].clone();
    }
    out
}

/// The lifter's fourth fixture's source (#360,
/// `crates/recant-lift-kernels/src/arrays.rs`).
const ARRAYS: &str = concat!(
    env!("CARGO_MANIFEST_DIR"),
    "/../recant-lift-kernels/src/arrays.rs"
);

/// Its IR, compiled once per test binary as the crate `arrays`: every
/// test of the binary reads this one copy (two compiles of one crate in
/// one process would share `ir::compile_crate_host`'s temporary directory).
pub fn arrays_ir() -> &'static str {
    static IR: recant_meter::Once<String> = recant_meter::Once::new();
    IR.get_or_init(|| ir::compile_crate_host(ARRAYS, "arrays", 0))
}

/// The lifter's second fixture's source (#156,
/// `crates/recant-lift-kernels/src/gaps.rs`).
const GAPS: &str = concat!(
    env!("CARGO_MANIFEST_DIR"),
    "/../recant-lift-kernels/src/gaps.rs"
);

/// Its IR, compiled once per test binary as the crate `gaps`.
pub fn gaps_ir() -> &'static str {
    static IR: recant_meter::Once<String> = recant_meter::Once::new();
    IR.get_or_init(|| ir::compile_crate_host(GAPS, "gaps", 0))
}

/// Every function of the fixture that lifts: its symbol, LLVM function
/// and lifted program.
pub fn gaps_lifted() -> Vec<(String, recant_smt::llvm_ir::Func, Lifted)> {
    use recant_smt::llvm_ir;
    let ir = gaps_ir();
    let Ok(lift_gated) = recant_lift::gate(ir) else {
        return Vec::new();
    };
    let smt_gated = llvm_ir::gate(ir).unwrap_or_else(|e| panic!("{e}"));
    llvm_ir::defines(ir)
        .into_iter()
        .filter_map(|sym| {
            let l = recant_lift::lift_gated(&lift_gated, &sym).ok()?;
            let f = llvm_ir::read_gated(&smt_gated, &sym).unwrap_or_else(|e| panic!("{sym}: {e}"));
            Some((sym, f, l))
        })
        .collect()
}

/// Every scalar function of the fixture's IR that the lifter lifts, by
/// symbol. A function on arrays (the workloads' `chacha20::rounds`, which
/// the fixture includes) is `arrays.rs`'s, with its data memory.
pub fn lifted() -> Vec<(String, Lifted)> {
    static OUT: recant_meter::Once<Vec<(String, Lifted)>> = recant_meter::Once::new();
    OUT.get_or_init(|| {
        let ir = ir::ir_host();
        let out: Vec<(String, Lifted)> = match recant_lift::gate(ir) {
            Ok(lift_gated) => recant_smt::llvm_ir::defines(ir)
                .into_iter()
                .filter_map(|sym| {
                    recant_lift::lift_gated(&lift_gated, &sym)
                        .ok()
                        .map(|l| (sym, l))
                })
                .filter(|(_, l)| l.memory.is_none())
                .collect(),
            Err(_) => Vec::new(),
        };
        assert!(out.len() >= 10, "the fixture lifts: {}", out.len());
        out
    })
    .clone()
}

/// The Rust path of a fixture symbol (legacy `_ZN...17h<hash>E` or v0
/// `_R...Cs<hash>_...` mangling), for messages.
pub fn demangled(sym: &str) -> String {
    let mut rest = match (sym.strip_prefix("_ZN"), sym.find("Cs")) {
        (Some(r), _) => r,
        (None, Some(at)) if sym.starts_with("_R") => match sym[at..].find('_') {
            Some(u) => &sym[at + u + 1..],
            None => return sym.to_string(),
        },
        _ => return sym.to_string(),
    };
    let mut parts = Vec::new();
    while let Some(n) = rest.find(|c: char| !c.is_ascii_digit()).filter(|n| *n > 0) {
        let len: usize = rest[..n].parse().unwrap_or(0);
        let Some(part) = rest.get(n..n + len) else {
            break;
        };
        if part.starts_with('h') && part.len() == 17 {
            break;
        }
        parts.push(part);
        rest = &rest[n + len..];
    }
    match parts.is_empty() {
        true => sym.to_string(),
        false => parts.join("::"),
    }
}

/// The solver; a clear failure when it is not installed.
pub fn z3() -> Z3 {
    Z3::from_env().unwrap_or_else(|e| panic!("{e}"))
}

/// The solver handle of the suite test `test`, which reads IR of
/// `target`: [`z3`], recording its queries and certificates when the
/// lock tool's record run sets `RECANT_CERT_LOCK` (`record:DIR`, or
/// `fresh:DIR` for its verify run; recant_smt::cert_lock_record).
pub fn solver(test: &str, target: &str) -> Z3 {
    let z3 = z3();
    let Ok(v) = std::env::var("RECANT_CERT_LOCK") else {
        return z3;
    };
    let fresh = match v.split_once(':') {
        Some(("record", _)) => false,
        Some(("fresh", _)) => true,
        _ => panic!("RECANT_CERT_LOCK={v}: not record:DIR or fresh:DIR"),
    };
    let dir = std::path::Path::new(v.split_once(':').map_or("", |(_, d)| d));
    let rec = Recorder::new(dir, test, target, fresh).unwrap_or_else(|e| panic!("{e}"));
    z3.recording(std::sync::Arc::new(rec))
}

/// The committed certificates lock (`certs.lock`): its text.
fn lock_text() -> &'static str {
    static TEXT: recant_meter::Once<String> = recant_meter::Once::new();
    TEXT.get_or_init(|| {
        let path = concat!(env!("CARGO_MANIFEST_DIR"), "/../../certs.lock");
        std::fs::read_to_string(path).unwrap_or_else(|e| panic!("{path}: {e}"))
    })
}

/// A recorded test's body (#564): the name its rows carry in the lock
/// (recant_smt::cert_lock::RECORDED), the target of the IR it reads, and
/// the body, which takes a solver handle.
pub type Body = (&'static str, &'static str, fn(&Z3));

/// The full log of the reproduction of the test binary `binary`: a file
/// under the target directory (`CARGO_TARGET_TMPDIR`), kept after the run.
pub fn reproduction_log(binary: &str) -> PathBuf {
    PathBuf::from(env!("CARGO_TARGET_TMPDIR")).join(format!("certs-lock-{binary}.log"))
}

/// The reproduction of the lock's rows of the test binary `binary` (#564),
/// with no solver: every body of `bodies` runs on a thread of its own with
/// a replay of `certs.lock` that records (`Z3::replay_recording`) to a
/// directory of this run, so the suites' own assertions are checked on
/// the recorded answers; then the rows they recorded must be the lock's
/// rows of those tests, byte for byte (recant_smt::cert_lock_compare). A
/// failing body is named; a refusal is at most 10 lines and names its
/// full log ([`reproduction_log`]) and the writer's command.
pub fn reproduce(binary: &str, bodies: &[Body]) {
    use recant_smt::cert_lock_compare::of_tests_differences;
    let names: Vec<&str> = bodies.iter().map(|(n, _, _)| *n).collect();
    let listed: Vec<&str> = recant_smt::cert_lock::RECORDED
        .iter()
        .filter(|(b, _)| *b == binary)
        .map(|(_, t)| *t)
        .collect();
    assert_eq!(
        names, listed,
        "the bodies of {binary} are cert_lock::RECORDED's"
    );
    let replay = std::sync::Arc::new(Replay::of(lock_text()).unwrap_or_else(|e| panic!("{e}")));
    let dir =
        std::env::temp_dir().join(format!("recant-lock-rows-{binary}-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap_or_else(|e| panic!("{}: {e}", dir.display()));
    let failed: Vec<String> = std::thread::scope(|s| {
        let runs: Vec<_> = bodies
            .iter()
            .map(|(name, target, body)| {
                let rec =
                    Recorder::new(&dir, name, target, false).unwrap_or_else(|e| panic!("{e}"));
                let z3 = Z3::replay_recording(replay.clone(), std::sync::Arc::new(rec));
                let run = recant_meter::carry(move || body(&z3));
                let t = std::thread::Builder::new().name(name.to_string());
                (*name, t.spawn_scoped(s, run).expect("a thread"))
            })
            .collect();
        runs.into_iter()
            .filter_map(|(name, h)| {
                let e = h.join().err()?;
                let why = e
                    .downcast_ref::<String>()
                    .cloned()
                    .or_else(|| e.downcast_ref::<&str>().map(|s| s.to_string()))
                    .unwrap_or_default();
                Some(format!("{name}: {}", why.replace('\n', " ")))
            })
            .collect()
    });
    let now = recant_smt::cert_lock_record::merge(&dir);
    std::fs::remove_dir_all(&dir).ok();
    let log = reproduction_log(binary);
    fn refuse(log: &std::path::Path, head: String, rows: &[String]) -> ! {
        recant_smt::cert_lock_compare::write_log(log, &head, rows)
            .unwrap_or_else(|e| panic!("{e}"));
        let fix = format!(
            "write the lock again with Z3: {}",
            recant_smt::cert_lock::WRITE
        );
        panic!(
            "{}",
            recant_smt::cert_lock_compare::refusal(&head, rows, log, &fix)
        )
    }
    if !failed.is_empty() {
        refuse(
            &log,
            format!("{binary}: a recorded body fails on the answers of certs.lock"),
            &failed,
        );
    }
    let now = now.unwrap_or_else(|e| panic!("{binary}: the recorded rows: {e}"));
    let kept = recant_smt::cert_lock::parse(lock_text()).unwrap_or_else(|e| panic!("{e}"));
    let diff = of_tests_differences(&kept, &now, &names);
    if !diff.is_empty() {
        refuse(
            &log,
            format!("{binary}: certs.lock is not what its recorded bodies record now"),
            &diff,
        );
    }
    println!(
        "{binary}: the rows of {} recorded tests are certs.lock's, byte for byte",
        names.len()
    );
}

/// The whole output of `query` (its answers and the values it prints) at
/// the long limit [`solver::LONG_RLIMIT`], through the standard cache
/// (`recant_smt::cert_cache`, #223): a kept output is the run's output.
pub fn solved(query: &str) -> Result<Answer, String> {
    Cache::standard().output(&z3(), query, solver::LONG_RLIMIT)
}

/// The claims that keep the long limit [`solver::LONG_RLIMIT`] in place
/// of the fail-fast [`solver::ATTEMPT_RLIMIT`] (#160): each one proves, but
/// in neither form within the short limit, so that limit alone would make
/// it undecided, a weaker claim. One entry is there for headroom instead:
/// `arrays::huffman::count_lengths`'s `lift` proves within the short limit
/// (rlimit 87,200,751 from an empty cache), but at 87 % of it, so a small
/// change of its query could pass the limit (#403 looks for a cheaper
/// encoding). By certificate name and claim, with why. With the
/// cache warm they cost nothing.
pub const LONG: &[(&str, Claim, &str)] = &[
    (
        "lifted kernels::ops_signed",
        Claim::LiftSim,
        "its abstract form proves in about 23 s, its exact form in 31 to 42 s",
    ),
    (
        "suite suite::arith::isqrt",
        Claim::BackendSim,
        "its abstract form proves in about 56 s (its whole-run backend claim is undecided even at the long limit)",
    ),
    (
        "suite suite::checksum::crc32c_word",
        Claim::BackendSim,
        "eight unrolled CRC rounds by bits: about 41 s",
    ),
];

/// The claims proved by their parts (`cert_split::prove_by_cases_in`,
/// #500): the same claim, each conjunct under its antecedents checked
/// alone; an `invert` claim's parts also each by the cases of its first
/// branches (`cert::invert_cases`, `proofs::invert_certificates_on_the_real_programs`).
/// Each one is undecided as one query at the attempt limit, and every
/// part proves within it. By certificate name and claim, with why
/// (measured cold, #500).
pub const BY_PARTS: &[(&str, Claim, &str)] = &[
    (
        "kernels::quant::saturating_rounding_doubling_high_mul",
        Claim::Lift,
        "the two-word product (#496): as one query its abstract form proves only at rlimit 143,711,709 and its exact form is undecided at 1,000,000,000; each of its 57 parts proves in its exact form (the most 65,471)",
    ),
    (
        "kernels::refused_wide",
        Claim::Lift,
        "the same function inlined (#496): as above",
    ),
    (
        "lifted kernels::quant::saturating_rounding_doubling_high_mul",
        Claim::Invert,
        "the two-word product (#496): undecided as one query (also after 20 min at the long limit) and by its 110 parts (8 undecided in both forms); each of its 440 parts in the 4 cases of the two first branches proves in its exact form (the most 18,922,040)",
    ),
    (
        "lifted kernels::refused_wide",
        Claim::Invert,
        "the same function inlined (#496): as above",
    ),
];

/// The claims whose exact form is tried first ([`cert::First::Exact`],
/// #196): each has products, and its abstract form costs far more than
/// its exact one. By certificate name and claim, with why.
pub const EXACT_FIRST: &[(&str, Claim, &str)] = &[
    (
        "suite suite::arith::isqrt",
        Claim::BackendBack,
        "its exact form proves in 0.04 s (rlimit 35,982), its abstract form in about 119 s at the long limit",
    ),
    (
        "kernels::quant::saturating_rounding_doubling_high_mul",
        Claim::LiftSim,
        "the two-word product (#496) as one query: its exact form proves in 0.14 s (rlimit 930,158), its abstract form spends the attempt limit (17 s)",
    ),
    (
        "kernels::refused_wide",
        Claim::LiftSim,
        "the same function inlined (#496): as above",
    ),
];

/// The suite's claims whose simulation form is tried before their
/// whole-run form (#220): the whole-run form is undecided at the rlimit,
/// and the simulation form proves. Either form, proved, proves the claim,
/// and the whole-run form is still tried where the simulation form is
/// not proved, so only the order, so the cost, changes. By the whole-run
/// certificate's name and claim, with why (measured cold, #220).
pub const SIM_FIRST: &[(&str, Claim, &str)] = &[
    (
        "suite suite::bits::nlz",
        Claim::BackendBack,
        "its whole-run form is undecided (sat, unknown) after 33.7 s; its simulation form proves in 0.36 s (rlimit 987)",
    ),
    (
        "suite suite::bits::ilog2",
        Claim::BackendBack,
        "its whole-run form is undecided (sat, unknown) after 36.1 s; its simulation form proves in 0.13 s (rlimit 1,011)",
    ),
    (
        "suite suite::arith::fix16_mul",
        Claim::BackendBack,
        "its whole-run form is undecided (sat, unknown) after 102 s since its straight-line updates are in place (#258; 0.94 s before); its simulation form proves in 0.04 s (rlimit 2,099)",
    ),
    (
        "suite suite::bits::ntz",
        Claim::BackendBack,
        "its whole-run form is undecided (sat, unknown) after 29.1 s since its straight-line updates are in place (#258; 12.3 s before); its simulation form proves in 0.04 s (rlimit 1,055)",
    ),
];

/// The name a table lists `c` by: a bound lemma's by its function's Rust
/// path.
fn listed_as(c: &Certificate) -> String {
    match c.name.strip_prefix("lift-bound ") {
        Some(sym) => format!("lift-bound {}", demangled(sym)),
        None => c.name.clone(),
    }
}

/// Decide `c` as [`cert::prove`] does, but with the long limit when it or
/// one of its lemmas is in [`LONG`], its exact form first when it is in
/// [`EXACT_FIRST`], and by its parts when it is in [`BY_PARTS`].
pub fn prove(z3: &Z3, c: &Certificate) -> Result<Verdict, String> {
    prove_cases(z3, c, &[])
}

/// [`prove`], a claim in [`BY_PARTS`] by its parts, each by the cases of
/// `terms`.
pub fn prove_cases(z3: &Z3, c: &Certificate, terms: &[String]) -> Result<Verdict, String> {
    let is = |c: &Certificate, t: &[(&str, Claim, &str)]| {
        t.iter()
            .any(|(n, k, _)| *n == listed_as(c) && *k == c.claim)
    };
    let listed = |t: &[(&str, Claim, &str)]| is(c, t);
    let secs = if listed(LONG) || c.lemmas.iter().any(|l| is(l, LONG)) {
        solver::LONG_RLIMIT
    } else {
        solver::ATTEMPT_RLIMIT
    };
    if listed(BY_PARTS) {
        let by = cert_split::prove_by_cases_in(z3, &Cache::standard(), c, terms, secs);
        return by.map(|(v, _)| v);
    }
    let first = match listed(EXACT_FIRST) {
        true => cert::First::Exact,
        false => cert::First::Abstract,
    };
    cert::prove_first(z3, &Cache::standard(), c, secs, first)
}

/// `n` deterministic words (splitmix64 from `seed`) after edge words.
pub fn words(n: usize, seed: u64) -> Vec<u32> {
    let mut out = vec![0, 1, 0x7fff_ffff, 0x8000_0000, 0xffff_ffff, 0xdead_beef];
    let mut s = seed;
    while out.len() < n {
        s = s.wrapping_add(0x9e37_79b9_7f4a_7c15);
        let mut z = s;
        z = (z ^ (z >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
        out.push((z ^ (z >> 31)) as u32);
    }
    out
}

/// A program slice 1's R-MIR encoder takes, compiled by the backend: an
/// example procedure as `main`, or a lifted function.
#[derive(Clone)]
pub struct Built {
    /// What it is.
    pub name: String,
    /// The R-MIR module (the procedure as `main`).
    pub module: Module,
    /// The backend's program.
    pub compiled: recant_backend::Compiled,
    /// Start stores: the run lines' (for an example's `main`), then
    /// deterministic words.
    pub starts: Vec<Vec<u32>>,
}

/// Does slice 1's encoder take `main` of `c` (no loop, no recursion)?
pub fn encodes(c: &Checked) -> bool {
    let mut s = recant_smt::smtlib::Script::new();
    let x: Vec<String> = (0..c.module().vars.len())
        .map(|i| s.declare(&format!("x{i}"), recant_smt::smtlib::Sort::Bv(32)))
        .collect();
    recant_smt::rmir::encode(&mut s, c, Target::Main, recant_mir::ir::Dir::Forward, &x).is_ok()
}

/// The hard step limit of every emulator run.
pub const LIMIT: u64 = 2_000_000;

/// Every procedure of the examples (the table, then `main`) that the
/// backend compiles, as `main`, loops and recursion included; with the run
/// lines' starts (for `main`) and deterministic words.
pub fn compiled_examples() -> Vec<Built> {
    static OUT: recant_meter::Once<Vec<Built>> = recant_meter::Once::new();
    OUT.get_or_init(|| {
        let mut out = Vec::new();
        for ex in examples() {
            let c = recant_mir::wf::check(&ex.module).expect("checked");
            let n = ex.module.vars.len();
            for (name, target) in targets(&c) {
                let module = as_main(&ex.module, target);
                let Ok(compiled) =
                    recant_backend::compile(&recant_mir::wf::check(&module).expect("checked"))
                else {
                    continue;
                };
                let mut starts: Vec<Vec<u32>> = match target {
                    Target::Main => ex.runs.iter().map(|r| r.start.clone()).collect(),
                    Target::Proc(_) => Vec::new(),
                };
                starts.extend(
                    words(8 * n + 1, 23)
                        .chunks_exact(n)
                        .take(8)
                        .map(<[u32]>::to_vec),
                );
                out.push(Built {
                    name: format!("{} {name}", ex.file),
                    module: module.clone(),
                    compiled,
                    starts,
                });
            }
        }
        out
    })
    .clone()
}

/// Every procedure of the examples (the tables and `main`s).
pub const EXAMPLE_PROCEDURES: usize = 28;
/// Of those, the ones with a loop or a recursive call (in them or in a
/// callee), which slice 1's encoder refuses: `called_loop.rc` (`count`,
/// `main`), `fibonacci.rc` (`fib`, `main`), `rec_in_loop.rc` (`r`,
/// `main`), `loop_stops.rc`, `nested_loops.rc` and `sum_loop.rc` `main`.
pub const EXAMPLE_LOOPS: usize = 9;
/// The run lines of the examples (`// run:`), with their stated results.
pub const RUN_LINES: usize = 29;
/// The examples of spec/lang/examples/memory.
pub const MEMORY_EXAMPLES: usize = 9;
/// Their procedures (the tables and `main`s): `call_memory.rc` and
/// `call_park.rc` have a `p` each.
pub const MEMORY_PROCEDURES: usize = 11;
/// Their run lines.
pub const MEMORY_RUN_LINES: usize = 15;
/// Every function of the fixture that lifts (since #263 the whole quarter
/// round `qr` and the workloads' `chacha20::quarter_round` itself, both
/// returning four words through a return slot, are among them; since #496
/// `quant::saturating_rounding_doubling_high_mul` and `refused_wide`, which
/// inlines it, as two-word `i64` values; since #500 the fixture's copy of
/// `q16::wrap_angle`, the 64-bit division by a constant of #498).
pub const LIFTED_FUNCTIONS: usize = 28;
/// Of those, the ones with a loop: `qr_rounds_a`, `ops_loop`, `ops_loops`,
/// `ops_join_loop`.
pub const LIFTED_LOOPS: usize = 4;

/// The lifted functions the backend compiles with the spilled layout:
/// `crc32_byte`, `crc32::update_byte`, `ops_signed`, `ops_funnel`,
/// `ops_narrow`, `ops_unsigned` (refused before #141), `ops_inplace`, and
/// the loop kernel `ops_loops` (`qr_rounds_a` and `ops_join_loop` fit the
/// registers since their straight-line updates are in place, #258); since
/// #496 the two copies of `quant::saturating_rounding_doubling_high_mul`
/// (51 ancillas); since #500 `q16::wrap_angle` (533 ancillas).
pub const SPILLED_LIFTED: usize = 11;

/// Every function of the fixture that lifts, compiled by the backend
/// (loops included), with deterministic start words, then two starts of
/// small words (so a loop counted by an input runs a few times).
pub fn compiled_lifted() -> Vec<Built> {
    static OUT: recant_meter::Once<Vec<Built>> = recant_meter::Once::new();
    OUT.get_or_init(|| {
        lifted()
            .into_iter()
            .map(|(sym, l)| {
                let name = format!("lifted {}", demangled(&sym));
                let c = l.checked().unwrap_or_else(|e| panic!("{name}: {e:?}"));
                let compiled =
                    recant_backend::compile(&c).unwrap_or_else(|e| panic!("{name}: {e}"));
                let n = l.inputs.len() as u32;
                let mut starts = lifted_starts(&l);
                starts.push(l.store(&vec![1; n as usize]));
                starts.push(l.store(&(2..n + 2).collect::<Vec<u32>>()));
                Built {
                    starts,
                    name,
                    module: l.module.clone(),
                    compiled,
                }
            })
            .collect()
    })
    .clone()
}

/// Deterministic start stores of a lifted function.
fn lifted_starts(l: &Lifted) -> Vec<Vec<u32>> {
    let n = l.inputs.len();
    words(8 * n + 1, 13)
        .chunks_exact(n)
        .take(8)
        .map(|a| l.store(a))
        .collect()
}

/// Every program slice 1's encoder takes, compiled: every procedure of the
/// examples (the table, then `main`) and every lifted function; and the
/// ones the backend refuses, with its error.
/// Compiled programs and those the backend refuses.
pub type BuiltSet = (Vec<Built>, Vec<(String, recant_backend::Error)>);

pub fn built() -> BuiltSet {
    static OUT: recant_meter::Once<BuiltSet> = recant_meter::Once::new();
    OUT.get_or_init(|| {
        let (mut out, mut refused) = (Vec::new(), Vec::new());
        let mut add = |name: String, module: Module, starts: Vec<Vec<u32>>| {
            let c = recant_mir::wf::check(&module).expect("checked");
            if !encodes(&c) {
                return;
            }
            match recant_backend::compile(&c) {
                Ok(compiled) => out.push(Built {
                    name,
                    module: module.clone(),
                    compiled,
                    starts,
                }),
                Err(e) => refused.push((name, e)),
            }
        };
        for ex in examples() {
            let c = recant_mir::wf::check(&ex.module).expect("checked");
            let n = ex.module.vars.len();
            for (name, target) in targets(&c) {
                let mut starts: Vec<Vec<u32>> = match target {
                    Target::Main => ex.runs.iter().map(|r| r.start.clone()).collect(),
                    Target::Proc(_) => Vec::new(),
                };
                starts.extend(
                    words(8 * n + 1, 5)
                        .chunks_exact(n)
                        .take(8)
                        .map(<[u32]>::to_vec),
                );
                add(
                    format!("{} {name}", ex.file),
                    as_main(&ex.module, target),
                    starts,
                );
            }
        }
        for (sym, l) in lifted() {
            let starts = lifted_starts(&l);
            add(
                format!("lifted {}", demangled(&sym)),
                l.module.clone(),
                starts,
            );
        }
        (out, refused)
    })
    .clone()
}

/// A real program for the linear-region pass (`recant-opt`): an example's
/// module (its `main` and table), or a lifted function; with start
/// stores (the run lines', then deterministic words, then for a lifted
/// function two of small words, so a loop counted by an input runs).
#[derive(Clone)]
pub struct Real {
    /// What it is.
    pub name: String,
    /// The module.
    pub module: Module,
    /// The start stores.
    pub starts: Vec<Vec<u32>>,
}

/// Every real program: the examples, then the lifted functions.
pub fn real_programs() -> Vec<Real> {
    static OUT: recant_meter::Once<Vec<Real>> = recant_meter::Once::new();
    OUT.get_or_init(|| {
        let mut out = Vec::new();
        for ex in examples() {
            let n = ex.module.vars.len();
            let mut starts: Vec<Vec<u32>> = ex.runs.iter().map(|r| r.start.clone()).collect();
            starts.extend(
                words(8 * n + 1, 31)
                    .chunks_exact(n)
                    .take(8)
                    .map(<[u32]>::to_vec),
            );
            out.push(Real {
                name: ex.file,
                module: ex.module,
                starts,
            });
        }
        for (sym, l) in lifted() {
            let n = l.inputs.len() as u32;
            let mut starts = lifted_starts(&l);
            starts.push(l.store(&vec![1; n as usize]));
            starts.push(l.store(&(2..n + 2).collect::<Vec<u32>>()));
            out.push(Real {
                name: format!("lifted {}", demangled(&sym)),
                module: l.module.clone(),
                starts,
            });
        }
        out
    })
    .clone()
}

/// The linear regions the pass finds in the real programs.
pub const LINEAR_REGIONS: usize = 849;
/// The candidate rewrites it makes of them (by slots, and PMH for the
/// word-aligned ones).
pub const CANDIDATES: usize = 1071;
/// The rewrites it keeps (the module's cost drops).
pub const KEPT: usize = 219;
/// The real programs it changes.
pub const CHANGED_PROGRAMS: usize = 18;

/// The rewrite rules of the e-graph (`recant_opt::rules`).
pub const RULES: usize = 84;
/// Their side conditions, each with a near miss.
pub const CONDITIONS: usize = 13;
/// The update operands of the real programs that the e-graph pass
/// saturates (every update whose operand is not a value alone).
pub const OPERANDS: usize = 2025;
/// The well-formed candidates it makes of them.
pub const EGRAPH_CANDIDATES: usize = 377;
/// The rewrites it keeps (the module's cost drops).
pub const EGRAPH_KEPT: usize = 377;
/// The real programs it changes.
pub const EGRAPH_CHANGED: usize = 15;
/// How often saturation stops on the real programs' operands: saturated,
/// at `MAX_ITERS`, at `MAX_NODES`, at `MAX_MATCHES`.
pub const STOPS: [usize; 4] = [2009, 12, 0, 4];
/// The real programs both passes of `--opt` change.
pub const PIPELINE_CHANGED: usize = 23;
/// Summed over the real programs: R-MIR word operations before and after
/// the e-graph pass, then PISA-T instructions before and after.
pub const EGRAPH_COUNTS: [usize; 4] = [2769, 2760, 47_711, 46_174];
/// Summed over the real programs after both passes: R-MIR word
/// operations, PISA-T instructions.
pub const PIPELINE_COUNTS: [usize; 2] = [2720, 46_115];

/// An accepted algorithm: its row, its LLVM function, lifted, compiled.
pub struct Accepted {
    /// Its row of the table.
    pub algo: &'static suite::Algo,
    /// Its LLVM function.
    pub func: recant_smt::llvm_ir::Func,
    /// Lifted.
    pub lifted: Lifted,
    /// Compiled.
    pub compiled: recant_backend::Compiled,
}

/// Every algorithm the table says lifts, found by its symbol in the
/// suite's IR: built once per test binary, shared by the tests that read
/// it (#194).
pub fn accepted() -> &'static [Accepted] {
    static ALL: recant_meter::Once<Vec<Accepted>> = recant_meter::Once::new();
    ALL.get_or_init(build_accepted)
}

/// [`accepted`], built.
fn build_accepted() -> Vec<Accepted> {
    let ir = suite::ir();
    let lift_gated = recant_lift::gate(ir).unwrap_or_else(|(l, e)| panic!("{l}: {e}"));
    let smt_gated = recant_smt::llvm_ir::gate(ir).unwrap_or_else(|e| panic!("{e}"));
    use suite::{Expect, algos};
    let out: Vec<Accepted> = recant_smt::llvm_ir::defines(ir)
        .into_iter()
        .filter_map(|sym| {
            let a = algos().iter().find(|a| a.path == demangled(&sym))?;
            (a.expect == Expect::Lifts).then_some((sym, a))
        })
        .map(|(sym, a)| {
            let lifted =
                recant_lift::lift_gated(&lift_gated, &sym).unwrap_or_else(|e| panic!("{e}"));
            let c = lifted.checked().expect("checked");
            Accepted {
                algo: a,
                func: recant_smt::llvm_ir::read_gated(&smt_gated, &sym)
                    .unwrap_or_else(|e| panic!("{}: {e}", a.path)),
                compiled: recant_backend::compile(&c).unwrap_or_else(|e| panic!("{e}")),
                lifted,
            }
        })
        .collect();
    let lifts = algos().iter().filter(|a| a.expect == Expect::Lifts).count();
    assert_eq!(out.len(), lifts, "every accepted algorithm, once");
    out
}
