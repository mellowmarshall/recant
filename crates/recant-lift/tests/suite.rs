//! The differential suite, slice 1 (issue #154, part of #53): every
//! algorithm of `crates/recant-lift-suite`, compiled by rustc to LLVM IR
//! (no IR is committed), lifted to R-MIR, compiled by recant-backend to
//! PISA-T, and run on three engines: native code, the R-MIR interpreter
//! and the recant-emu emulator, forward and backward. On every published
//! test vector (`support/suite_vectors.rs`) and on the seeded sweep
//! (`support/suite.rs`, `SWEEP`
//! random tuples after the edge tuples), the three give the same word,
//! every ancilla ends 0, and each backward run gives the start back.
//! Every refusal is the one the table states, with its exact reason.
//! The solver certificates are recant-smt's (`tests/certs/suite.rs`).

#[path = "support/ir.rs"]
mod ir;
#[path = "support/suite.rs"]
mod suite;
#[path = "support/suite_vectors.rs"]
mod suite_vectors;

use recant_backend::Compiled;
use recant_backend::exec::Outcome;
use recant_emu::machine::Dir as EmuDir;
use recant_lift::{Error, FUEL, Lifted, lift};
use recant_mir::interp::run;
use recant_mir::ir::Dir;
use std::collections::{BTreeMap, BTreeSet};
use suite::{ALGOS, Algo, Expect, algo, sweep};
use suite_vectors::vectors;

/// The iteration budget of an interpreter run (no accepted algorithm has
/// a loop today; a loop that needs more stops the run, and the test
/// fails).
const BUDGET: u32 = 1 << 12;
/// The step limit of an emulator run.
const LIMIT: u64 = 2_000_000;

/// An accepted algorithm: lifted and compiled.
struct Built {
    lifted: Lifted,
    compiled: Compiled,
}

/// Does `e` give the reason `want` states?
fn refused_as(e: &Error, want: Expect) -> bool {
    match (e, want) {
        (Error::Unsupported { construct, .. }, Expect::Unsupported(w)) => construct == w,
        (Error::NotInPlace { msg, .. }, Expect::NotInPlace(w)) => msg == w,
        (Error::Unstructured { msg, .. }, Expect::Unstructured(w)) => msg == w,
        _ => false,
    }
}

/// Every algorithm the table says lifts, lifted and compiled.
fn built() -> BTreeMap<&'static str, Built> {
    ALGOS
        .iter()
        .filter(|a| a.expect == Expect::Lifts)
        .map(|a| {
            let lifted = lift(suite::ir(), a.path).unwrap_or_else(|e| panic!("{e}"));
            let c = lifted.checked().expect("a checked module");
            let compiled =
                recant_backend::compile(&c).unwrap_or_else(|e| panic!("{}: {e}", a.path));
            (a.path, Built { lifted, compiled })
        })
        .collect()
}

/// The three engines on `args`: native code's result (on the words as
/// given) is the output
/// of the interpreter's forward run and of the emulator's, with the inputs
/// unchanged and every ancilla 0; both backward runs give the start back.
/// Gives the native result.
fn agree(a: &Algo, b: &Built, args: &[u32]) -> u32 {
    let l = &b.lifted;
    assert_eq!(a.native.arity(), l.inputs.len(), "{}: arity", a.path);
    // native code on the words as given: its own casts cut them, so a
    // lifter that reads a parameter too narrow does not agree
    let want = a.native.call(args);
    let start = l.store(args);
    let mut end = start.clone();
    end[l.out()] = want;
    let c = l.checked().expect("checked");
    let what = format!("{}{args:x?}", a.path);
    assert_eq!(
        run(&c, Dir::Forward, FUEL, BUDGET, &start).as_ref(),
        Ok(&end),
        "{what}: interpreter forward"
    );
    assert_eq!(
        run(&c, Dir::Backward, FUEL, BUDGET, &end).as_ref(),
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

/// The suite has at least 20 algorithms, and the table holds exactly the
/// suite crate's `pub fn`s, read from the source file of each module that
/// `lib.rs` declares (a module from another crate's source, by `#[path]`,
/// is not the suite's); each is `#[inline(never)]`, so it stays a
/// function of its own in the IR.
#[test]
fn the_table_holds_every_algorithm_of_the_suite() {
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
        let fns = text.matches("\npub fn ").count();
        let marked = text.matches("#[inline(never)]\npub fn ").count();
        assert_eq!(fns, marked, "{m}.rs: a `pub fn` without `#[inline(never)]`");
        for part in text.split("\npub fn ").skip(1) {
            let name = part.split('(').next().expect("a name");
            source.insert(format!("suite::{m}::{name}"));
        }
    }
    let table: BTreeSet<String> = ALGOS.iter().map(|a| a.path.to_string()).collect();
    assert_eq!(table.len(), ALGOS.len(), "a path twice in the table");
    assert_eq!(source, table);
    assert!(ALGOS.len() >= 20, "{} algorithms", ALGOS.len());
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
    for a in ALGOS {
        assert_eq!(
            lift(ir::ir(), a.path).err(),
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
    for a in ALGOS {
        match (lift(suite::ir(), a.path), a.expect) {
            (Ok(l), Expect::Lifts) => {
                let c = l.checked().expect("checked");
                recant_backend::compile(&c).unwrap_or_else(|e| panic!("{}: {e}", a.path));
                println!("{}: lifts; {:?}", a.path, l.stats);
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
    for (i, a) in ALGOS.iter().enumerate() {
        let Some(holds) = a.holds else { continue };
        for args in sweep(a.native.arity(), 100 + i as u64) {
            let out = a.native.call(&args);
            assert!(holds(&args, out), "{}{args:x?} = {out:#x}", a.path);
        }
    }
}

/// Every published vector holds on native code, and on the interpreter
/// and the emulator for every step of its run that the pipeline accepts
/// (`agree` at each step). A vector that needs a refused algorithm is
/// checked on native code only; one with no step (FNV-1a of "", the
/// offset basis) checks nothing on the engines and is counted apart.
#[test]
fn published_vectors_on_the_three_engines() {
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

/// Every accepted algorithm on the sweep: the three engines agree, and
/// the output is not one constant word over the sweep (the comparison is
/// not vacuous).
#[test]
fn every_accepted_algorithm_agrees_on_the_sweep() {
    let all = built();
    for (i, a) in ALGOS.iter().enumerate() {
        let Some(b) = all.get(a.path) else { continue };
        let outs: BTreeSet<u32> = sweep(a.native.arity(), i as u64)
            .iter()
            .map(|args| agree(a, b, args))
            .collect();
        assert!(outs.len() > 1, "{}: one output word over the sweep", a.path);
    }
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
