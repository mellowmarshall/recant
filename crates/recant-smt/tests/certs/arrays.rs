//! Arrays passed by reference (#360, `recant_lift::memory`,
//! `recant_lift::wrap`) on the trusted side: the workload suite's
//! ChaCha20 rounds and the fourth fixture's functions
//! (`crates/recant-lift-kernels/src/arrays.rs`) are certified, the scalar
//! program against the checker's scalar reading (`lift_struct`,
//! `lift-sim`, and the whole-program `lift` where there is no loop) and
//! the moves through the data memory by `lift-mem`
//! (`recant_smt::lift_mem`); the near misses of the moves are refuted
//! (a store lifted as MXOR, an index one past the array, a load from the
//! wrong array) and a layout that is not the checker's is refused.

use crate::support::{arrays_ir, demangled, prove, z3};
use recant_lift::Lifted;
use recant_lift::wrap::{LOAD, STORE};
use recant_smt::cert::{Certificate, Outcome};
use recant_smt::cert_lift::{self, Io};
use recant_smt::llvm_ir::{self, Func};
use recant_smt::{lift_mem, lift_struct, sim_lift};
use recant_syntax::ast::{ExprKind, MemOp, StmtKind};

/// The checker's reading and the lifted program of `path`.
fn both(path: &str) -> (Func, Lifted) {
    let text = arrays_ir();
    let sym = llvm_ir::defines(text)
        .into_iter()
        .find(|s| demangled(s) == path)
        .unwrap_or_else(|| panic!("no symbol for {path}"));
    let f = llvm_ir::read(text, &sym).unwrap_or_else(|e| panic!("{path}: {e}"));
    let l = recant_lift::lift(text, &sym).unwrap_or_else(|e| panic!("{path}: {e}"));
    (f, l)
}

/// The certificates of `l`: the scalar program's and `lift-mem`.
fn certificates(f: &Func, l: &Lifted, what: &str) -> Vec<Certificate> {
    let c = l.checked().expect("checked");
    let mut v = vec![
        lift_struct::certificate(f, l, what).unwrap_or_else(|e| panic!("{e}")),
        sim_lift::lift(f, l, what).unwrap_or_else(|e| panic!("{what}: {e}")),
        lift_mem::wrapper(f, l, what).unwrap_or_else(|e| panic!("{what}: {e}")),
    ];
    if let Ok(whole) = cert_lift::lift(f, &c, &Io::of(l), what) {
        v.push(whole);
    }
    v
}

const PATHS: [&str; 4] = [
    "arrays::chacha20::rounds",
    "arrays::accumulate",
    "arrays::mix",
    "arrays::bytes",
];

#[test]
#[ignore = "needs Z3: scripts/smt/setup.sh"]
fn lifted_array_kernels_are_certified() {
    let z3 = z3();
    for path in PATHS {
        let (f, l) = both(path);
        for c in certificates(&f, &l, path) {
            let v = prove(&z3, &c).unwrap_or_else(|e| panic!("{path}: {e}"));
            println!(
                "{path} {:?}: {:?} in {:.2} s, rlimit {}",
                c.claim, v.outcome, v.secs, v.rlimit
            );
            assert!(
                matches!(v.outcome, Outcome::Proved),
                "{path} {:?}: {:?}",
                c.claim,
                v.outcome
            );
        }
    }
}

/// `l` with the moves of procedure `proc` changed by `change` (each
/// statement's operator and address), the R-MIR lowered again: a lifter
/// that wrote them so.
fn moved(l: &Lifted, proc: &str, change: impl Fn(usize, &mut MemOp, &mut u32)) -> Lifted {
    let mut l = l.clone();
    let w = l.memory.as_mut().expect("arrays");
    let p = w
        .program
        .procs
        .iter_mut()
        .find(|p| p.name.text == proc)
        .expect("proc");
    for (k, s) in p.body.iter_mut().enumerate() {
        if let StmtKind::Mem { op, e, .. } = &mut s.kind
            && let ExprKind::Lit(a) = &mut e.kind
        {
            change(k, op, a);
        }
    }
    w.module = recant_mir::lower::lower(&w.program).expect("lowers");
    l
}

fn refuted(f: &Func, l: &Lifted, what: &str) {
    let c = lift_mem::wrapper(f, l, what).unwrap_or_else(|e| panic!("{what}: {e}"));
    let v = prove(&z3(), &c).expect("ran");
    assert!(
        matches!(v.outcome, Outcome::Refuted(_)),
        "{what}: {:?}",
        v.outcome
    );
}

/// The near misses of #360, each refuted by `lift-mem`: a store lifted as
/// MXOR (the result is never written back), an index one past the array
/// (the rounds' last word moved to `m[16]`, past `msize`; `mix`'s `a[3]`
/// to `m[4]`, which is `b[0]`), and a load from the wrong array (`mix`'s
/// `b[3]` read at `a`'s base).
#[test]
#[ignore = "needs Z3: scripts/smt/setup.sh"]
fn near_misses_of_the_moves_are_refuted() {
    let (f, l) = both("arrays::chacha20::rounds");
    refuted(
        &f,
        &moved(&l, STORE, |_, op, _| *op = MemOp::Xor),
        "store as MXOR",
    );
    let last = |a: &mut u32| {
        if *a == 15 {
            *a = 16;
        }
    };
    refuted(
        &f,
        &moved(&l, LOAD, |_, _, a| last(a)),
        "rounds load one past",
    );
    refuted(
        &f,
        &moved(&l, STORE, |_, _, a| last(a)),
        "rounds store one past",
    );
    let (f, l) = both("arrays::mix");
    let past = |_: usize, _: &mut MemOp, a: &mut u32| {
        if *a == 3 {
            *a = 4;
        }
    };
    refuted(&f, &moved(&l, STORE, past), "mix store one past");
    let wrong = |_: usize, _: &mut MemOp, a: &mut u32| {
        if *a == 7 {
            *a = 3;
        }
    };
    refuted(&f, &moved(&l, LOAD, wrong), "mix load from the wrong array");
}

/// A layout or shape that is not the checker's is refused before any
/// query: arrays swapped, a word's stored flag dropped, a module that is
/// not the lowering of its syntax tree.
#[test]
fn layouts_that_are_not_the_checkers_are_refused() {
    let (f, l) = both("arrays::mix");
    lift_mem::wrapper(&f, &l, "mix").expect("built");
    let mut swapped = l.clone();
    let m = &mut swapped.memory.as_mut().expect("arrays").memory;
    m.arrays.swap(0, 1);
    assert!(lift_mem::wrapper(&f, &swapped, "swapped").is_err());
    let mut dropped = l.clone();
    dropped.memory.as_mut().expect("arrays").memory.words[0].stored = false;
    assert!(lift_mem::wrapper(&f, &dropped, "dropped").is_err());
    let mut stale = moved(&l, LOAD, |_, op, _| *op = MemOp::Exch);
    stale.memory.as_mut().expect("arrays").module =
        l.memory.as_ref().expect("arrays").module.clone();
    assert!(lift_mem::wrapper(&f, &stale, "stale").is_err());
}

/// The module the backend compiles, the wrapped program, is certified
/// against its source: `lower-sim` of each procedure (`load_words`,
/// `store_words` and `main`, with the scalar body inline) against
/// recant-syntax's core terms of the wrapped syntax tree, the data memory
/// included.
#[test]
#[ignore = "needs Z3: scripts/smt/setup.sh"]
fn the_wrapped_programs_are_certified_against_their_source() {
    let z3 = z3();
    let mut paths: Vec<&str> = PATHS.to_vec();
    for (p, ..) in TABLE_RLIMITS {
        if !paths.contains(&p) {
            paths.push(p);
        }
    }
    for path in paths {
        let (_, l) = both(path);
        let w = l.memory.as_ref().expect("arrays");
        let t = recant_syntax::lower::lower(&w.program).expect("core terms");
        let c = recant_mir::wf::check(&w.module).expect("checked");
        for (name, target) in crate::support::targets(&c) {
            let what = format!("{path} wrapped {name}");
            let cert = recant_smt::sim_lower::lower_sim(&t, &c, target, &what)
                .unwrap_or_else(|e| panic!("{what}: {e}"));
            let v = prove(&z3, &cert).unwrap_or_else(|e| panic!("{what}: {e}"));
            println!(
                "{what} {:?}: {:?}, rlimit {}",
                cert.claim, v.outcome, v.rlimit
            );
            assert!(
                matches!(v.outcome, Outcome::Proved),
                "{what}: {:?}",
                v.outcome
            );
            // the table kernels' (#361) work ceilings (a cache hit reads 0)
            if let Some((.., limit)) = TABLE_RLIMITS
                .iter()
                .find(|(p, n, _)| *p == path && *n == name)
            {
                assert!(
                    v.rlimit <= *limit,
                    "{what}: rlimit {} past {limit}",
                    v.rlimit
                );
            }
        }
    }
}

/// The table kernels of #361 (`tests/certs/tables.rs`) in the `lower-sim`
/// check above, each procedure's rlimit ceiling: the measured rlimit on an
/// empty cache times 1.25, rounded up to two significant digits
/// (measured 73, 73, 6,544; 2,341, 225, 67,111).
const TABLE_RLIMITS: [(&str, &str, u64); 6] = [
    ("arrays::lookup", LOAD, 92),
    ("arrays::lookup", STORE, 92),
    ("arrays::lookup", "main", 8_200),
    ("arrays::crc32::update_block", LOAD, 3_000),
    ("arrays::crc32::update_block", STORE, 290),
    ("arrays::crc32::update_block", "main", 84_000),
];
