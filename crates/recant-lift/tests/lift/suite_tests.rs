//! The differential suite, slice 1 (issue #154, part of #53): every
//! algorithm of `crates/recant-lift-suite`, compiled by rustc to LLVM IR
//! (no IR is committed), lifted to R-MIR, compiled by recant-backend to
//! PISA-T, and run on three engines: native code, the R-MIR interpreter
//! and the recant-emu emulator, forward and backward. On every test
//! vector (`support/suite_vectors.rs`) and on the seeded sweep
//! (`support/suite.rs`, `SWEEP`
//! random tuples after the edge tuples), the three give the same word,
//! every ancilla ends 0, and each backward run gives the start back.
//! Every refusal is the one the table states, with its exact reason.
//! The solver certificates are recant-smt's (`tests/certs/algorithms.rs`).

use crate::ir;
use crate::suite;
use crate::suite_vectors;

use recant_backend::Compiled;
use recant_backend::exec::Outcome;
use recant_emu::machine::Dir as EmuDir;
use recant_lift::{Error, FUEL, Lifted, lift};
use recant_mir::interp::run;
use recant_mir::ir::Dir;
use recant_mir::wf::Checked;
use std::collections::{BTreeMap, BTreeSet};
use suite::{Algo, Expect, algo, algos, euclid, sweep};
use suite_vectors::vectors;

/// The iteration budget of an interpreter run (no accepted algorithm has
/// a loop today; a loop that needs more stops the run, and the test
/// fails).
const BUDGET: u32 = 1 << 12;
/// The step limit of an emulator run.
const LIMIT: u64 = 2_000_000;

/// An accepted algorithm: lifted, checked and compiled, once per test
/// binary (`built`).
struct Built {
    lifted: &'static Lifted,
    checked: Checked<'static>,
    compiled: Compiled,
}

/// Does `e` give the reason `want` states?
fn refused_as(e: &Error, want: Expect) -> bool {
    match (e, want) {
        (Error::NotInPlace { msg, .. }, Expect::NotInPlace(w)) => msg == w,
        _ => false,
    }
}

/// Every algorithm the table says lifts, lifted, checked and compiled
/// once per test binary, and shared by the tests that run it.
fn built() -> &'static BTreeMap<&'static str, Built> {
    static BUILT: recant_meter::Once<BTreeMap<&'static str, Built>> = recant_meter::Once::new();
    BUILT.get_or_init(|| {
        let gated = recant_lift::gate(suite::ir()).unwrap_or_else(|(l, e)| panic!("{l}: {e}"));
        let to_lift: Vec<&Algo> = algos()
            .iter()
            .filter(|a| matches!(a.expect, Expect::Lifts))
            .collect();
        recant_meter::par::each(&to_lift, |a| {
            let lifted = recant_lift::lift_gated(&gated, a.path).unwrap_or_else(|e| panic!("{e}"));
            // leaked so that the checked module, which borrows it, is
            // shared too
            let lifted: &'static Lifted = Box::leak(Box::new(lifted));
            let checked = lifted.checked().expect("a checked module");
            // the lifter writes no park, wake or burn (#350)
            let flags = recant_mir::park::check(&checked);
            assert_eq!(flags, Ok(()), "{}: the park-flag check", a.path);
            let compiled =
                recant_backend::compile(&checked).unwrap_or_else(|e| panic!("{}: {e}", a.path));
            (
                a.path,
                Built {
                    lifted,
                    checked,
                    compiled,
                },
            )
        })
        .into_iter()
        .collect()
    })
}

/// The three engines on `args`: native code's result (on the words as
/// given) is the output
/// of the interpreter's forward run and of the emulator's, with the inputs
/// unchanged and every ancilla 0; both backward runs give the start back.
/// Gives the native result.
fn agree(a: &Algo, b: &Built, args: &[u32]) -> u32 {
    let l = b.lifted;
    assert_eq!(a.native.arity(), l.inputs.len(), "{}: arity", a.path);
    // native code on the words as given: its own casts cut them, so a
    // lifter that reads a parameter too narrow does not agree
    let want = a.native.call(args);
    let start = l.store(args);
    let mut end = start.clone();
    end[l.out()] = want;
    let c = &b.checked;
    let what = format!("{}{args:x?}", a.path);
    assert_eq!(
        run(c, Dir::Forward, FUEL, BUDGET, &start).as_ref(),
        Ok(&end),
        "{what}: interpreter forward"
    );
    assert_eq!(
        run(c, Dir::Backward, FUEL, BUDGET, &end).as_ref(),
        Ok(&start),
        "{what}: interpreter backward"
    );
    let p = &b.compiled;
    assert_eq!(
        p.run(p.load(&start, EmuDir::Forward), LIMIT),
        Outcome::Done(end.clone()),
        "{what}: emulator forward"
    );
    assert_eq!(
        p.run(p.load(&end, EmuDir::Backward), LIMIT),
        Outcome::Done(start),
        "{what}: emulator backward"
    );
    want
}

/// The Rust path of a symbol of the suite's IR: rustc's v0 mangling
/// (`_RNv` and one `Nt` per module, the crate `C` with its
/// disambiguator, then the length-prefixed names) or the legacy one
/// (`_ZN`, the names, `17h<hash>E`). `None` for any other symbol.
fn path_of(sym: &str) -> Option<String> {
    let mut rest = if let Some(r) = sym.strip_prefix("_RNv") {
        let r = r.trim_start_matches("Nt").strip_prefix('C')?;
        r.strip_prefix('s')
            .map_or(Some(r), |r| r.split_once('_').map(|(_, r)| r))?
    } else {
        sym.strip_prefix("_ZN")?
    };
    let mut parts = Vec::new();
    while let Some(n) = rest.find(|c: char| !c.is_ascii_digit()).filter(|n| *n > 0) {
        let len: usize = rest[..n].parse().ok()?;
        let part = rest.get(n..n + len)?;
        if part.len() == 17 && part.starts_with('h') && rest[n + len..] == *"E" {
            break;
        }
        parts.push(part);
        rest = &rest[n + len..];
    }
    (rest.is_empty() || rest == "E").then(|| parts.join("::"))
}

/// The public functions of a module's source, with whether each is
/// `#[inline(never)]`: every `fn` whose qualifiers (`const`, `unsafe`,
/// `async`, `extern "…"`) follow a `pub` (or `pub(…)`), line comments
/// left out.
fn public_fns(text: &str) -> Vec<(String, bool)> {
    let code: Vec<&str> = text
        .lines()
        .map(|l| l.split("//").next().unwrap_or(""))
        .collect();
    let words: Vec<&str> = code.iter().flat_map(|l| l.split_whitespace()).collect();
    let qualifier =
        |w: &str| matches!(w, "const" | "unsafe" | "async" | "extern") || w.starts_with('"');
    let mut out = Vec::new();
    for i in (0..words.len()).filter(|&i| words[i] == "fn" && i + 1 < words.len()) {
        let mut j = i;
        while j > 0 && qualifier(words[j - 1]) {
            j -= 1;
        }
        if j > 0 && words[j - 1].starts_with("pub") {
            let name = words[i + 1].split(['(', '<']).next().unwrap_or_default();
            out.push((
                name.to_string(),
                j > 1 && words[j - 2] == "#[inline(never)]",
            ));
        }
    }
    out
}

/// The table holds exactly the suite's functions, by two independent
/// reads:
/// - the IR: every `define` of the suite's IR in the crate `suite` has a
///   row, and every row a `define` (the workloads' Adler-32,
///   `suite::adler32`, from another crate's source by `#[path]`, is not
///   the suite's);
/// - the source: every public function of each module that `lib.rs`
///   declares (not by `#[path]`) has a row and is `#[inline(never)]`.
///   rustc emits a small public function only where it is called (it may
///   be inlined across crates), so a `pub const fn` without the attribute
///   is not in the IR; the source read catches it.
///
/// The totals are not pinned: the IR and the source decide them, so a
/// function added or removed on all sides changes no number here.
#[test]
fn the_table_holds_every_function_of_the_suite() {
    let table: BTreeSet<String> = algos().iter().map(|a| a.path.to_string()).collect();
    assert_eq!(table.len(), algos().len(), "a path twice in the table");
    let defines: BTreeSet<String> = suite::ir()
        .lines()
        .filter(|l| l.starts_with("define "))
        .filter_map(|l| l.split(" @").nth(1)?.split('(').next())
        .map(|sym| match path_of(sym.trim_matches('"')) {
            Some(p) => p,
            // a symbol of the crate that does not read is a failure, not a skip
            None if sym.contains("5suite") => panic!("unread suite symbol {sym}"),
            None => sym.to_string(),
        })
        .filter(|p| p.starts_with("suite::") && !p.starts_with("suite::adler32::"))
        .collect();
    assert_eq!(defines, table, "the IR's defines against the table");
    let dir = concat!(env!("CARGO_MANIFEST_DIR"), "/../recant-lift-suite/src");
    let lib = std::fs::read_to_string(format!("{dir}/lib.rs")).expect("lib.rs");
    let lines: Vec<&str> = lib.lines().collect();
    let mut source = BTreeSet::new();
    for (i, line) in lines.iter().enumerate() {
        let Some(m) = line
            .strip_prefix("pub mod ")
            .and_then(|m| m.strip_suffix(';'))
        else {
            continue;
        };
        if i > 0 && lines[i - 1].starts_with("#[path") {
            continue;
        }
        let text = std::fs::read_to_string(format!("{dir}/{m}.rs")).expect("a module");
        for (name, marked) in public_fns(&text) {
            assert!(marked, "suite::{m}::{name} is not #[inline(never)]");
            source.insert(format!("suite::{m}::{name}"));
        }
    }
    assert_eq!(
        source, table,
        "the source's public functions against the table"
    );
    assert!(algos().len() >= 20, "{} algorithms", algos().len());
}

/// The `icmp` predicates of each suite function of the table, from its
/// IR body (a `samesign` flag left out).
fn predicates() -> BTreeMap<String, Vec<String>> {
    let (mut out, mut cur) = (BTreeMap::new(), None::<String>);
    for line in suite::ir().lines() {
        if line.starts_with("define ") {
            cur = line
                .split(" @")
                .nth(1)
                .and_then(|r| r.split('(').next())
                .and_then(|sym| path_of(sym.trim_matches('"')))
                .filter(|p| algos().iter().any(|a| a.path == p));
        } else if line == "}" {
            cur = None;
        } else if let (Some(p), Some((_, rest))) = (&cur, line.split_once(" icmp ")) {
            let pred = rest.trim_start_matches("samesign ");
            let pred = pred.split(' ').next().unwrap_or_default().to_string();
            out.entry(p.clone()).or_insert_with(Vec::new).push(pred);
        }
    }
    out
}

/// The suite's IR has every predicate the lifter reads (#210): at least
/// one `icmp ule`, `sle` and `sge`, and more than one `ne`, each in
/// functions that lift, counted over the table's functions (the
/// workloads' Adler-32 left out), so the coverage cannot silently drop.
#[test]
fn the_suite_ir_has_ule_sle_sge_and_ne() {
    let preds = predicates();
    let count = |want: &str, lifts: bool| {
        preds
            .iter()
            .filter(|(p, _)| !lifts || algo(p).expect == Expect::Lifts)
            .flat_map(|(_, ps)| ps)
            .filter(|p| *p == want)
            .count()
    };
    for want in ["ule", "sle", "sge"] {
        assert!(
            count(want, true) >= 1,
            "no `icmp {want}` in a lifted function"
        );
    }
    assert!(
        count("ne", true) > 1,
        "{} lifted `icmp ne`",
        count("ne", true)
    );
    for want in [
        "eq", "ne", "ult", "ule", "ugt", "uge", "slt", "sle", "sgt", "sge",
    ] {
        println!(
            "icmp {want}: {} ({} lifted)",
            count(want, false),
            count(want, true)
        );
    }
}

/// A 32×32 matrix over GF(2), by columns: column `i` is the image of bit
/// `i`.
type Gf2 = [u32; 32];

/// `m` applied to `x`.
fn apply(m: &Gf2, x: u32) -> u32 {
    (0..32)
        .filter(|i| (x >> i) & 1 == 1)
        .fold(0, |y, i| y ^ m[i])
}

/// `m` to the power `e`, by squaring.
fn power(m: &Gf2, mut e: u64) -> Gf2 {
    let (mut out, mut sq) = (std::array::from_fn(|i| 1 << i), *m);
    while e > 0 {
        if e & 1 == 1 {
            out = std::array::from_fn(|i| apply(&sq, out[i]));
        }
        sq = std::array::from_fn(|i| apply(&sq, sq[i]));
        e >>= 1;
    }
    out
}

/// Marsaglia's claim for the xorshift triple (13, 17, 5) (the full-period
/// triples of "Xorshift RNGs", §3): the step is a linear map over GF(2)
/// (checked on the sweep) of order exactly `2^32 - 1`, so every nonzero
/// seed has the full period. The order is checked as he did: the matrix
/// to `2^32 - 1` is the identity, and to `(2^32 - 1) / p` it is not, for
/// each prime `p` of `2^32 - 1 = 3 · 5 · 17 · 257 · 65537`.
#[test]
fn xorshift32_has_the_full_period() {
    let f = recant_lift_suite::hash::xorshift32;
    let m: Gf2 = std::array::from_fn(|i| f(1 << i));
    for w in sweep(2, 9) {
        assert_eq!(apply(&m, w[0] ^ w[1]), f(w[0]) ^ f(w[1]), "{w:x?}");
    }
    let id: Gf2 = std::array::from_fn(|i| 1 << i);
    let order = u64::from(u32::MAX);
    assert_eq!(power(&m, order), id);
    let primes = [3u64, 5, 17, 257, 65537];
    assert_eq!(primes.iter().product::<u64>(), order);
    for p in primes {
        assert_ne!(power(&m, order / p), id, "order divides (2^32 - 1) / {p}");
    }
}

/// The suite's IR is apart from the lifter fixture's: no function of one
/// is in the other, so the fixture's counts do not change.
#[test]
fn the_suite_is_apart_from_the_fixture() {
    let gated = recant_lift::gate(ir::ir_host()).expect("fixture IR passes the gate");
    for a in algos() {
        assert_eq!(
            recant_lift::lift_gated(&gated, a.path).err(),
            Some(Error::NoFunction(a.path.to_string()))
        );
    }
    assert_eq!(
        lift(suite::ir(), "kernels::qr_a").err(),
        Some(Error::NoFunction("kernels::qr_a".to_string()))
    );
}

/// The refusal table: each algorithm lifts (and the backend compiles it)
/// or is refused with exactly the reason the table states. Printed for
/// the record.
#[test]
fn every_algorithm_lifts_or_is_refused_as_the_table_states() {
    let _budget = recant_meter_budgets::budget!();
    let gated = recant_lift::gate(suite::ir());
    for a in algos() {
        let got = match &gated {
            Ok(g) => recant_lift::lift_gated(g, a.path),
            Err((line, construct)) => Err(Error::Unsupported {
                func: a.path.to_string(),
                line: *line,
                construct: construct.clone(),
            }),
        };
        match (got, a.expect) {
            (Ok(l), Expect::Lifts) => {
                let c = l.checked().expect("checked");
                recant_backend::compile(&c).unwrap_or_else(|e| panic!("{}: {e}", a.path));
                println!(
                    "{}: lifts; {:?}; unrolled {:?}",
                    a.path, l.stats, l.unrolled
                );
            }
            (Err(e), want) if refused_as(&e, want) => println!("{}: refused: {e}", a.path),
            (got, want) => panic!("{}: {:?}, the table says {want:?}", a.path, got.err()),
        }
    }
}

/// Native code meets each independent check (Rust core's own function, a
/// defining property, or a reference written another way) on the sweep.
#[test]
fn native_code_meets_the_independent_checks() {
    for (i, a) in algos().iter().enumerate() {
        let Some(holds) = a.holds else { continue };
        for args in sweep(a.native.arity(), 100 + i as u64) {
            let out = a.native.call(&args);
            assert!(holds(&args, out), "{}{args:x?} = {out:#x}", a.path);
        }
    }
}

/// Every vector holds on native code (the published values, and 2
/// Adler-32 runs against the workloads' Adler-32), and on the interpreter
/// and the emulator for every step of its run that the pipeline accepts
/// (`agree` at each step). A vector that needs a refused algorithm is
/// checked on native code only; one with no step (FNV-1a of "", the
/// offset basis) checks nothing on the engines and is counted apart.
#[test]
fn vectors_on_the_three_engines() {
    let _budget = recant_meter_budgets::budget!();
    let all = built();
    let (mut three, mut native_only, mut no_step) = (0, 0, 0);
    let total = vectors().len();
    for v in vectors() {
        let got = (v.run)(&mut |p, args| algo(p).native.call(args));
        assert_eq!(got, v.want, "{}: native", v.source);
        let (mut refused, mut steps) = (false, 0);
        let got = (v.run)(&mut |p, args| {
            steps += 1;
            match all.get(p) {
                Some(b) => agree(algo(p), b, args),
                None => {
                    refused = true;
                    algo(p).native.call(args)
                }
            }
        });
        assert_eq!(got, v.want, "{}: the three engines", v.source);
        match (steps, refused) {
            (0, _) => no_step += 1,
            (_, true) => native_only += 1,
            (_, false) => three += 1,
        }
    }
    println!(
        "vectors: {three} on the three engines, {native_only} on native code only, {no_step} with no step"
    );
    assert_eq!(three + native_only + no_step, total);
    assert!(three >= 8, "{three} vectors on the three engines");
}

/// `gcd` (#198: its shift loops in place, one inside each unrolled
/// iteration of its outer loop) on edge pairs, on the three engines
/// forward and backward: no published vector reaches it.
#[test]
fn gcd_agrees_on_the_three_engines_on_edge_pairs() {
    let _budget = recant_meter_budgets::budget!();
    let p = "suite::arith::gcd";
    let b = &built()[p];
    let m = u32::MAX;
    for (u, v) in [
        (0, 0),
        (0, 5),
        (7, 0),
        (1, 1),
        (5, 25),
        (7, 14),
        (12, 18),
        (48, 180),
    ]
    .into_iter()
    .chain([(m, m - 1), (1 << 31, 1 << 30), (m, 1), (0x8000_0001, 3)])
    {
        let got = agree(algo(p), b, &[u, v]);
        assert_eq!(got, euclid(u, v), "gcd({u}, {v})");
    }
}

/// The algorithms of `llvm.scmp` and `llvm.ctpop` (#212) on edge words,
/// on the three engines forward and backward, each output checked by its
/// independent check: no published vector reaches them, and a wrong sign
/// or a popcount that drops a bit differs at one of these words.
#[test]
fn scmp_and_ctpop_agree_on_the_three_engines_on_edge_words() {
    let _budget = recant_meter_budgets::budget!();
    let m = u32::MAX;
    let words = [
        0,
        1,
        2,
        3,
        5,
        6,
        0x7fff_ffff,
        1 << 31,
        0x8000_0001,
        m - 1,
        m,
    ];
    let ones = ["suite::compare::sign_bth", "suite::compare::is_pow2"];
    let twos = ["suite::compare::cmp3"];
    // read once: each read of the shared build charges the whole of it
    let all = built();
    for p in ones {
        for x in words {
            let a = algo(p);
            let got = agree(a, &all[p], &[x]);
            assert!(
                a.holds.is_some_and(|h| h(&[x], got)),
                "{p}({x:#x}) = {got:#x}"
            );
        }
    }
    for p in twos {
        // the pairs of the sign-boundary words (each order, and equal)
        let edges = [0, 1, 0x7fff_ffff, 1 << 31, m];
        for (x, y) in edges
            .iter()
            .flat_map(|x| edges.iter().map(move |y| (*x, *y)))
        {
            let a = algo(p);
            let got = agree(a, &all[p], &[x, y]);
            assert!(
                a.holds.is_some_and(|h| h(&[x, y], got)),
                "{p}({x:#x}, {y:#x}) = {got:#x}"
            );
        }
    }
}

/// Every accepted algorithm on the sweep: the three engines agree, and
/// the output is not one constant word over the sweep (the comparison is
/// not vacuous).
#[cfg(feature = "opt-in")]
#[test]
#[ignore = "audit: periodic lifter workload sweep"]
fn every_accepted_algorithm_agrees_on_the_sweep() {
    let all = built();
    let mut items: Vec<(usize, &Algo, &Built)> = algos()
        .iter()
        .enumerate()
        .filter_map(|(i, a)| Some((i, a, all.get(a.path)?)))
        .collect();
    // Longest compiled programs first so heavy algorithms never trail on 1 thread.
    items.sort_by_key(|(_, _, b)| std::cmp::Reverse(b.compiled.program.machine.prog.len()));
    recant_meter::par::each(&items, |&(i, a, b)| {
        let outs: BTreeSet<u32> = sweep(a.native.arity(), i as u64)
            .iter()
            .map(|args| agree(a, b, args))
            .collect();
        assert!(outs.len() > 1, "{}: one output word over the sweep", a.path);
    });
    assert!(all.len() >= 20, "{} accepted", all.len());
}

/// A Rust path inside a module matches rustc's v0 mangling, one `Nt` per
/// module (`_RNvNtCs<hash>_5suite4bits3pop` for `suite::bits::pop`):
/// the lift by path is the lift by symbol. Before #154 only crate-root
/// paths matched v0 symbols. A path with a module left out or added
/// matches nothing.
#[test]
fn nested_paths_match_the_v0_mangling() {
    let ir = suite::ir();
    let sym = ir
        .lines()
        .filter(|l| l.starts_with("define "))
        .filter_map(|l| l.split(" @").nth(1)?.split('(').next())
        .find(|s| s.starts_with("_RNvNtC") && s.ends_with("_5suite4bits3pop"))
        .expect("a v0 symbol for suite::bits::pop");
    let by_path = lift(ir, "suite::bits::pop").unwrap_or_else(|e| panic!("{e}"));
    let by_symbol = lift(ir, sym).unwrap_or_else(|e| panic!("{e}"));
    assert_eq!(by_path.module.main, by_symbol.module.main);
    for wrong in ["suite::pop", "suite::bits::bits::pop", "bits::pop"] {
        assert_eq!(
            lift(ir, wrong).err(),
            Some(Error::NoFunction(wrong.to_string())),
            "{wrong}"
        );
    }
}
