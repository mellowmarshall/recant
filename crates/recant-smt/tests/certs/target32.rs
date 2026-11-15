//! The second target (#511) on the trusted side: the checker reads the
//! fixture crates' RV32IM IR (`recant-lift-kernels/ir32`, committed) by its
//! own rules (`llvm_target`, written apart from the lifter's `target`),
//! takes the same functions as the lifter's reading, and refuses each
//! near miss of the target lines and of the production alternatives
//! RV32IM added by name (`tests/support/target32_ir.rs`). No solver.

#[path = "../../../recant-lift/tests/support/target32_ir.rs"]
pub(super) mod target32_ir;

use crate::grammar::grammar_ir::{self, NearMiss};
use crate::grammar::symbol;
use crate::support::{edit, ir};
use recant_smt::cert::{Certificate, Claim, Outcome};
use recant_smt::cert_lift::{self, Io};
use recant_smt::llvm_ir;
use recant_smt::{lift_mem, lift_struct, sim_lift};
use target32_ir::{KERNELS32, OTHERS32, near_misses32, near_misses64};

/// The near misses on RV32IM's IR and on the host's: each refused by the
/// checker by name; the functions as rustc wrote them read.
#[test]
fn near_misses_of_the_second_target_are_refused_by_the_checker() {
    let host = ir::ir_host();
    let ats = [
        target32_ir::BYTE,
        target32_ir::STATE,
        target32_ir::POT,
        target32_ir::LOAD,
    ];
    for (ir, at) in ats.iter().flat_map(|at| [(KERNELS32, *at), (host, *at)]) {
        assert!(
            llvm_ir::read(ir, &symbol(ir, at)).is_ok(),
            "{at} as rustc wrote it"
        );
    }
    let misses: Vec<(&str, NearMiss)> = near_misses32()
        .into_iter()
        .map(|nm| (KERNELS32, nm))
        .chain(near_misses64(host).into_iter().map(|nm| (host, nm)))
        .collect();
    assert_eq!(misses.len(), 19);
    for (ir, nm) in misses {
        match llvm_ir::read(&nm.ir, &symbol(ir, nm.at)) {
            Ok(_) => panic!("{}: read", nm.what),
            Err(e) => assert!(e.contains(nm.want), "{}: {e}", nm.what),
        }
    }
}

/// The slices of `sym` the lifter's reading names, each at capacity 8,
/// and whether that reading takes it.
fn lifter_reads(ir: &str, sym: &str) -> (Vec<String>, bool) {
    let mut slices: Vec<String> = Vec::new();
    loop {
        let caps: Vec<(&str, u32)> = slices.iter().map(|s| (s.as_str(), 8)).collect();
        let e = match recant_lift::parse::function_with(ir, sym, &caps) {
            Ok(_) => return (slices, true),
            Err(e) => e.to_string(),
        };
        let named = e
            .split("a slice parameter `%")
            .nth(1)
            .and_then(|r| r.split_once("` of run-time length"))
            .map(|(n, _)| n.to_string());
        match named {
            Some(n) if !slices.contains(&n) => slices.push(n),
            _ => return (slices, false),
        }
    }
}

/// Both readers take the same functions of the RV32IM fixture, each read
/// in a module of its own (each slice at capacity 8): 118 of the 162; the
/// checker alone reads
/// `refused_load`, as on the host (its run-time index the lifter does not
/// bound, which the checker leaves to the certificates).
#[test]
fn both_readers_take_the_same_rv32im_functions() {
    let (mut both, mut checker_only) = (0, Vec::new());
    for (_, module) in std::iter::once(("kernels", KERNELS32)).chain(OTHERS32) {
        for (sym, ir) in target32_ir::small_modules(module) {
            let (slices, lifter) = lifter_reads(&ir, &sym);
            let caps: Vec<(&str, u32)> = slices.iter().map(|s| (s.as_str(), 8)).collect();
            let checker = llvm_ir::read_with(&ir, &sym, &caps).is_ok();
            match (lifter, checker) {
                (true, true) => both += 1,
                (false, true) => checker_only.push(crate::support::demangled(&sym)),
                (true, false) => panic!("{sym}: the lifter's reading only"),
                (false, false) => {}
            }
        }
    }
    assert_eq!(
        (both, checker_only),
        (118, vec!["kernels::refused_load".to_string()])
    );
}

/// #477's pointer-iterator form on RV32IM (#536): the checker reads the
/// suite's `adler32::update` and `adler32::checksum` with its offsets as
/// 32-bit words (the pointer `phi`, the `getelementptr` sums, the pointer
/// comparison's operands and the load's index), and the structural
/// certificate builds against the lifter's lift (no solver).
#[test]
fn the_rv32im_pointer_form_reads_32_bit_offsets() {
    use llvm_ir::Kind;
    let suite = OTHERS32[0].1;
    let caps = [("data.0", 8)];
    for at in [target32_ir::UPDATE, target32_ir::CHECKSUM] {
        let sym = symbol(suite, at);
        let f = llvm_ir::read_with(suite, &sym, &caps).unwrap_or_else(|e| panic!("{at}: {e}"));
        let mut seen = (0, 0, 0, 0);
        for b in &f.blocks {
            for p in b.phis.iter().filter(|p| p.name.starts_with("iter.")) {
                assert_eq!(p.width, 32, "{at}: `%{}`", p.name);
                seen.0 += 1;
            }
            for i in &b.insts {
                // the pointers `getelementptr` makes: `%spec.select*`, `%_6.i*`
                let pointer = |n: &str| n.starts_with("spec.") || n.starts_with("_6.i");
                match &i.kind {
                    Kind::Bin { op, .. }
                        if op == "add" && i.name.as_deref().is_some_and(pointer) =>
                    {
                        assert_eq!(i.width, 32, "{at}: {i:?}");
                        seen.1 += 1;
                    }
                    Kind::Icmp {
                        w,
                        a: llvm_ir::Arg::Local(n),
                        ..
                    } if pointer(n) => {
                        assert_eq!(*w, 32, "{at}: {i:?}");
                        seen.2 += 1;
                    }
                    Kind::Load { from, .. } => {
                        assert_eq!(*from, 32, "{at}: {i:?}");
                        seen.3 += 1;
                    }
                    _ => {}
                }
            }
        }
        assert_eq!(seen, (1, 2, 1, 1), "{at}");
        let l = recant_lift::lift_with(suite, &sym, &caps).expect("the lift");
        lift_struct::check(&f, &l).unwrap_or_else(|e| panic!("{at}: lift-struct: {e}"));
    }
}

/// The near misses of #477's form on RV32IM (#536), shared with the
/// lifter's test: each refused by the checker by name, with `%data.0`
/// placed; the function as rustc wrote it reads.
#[test]
fn near_misses_of_the_32_bit_pointer_form_are_refused_by_the_checker() {
    let suite = OTHERS32[0].1;
    let caps = [("data.0", 8)];
    let sym = symbol(suite, target32_ir::UPDATE);
    assert!(
        llvm_ir::read_with(suite, &sym, &caps).is_ok(),
        "as rustc wrote it"
    );
    let misses = target32_ir::near_misses_ptr32();
    assert_eq!(misses.len(), 3);
    for nm in misses {
        match llvm_ir::read_with(&nm.ir, &sym, &caps) {
            Ok(_) => panic!("{}: read", nm.what),
            Err(e) => assert!(e.contains(nm.want), "{}: {e}", nm.what),
        }
    }
}

/// The certificates the host's solver suite builds for a lifted function:
/// `lift-struct` with its rule lemmas, `lift-sim` when it has no loop (a
/// loop's is the audit's, `backend_audit`), `lift-mem` for a program with
/// the data memory, and the whole-run `lift` where it builds (no loop);
/// each that does not build, by why.
fn certificates(
    f: &llvm_ir::Func,
    l: &recant_lift::Lifted,
    what: &str,
) -> Vec<Result<Certificate, String>> {
    let c = l.checked().expect("checked");
    let mut v = vec![lift_struct::certificate(f, l, what)];
    // `lift-sim` of a function with a loop is the audit's, not the solver
    // suite's (#180: the structural check proves its lift), as on the host
    if l.headers.is_empty() && l.unrolled.is_empty() {
        v.push(sim_lift::lift(f, l, what).map_err(|e| format!("lift-sim: {e}")));
    }
    if l.memory.is_some() {
        v.push(lift_mem::wrapper(f, l, what).map_err(|e| format!("lift-mem: {e}")));
    }
    v.push(cert_lift::lift(f, &c, &Io::of(l), what).map_err(|e| format!("lift: {e}")));
    v
}

/// The RV32IM claims built but not run (as `support`'s undecided lists):
/// each undecided at the attempt limit, by name and claim, with why.
const UNDECIDED32: &[(&str, Claim, &str)] = &[
    (
        "kernels::ops_signed",
        Claim::Lift,
        "the whole-run form is undecided at rlimit 100,000,000 (sat, unknown); its lift-sim proves",
    ),
    (
        "suite::arith::icbrt",
        Claim::LiftSim,
        "undecided at rlimit 100,008,459 (24 min); its lift-struct and whole-run lift prove",
    ),
    (
        "suite::arith::isqrt",
        Claim::LiftSim,
        "undecided at rlimit 100,018,879; its lift-struct proves",
    ),
    (
        "suite::arith::isqrt",
        Claim::Lift,
        "the whole-run form is undecided at rlimit 100,000,000 (sat, unknown)",
    ),
    (
        "gaps::ops_divide",
        Claim::LiftSim,
        "undecided at rlimit 100,075,446; its lift-struct proves (RV32IM's program is not the host's)",
    ),
    (
        "gaps::ops_divide",
        Claim::Lift,
        "the whole-run form is undecided at rlimit 100,042,152 (sat, unknown)",
    ),
];

/// The fixture's deliberate near miss, as on the host (`gaps.rs`
/// `WRONG`): `gaps::wrong_bound` states its unrolling bound wrong, so its
/// structural certificate's bound lemma is refuted (at `(0, 63)` on
/// RV32IM); any other outcome fails the test.
const WRONG: (&str, Claim) = ("gaps::wrong_bound", Claim::LiftStruct);

/// The name a certificate of `what` takes so that the host's long,
/// exact-first and by-parts lists (`support`) apply to its claim: `what`
/// when a list holds it, else `lifted what` when a list holds that.
fn listed_name(what: &str, claim: Claim) -> String {
    use crate::support::{BY_PARTS, EXACT_FIRST, LONG};
    let held = |n: &str| {
        [LONG, EXACT_FIRST, BY_PARTS]
            .iter()
            .any(|t| t.iter().any(|(m, k, _)| *m == n && *k == claim))
    };
    let lifted = format!("lifted {what}");
    match (held(what), held(&lifted)) {
        (false, true) => lifted,
        _ => what.to_string(),
    }
}

/// Every function the RV32IM fixture lifts (each slice at capacity 8),
/// with each certificate the host's tests build (named as the host's, so
/// the long, exact-first and by-parts lists of `support` apply): each
/// built certificate proves; the rlimit of each is printed. The cache
/// entries are the 32-bit target's own (no host query changes).
#[test]
#[ignore = "needs Z3: scripts/smt/setup.sh"]
fn the_rv32im_lifts_are_certified() {
    let z3 = crate::support::z3();
    let (mut proved, mut not_built, mut failed) = (0, 0, Vec::new());
    for (module, text) in std::iter::once(("kernels", KERNELS32)).chain(OTHERS32) {
        for (sym, ir) in target32_ir::small_modules(text) {
            let (slices, ok) = lifter_reads(&ir, &sym);
            let caps: Vec<(&str, u32)> = slices.iter().map(|s| (s.as_str(), 8)).collect();
            let Ok(l) = recant_lift::lift_with(&ir, &sym, &caps)
                .map_err(|_| ())
                .and_then(|l| ok.then_some(l).ok_or(()))
            else {
                continue;
            };
            let f = llvm_ir::read_with(&ir, &sym, &caps).unwrap_or_else(|e| panic!("{sym}: {e}"));
            let what = crate::support::demangled(&sym);
            // `TARGET32_ONLY`: only the functions of these paths, one run
            // each (a run of all is longer than one sitting)
            let only = std::env::var("TARGET32_ONLY").unwrap_or_default();
            if !only.is_empty() && !only.split(',').any(|w| w == what) {
                continue;
            }
            for c in certificates(&f, &l, &what) {
                let mut c = match c {
                    Ok(c) => c,
                    Err(e) => {
                        println!("rv32 {module}\t{what}\tnot built\t{e}");
                        not_built += 1;
                        continue;
                    }
                };
                c.name = listed_name(&what, c.claim);
                if let Some((_, _, why)) = UNDECIDED32
                    .iter()
                    .find(|(n, k, _)| *n == what && *k == c.claim)
                {
                    println!(
                        "rv32 {module}\t{what}\t{:?}\tbuilt, not run: {why}",
                        c.claim
                    );
                    continue;
                }
                let v = crate::support::prove(&z3, &c).unwrap_or_else(|e| panic!("{what}: {e}"));
                let outcome = match &v.outcome {
                    Outcome::Proved => "proved".to_string(),
                    o => format!("{o:?}"),
                };
                println!(
                    "rv32 {module}\t{what}\t{:?}\t{outcome}\trlimit {}",
                    c.claim, v.rlimit
                );
                let wrong = (what.as_str(), c.claim) == WRONG;
                match (&v.outcome, wrong) {
                    (Outcome::Proved, false) => proved += 1,
                    (_, true) if outcome.contains("Refuted") => {}
                    _ => failed.push(format!("{what} {:?}: {outcome}", c.claim)),
                }
            }
        }
    }
    println!("rv32 certificates: {proved} proved, {not_built} not built, failed {failed:?}");
    assert!(failed.is_empty(), "{failed:#?}");
}

/// The workloads' `adler32.rs` as a crate of its own, compiled for RV32IM
/// (#536; its functions' lines are the suite's but for their symbols).
fn workloads_adler_ir32() -> &'static str {
    static IR: recant_meter::Once<String> = recant_meter::Once::new();
    IR.get_or_init(|| {
        let root = concat!(env!("CARGO_MANIFEST_DIR"), "/../recant-workloads/src");
        let adler = std::path::Path::new(root)
            .join("adler32.rs")
            .canonicalize()
            .expect("adler32.rs");
        let dir = std::path::Path::new(env!("CARGO_TARGET_TMPDIR"))
            .join(format!("smt-workloads-adler32-rv32-{}", std::process::id()));
        std::fs::create_dir_all(&dir).expect("tmpdir");
        let src = dir.join("lib.rs");
        let text = format!("#![no_std]\n#[path = {adler:?}]\npub mod adler32;\n");
        std::fs::write(&src, text).expect("write wrapper");
        let target = "riscv32im-unknown-none-elf";
        let ir = crate::support::ir::compile_crate_for(
            src.to_str().expect("utf8"),
            "workloads_adler",
            0,
            target,
        );
        std::fs::remove_dir_all(&dir).ok();
        ir
    })
}

/// The group lemmas of RV32IM's `wrap_angle` (#536), one per distinct
/// query: the host's but `srem`, and `mul` and `sub` in its place.
const SUB_RULES: [&str; 8] = [
    "lift-rule two-word add",
    "lift-rule two-word add",
    "lift-rule two-word ashr",
    "lift-rule two-word mul",
    "lift-rule two-word sdiv by a constant",
    "lift-rule two-word sext",
    "lift-rule two-word sub",
    "lift-rule two-word trunc",
];

/// `sub i64` in the two-word form on RV32IM (#536): the checker reads the
/// kernels' `q16::wrap_angle` (its `srem i64` as `sdiv`, `mul`, `sub`)
/// as two words, with the `sub` group, and refuses each near miss of the
/// `sub` line by name (`target32_ir::near_misses_sub32`, the lifter's).
#[test]
fn the_rv32im_two_word_sub_reads_and_its_near_misses_are_refused() {
    let sym = symbol(KERNELS32, target32_ir::WRAP);
    let f = recant_smt::llvm_two64::read(KERNELS32, &sym).expect("two words");
    let rules: Vec<String> = f
        .groups
        .iter()
        .map(|g| match &g.wide.kind {
            llvm_ir::Kind::Bin { op, .. } | llvm_ir::Kind::Cast { op, .. } => op.clone(),
            k => format!("{k:?}"),
        })
        .collect();
    assert_eq!(
        rules,
        ["sext", "add", "sdiv", "mul", "sub", "ashr", "add", "trunc"]
    );
    let sub = f
        .groups
        .iter()
        .find(|g| matches!(&g.wide.kind, llvm_ir::Kind::Bin { op, .. } if op == "sub"));
    assert_eq!(sub.map(|g| g.words.len()), Some(5));
    // the group lemmas (one per distinct query), and the lift
    // certificates built with them against the lifter's lift
    let f = llvm_ir::read(KERNELS32, &sym).expect("read");
    let l = recant_lift::lift(KERNELS32, &sym).expect("lift");
    let mut names: Vec<String> = recant_smt::lift_two64::lemmas(&f)
        .expect("lemmas")
        .iter()
        .map(|c| c.name.clone())
        .collect();
    names.sort();
    assert_eq!(names, SUB_RULES);
    let c = l.checked().expect("checked");
    let lift = cert_lift::lift(&f, &c, &Io::of(&l), "wrap_angle").expect("lift");
    assert_eq!(lift.lemmas.len(), SUB_RULES.len(), "lift");
    sim_lift::lift(&f, &l, "wrap_angle").expect("lift-sim");
    let st = lift_struct::check(&f, &l).expect("lift-struct");
    for r in SUB_RULES {
        assert!(st.lemmas.iter().any(|c| c.name == r), "lift-struct: {r}");
    }
    let misses = target32_ir::near_misses_sub32();
    assert_eq!(misses.len(), 3);
    for nm in misses {
        match recant_smt::llvm_two64::read(&nm.ir, &sym) {
            Ok(_) => panic!("{}: read", nm.what),
            Err(e) => assert!(e.contains(nm.want), "{}: {e}", nm.what),
        }
    }
}

/// Why the RV32IM `lift-sim` of `adler32::update` and `adler32::checksum`
/// at capacity 1 is built, not run (#536): it is undecided. 39 of its 40
/// claims prove (the most: rlimit 40,892). Claim 13, the result word after
/// the loop exits, is `sat, unknown` at the attempt limit (rlimit
/// 100,015,172 and 100,015,178) and, for `update`, at the long limit
/// (2,000,015,172, 1,021 s). Its terms reach two `urem i32 ..., 65521` of
/// the loop-top words `a` and `b`, free 32-bit words there. Offset bounds
/// do not decide it: with `h0_v2, h0_v8 <= 1` added by hand it is still
/// `unknown` (100,015,196); with `a, b < 65521` (not a fact the checker
/// may assume) it is `unsat` (859,914). The host's matching claim cannot
/// occur at capacity 1 (its loop body, unrolled by 2, has two loads that
/// cannot both be in bounds: `unsat`, 8,134), so it proves with no `urem`
/// work.
const SIM32: &str = "undecided: claim 13 (the result word after the loop exits: two `urem` of the free loop-top words) is `sat, unknown` at the attempt limit, and for `update` at the long limit; the host's matching claim cannot occur at capacity 1";

/// #477's pointer-iterator form on RV32IM (#536), the certificates the
/// host's `pointer_iterator_slices_and_adler32_are_certified` builds for
/// `adler32`: of both copies of `update` and `checksum`, `lift-mem` and
/// each `lift-struct` lemma at capacities 1, 8 and 9, each proved; of the
/// suite's copies, `lift-sim` at capacity 1, built and not run ([`SIM32`]).
/// The rlimit of each is printed.
#[test]
#[ignore = "needs Z3: scripts/smt/setup.sh"]
fn the_rv32im_pointer_form_is_certified() {
    let z3 = crate::support::z3();
    let proved = |c: &Certificate, tag: &str| {
        let v = crate::support::prove(&z3, c).unwrap_or_else(|e| panic!("{tag}: {e}"));
        println!("{tag}\t{:?}\t{:?}\trlimit {}", c.claim, v.outcome, v.rlimit);
        assert_eq!(v.outcome, Outcome::Proved, "{tag} {:?}", c.claim);
    };
    let suite = OTHERS32[0].1;
    for (text, prefix) in [
        (suite, "suite"),
        (workloads_adler_ir32(), "workloads_adler"),
    ] {
        for (at, func) in [
            (target32_ir::UPDATE, "update"),
            (target32_ir::CHECKSUM, "checksum"),
        ] {
            let sym = symbol(text, at);
            for cap in [1u32, 8, 9] {
                let tag = format!("rv32 {prefix}::adler32::{func}@{cap}");
                let caps = [("data.0", cap)];
                let f = llvm_ir::read_with(text, &sym, &caps).expect("read");
                let l = recant_lift::lift_with(text, &sym, &caps).expect("lift");
                let c = lift_mem::wrapper(&f, &l, &tag).expect("lift-mem");
                proved(&c, &tag);
                for lem in &lift_struct::check(&f, &l).expect("lift-struct").lemmas {
                    proved(lem, &format!("{tag}: {}", lem.name));
                }
                if cap == 1 && prefix == "suite" {
                    sim_lift::lift(&f, &l, &tag).expect("lift-sim");
                    println!("{tag}\tLiftSim\tbuilt, not run: {SIM32}");
                }
            }
        }
    }
}

/// The workloads' `q16.rs` as the crate `workloads`, compiled for RV32IM
/// (#536).
fn q16_ir32() -> &'static str {
    fn rv32(source: &str, name: &str, debuginfo: u8) -> String {
        crate::support::ir::compile_crate_for(source, name, debuginfo, "riscv32im-unknown-none-elf")
    }
    static IR: recant_meter::Once<String> = recant_meter::Once::new();
    IR.get_or_init(|| {
        crate::support::two64_div_ir::compiled(
            env!("CARGO_MANIFEST_DIR"),
            env!("CARGO_TARGET_TMPDIR"),
            rv32,
        )
    })
}

/// `sub i64` in the two-word form on RV32IM (#536), the certificates the
/// host's `wrap_angle_is_certified_and_its_near_misses_refuted` and
/// `wrap_angle_whole_run_lift` build: of the kernels' and the workloads'
/// RV32IM `wrap_angle`, each group lemma (`sub` among them) with its plan,
/// `lift-sim` claim by claim, every `lift-struct` lemma and the whole-run
/// `lift`. Each proves; the rlimit of each is printed.
#[test]
#[ignore = "needs Z3: scripts/smt/setup.sh"]
fn the_rv32im_wrap_angle_is_certified() {
    let z3 = crate::support::z3();
    let proved = |c: &Certificate, tag: &str| {
        let v = crate::support::prove(&z3, c).unwrap_or_else(|e| panic!("{tag}: {e}"));
        println!(
            "{tag}\t{}\t{:?}\trlimit {}\t{:.2}s",
            c.name, v.outcome, v.rlimit, v.secs
        );
        assert_eq!(v.outcome, Outcome::Proved, "{tag}: {}", c.name);
    };
    let path = "workloads::q16::wrap_angle";
    let workloads = llvm_ir::defines(q16_ir32())
        .into_iter()
        .find(|s| crate::support::demangled(s) == path)
        .expect("the workloads' wrap_angle");
    let kernels = symbol(KERNELS32, target32_ir::WRAP);
    for (tag, text, sym) in [
        ("rv32 kernels::q16::wrap_angle", KERNELS32, kernels),
        ("rv32 workloads::q16::wrap_angle", q16_ir32(), workloads),
    ] {
        let f = llvm_ir::read(text, &sym).unwrap_or_else(|e| panic!("{tag}: {e}"));
        let l = recant_lift::lift(text, &sym).unwrap_or_else(|e| panic!("{tag}: {e}"));
        for c in recant_smt::lift_two64::lemmas(&f).expect("lemmas") {
            c.lemmas.iter().for_each(|p| proved(p, tag));
            proved(&c, tag);
        }
        let sim = sim_lift::lift(&f, &l, tag).expect("lift-sim");
        let v = recant_smt::cert_split::prove(&z3, &sim).expect("z3");
        println!(
            "{tag}\tlift-sim\t{:?}\trlimit {}\t{:.2}s",
            v.outcome, v.rlimit, v.secs
        );
        assert_eq!(v.outcome, Outcome::Proved, "{tag}: lift-sim");
        let st = lift_struct::check(&f, &l).expect("lift-struct");
        st.lemmas.iter().for_each(|c| proved(c, tag));
        let c = l.checked().expect("checked");
        proved(
            &cert_lift::lift(&f, &c, &Io::of(&l), tag).expect("lift"),
            tag,
        );
    }
}
