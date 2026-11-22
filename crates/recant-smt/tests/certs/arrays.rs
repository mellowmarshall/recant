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
use recant_smt::cert::{Certificate, Outcome};
use recant_smt::cert_lift::{self, Io};
use recant_smt::llvm_ir::{self, Func};
use recant_smt::{lift_mem, lift_struct, sim_lift};
use recant_syntax::ast::{ExprKind, MemOp, StmtKind};
use recant_syntax::check::MAIN;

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

const PATHS: [&str; 5] = [
    "arrays::chacha20::rounds",
    "arrays::accumulate",
    "arrays::mix",
    "arrays::bytes",
    "arrays::aes128::sub_bytes_table",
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

/// `l` with the inline load moves (`load == true`) or store moves
/// (`load == false`, whether classic suffix or `#685` store-through `EXCH`
/// slots inside `stream`) of wrapped `main` changed by `change` (each
/// statement's operator and address), the R-MIR lowered again: a lifter that
/// wrote them so.
fn moved(l: &Lifted, load: bool, change: impl Fn(usize, &mut MemOp, &mut u32)) -> Lifted {
    let mut l = l.clone();
    let core_len = l
        .program
        .procs
        .iter()
        .find(|p| p.name.text == MAIN)
        .expect("scalar main")
        .body
        .len();
    let n_out = l.outputs.len();
    let l_vars = l.program.vars.len();
    let w = l.memory.as_mut().expect("arrays");
    let load_len = w.memory.words.len();
    let save_len = w.memory.words.iter().filter(|x| x.stored).count();
    let store_through = w.program.vars.len() < l_vars;
    let p = w
        .program
        .procs
        .iter_mut()
        .find(|p| p.name.text == MAIN)
        .expect("main");
    let idxs: Vec<usize> = match (load, store_through) {
        (true, _) => (0..load_len).collect(),
        (false, false) => (p.body.len() - save_len..p.body.len()).collect(),
        (false, true) => {
            let rets = n_out - save_len;
            let c_len = (core_len - n_out) / 2;
            let stream_start = load_len + c_len + rets;
            (0..save_len).map(|k| stream_start + 2 * k + 1).collect()
        }
    };
    let mut visited = 0usize;
    for (k, idx) in idxs.iter().copied().enumerate() {
        if let StmtKind::Mem { op, e, .. } = &mut p.body[idx].kind
            && let ExprKind::Lit(a) = &mut e.kind
        {
            change(k, op, a);
            visited += 1;
        }
    }
    assert_eq!(visited, idxs.len(), "every move slot must be a literal Mem");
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

/// The near misses of #360 and #685, each refuted by `lift-mem`: a store
/// lifted as MXOR (the result is never written back), an index one past the
/// array (the rounds' last word moved to `m[16]`, past `msize`; `mix`'s
/// `a[3]` to `m[4]`, which is `b[0]`; AES's last state word into `SBOX[0]`),
/// a duplicate store-through address, a dirty scratch copy, and a load from
/// the wrong array (`mix`'s `b[3]` read at `a`'s base).
#[test]
#[ignore = "needs Z3: scripts/smt/setup.sh"]
fn near_misses_of_the_moves_are_refuted() {
    let (f, l) = both("arrays::chacha20::rounds");
    refuted(
        &f,
        &moved(&l, false, |_, op, _| *op = MemOp::Xor),
        "store as MXOR",
    );
    let last = |a: &mut u32| {
        if *a == 15 {
            *a = 16;
        }
    };
    refuted(
        &f,
        &moved(&l, true, |_, _, a| last(a)),
        "rounds load one past",
    );
    refuted(
        &f,
        &moved(&l, false, |_, _, a| last(a)),
        "rounds store one past",
    );
    refuted(
        &f,
        &moved(&l, false, |k, _, a| {
            if k == 1 {
                *a = 0;
            }
        }),
        "rounds duplicate store-through address",
    );
    let (f, l) = both("arrays::mix");
    let past = |_: usize, _: &mut MemOp, a: &mut u32| {
        if *a == 3 {
            *a = 4;
        }
    };
    refuted(&f, &moved(&l, false, past), "mix store one past");
    let wrong = |_: usize, _: &mut MemOp, a: &mut u32| {
        if *a == 7 {
            *a = 3;
        }
    };
    refuted(&f, &moved(&l, true, wrong), "mix load from the wrong array");
    // Mutating the first stream copy's RHS leaves a wrong stored word.
    let mut wrong_copy = l.clone();
    {
        let core_len = wrong_copy.program.procs[0].body.len();
        let n_out = wrong_copy.outputs.len();
        let w = wrong_copy.memory.as_mut().expect("arrays");
        let load_len = w.memory.words.len();
        let save_len = w.memory.words.iter().filter(|x| x.stored).count();
        let rets = n_out - save_len;
        let stream_start = load_len + (core_len - n_out) / 2 + rets;
        let StmtKind::Update { e, .. } = &mut w.program.procs[0].body[stream_start].kind else {
            panic!("expected stream update");
        };
        e.kind = ExprKind::Lit(1);
        w.module = recant_mir::lower::lower(&w.program).expect("lowers");
    }
    refuted(&f, &wrong_copy, "mix wrong stream copy expression");

    // Store-through with table MXOR loads: swapping into SBOX[0] (address 16)
    // clobbers the table and is refuted by Z3.
    let (f, l) = both("arrays::aes128::sub_bytes_table");
    refuted(
        &f,
        &moved(&l, false, |_, op, _| *op = MemOp::Xor),
        "aes store-through as MXOR",
    );
    refuted(
        &f,
        &moved(&l, false, |_, _, a| {
            if *a == 15 {
                *a = 16;
            }
        }),
        "aes store-through clobbering SBOX[0]",
    );
}

/// A layout or shape that is not the checker's is refused before any
/// query: arrays swapped, a word's stored flag dropped, a module that is
/// not the lowering of its syntax tree, a non-`Mem` statement (`Skip` or
/// `Park`) in the load prefix, store suffix (classic), or store-through
/// stream, an extra or missing move, an extra variable kept in store-through,
/// a mutated `inv(C)`, a `Mem` or `Call` in `C`/`inv(C)`, a stored output
/// mentioned in `inv(C)`, or an extra procedure.
#[test]
fn layouts_that_are_not_the_checkers_are_refused() {
    let relower = |mut mutated: Lifted, edit: &dyn Fn(&mut recant_syntax::ast::Program)| {
        let w = mutated.memory.as_mut().expect("arrays");
        edit(&mut w.program);
        w.module = recant_mir::lower::lower(&w.program).expect("lowers");
        mutated
    };

    // Classic wrapper shape refusals (`arrays::accumulate` has 1 stored word).
    let (fa, la) = both("arrays::accumulate");
    lift_mem::wrapper(&fa, &la, "accumulate").expect("classic built");
    let bad_classic_suffix = relower(la.clone(), &|p| {
        p.procs[0].body.last_mut().expect("suffix").kind = StmtKind::Skip;
    });
    assert!(lift_mem::wrapper(&fa, &bad_classic_suffix, "classic_skip_suffix").is_err());
    let park_classic_suffix = relower(la.clone(), &|p| {
        let x = p.vars[0].clone();
        p.procs[0].body.last_mut().expect("suffix").kind = StmtKind::Park { z: false, x };
    });
    assert!(lift_mem::wrapper(&fa, &park_classic_suffix, "classic_park_suffix").is_err());

    // Store-through wrapper shape refusals (`arrays::mix` has 2 stored words).
    let (f, l) = both("arrays::mix");
    lift_mem::wrapper(&f, &l, "mix").expect("built");
    let mut swapped = l.clone();
    let m = &mut swapped.memory.as_mut().expect("arrays").memory;
    m.arrays.swap(0, 1);
    assert!(lift_mem::wrapper(&f, &swapped, "swapped").is_err());
    let mut dropped = l.clone();
    dropped.memory.as_mut().expect("arrays").memory.words[0].stored = false;
    assert!(lift_mem::wrapper(&f, &dropped, "dropped").is_err());
    let mut stale = moved(&l, true, |_, op, _| *op = MemOp::Exch);
    stale.memory.as_mut().expect("arrays").module =
        l.memory.as_ref().expect("arrays").module.clone();
    assert!(lift_mem::wrapper(&f, &stale, "stale").is_err());

    // Non-Mem `Skip` in load prefix and mutated `inv(C)` tail.
    let bad_prefix = relower(l.clone(), &|p| {
        p.procs[0].body[0].kind = StmtKind::Skip;
    });
    assert!(lift_mem::wrapper(&f, &bad_prefix, "bad_prefix").is_err());
    let bad_inv_tail = relower(l.clone(), &|p| {
        p.procs[0].body.last_mut().expect("inv tail").kind = StmtKind::Skip;
    });
    assert!(lift_mem::wrapper(&f, &bad_inv_tail, "bad_inv_tail").is_err());

    // `Park` in load prefix and inside store-through `stream`.
    let core_len = l.program.procs[0].body.len();
    let n_out = l.outputs.len();
    let w = l.memory.as_ref().expect("arrays");
    let load_len = w.memory.words.len();
    let save_len = w.memory.words.iter().filter(|x| x.stored).count();
    let stream_start = load_len + (core_len - n_out) / 2 + (n_out - save_len);
    let park_prefix = relower(l.clone(), &|p| {
        let x = p.vars[0].clone();
        p.procs[0].body[0].kind = StmtKind::Park { z: false, x };
    });
    assert!(lift_mem::wrapper(&f, &park_prefix, "park_prefix").is_err());
    let park_stream = relower(l.clone(), &|p| {
        let x = p.vars[0].clone();
        p.procs[0].body[stream_start].kind = StmtKind::Park { z: false, x };
    });
    assert!(lift_mem::wrapper(&f, &park_stream, "park_stream").is_err());
    let swap_stream = relower(l.clone(), &|p| {
        let (a, b) = (p.vars[0].clone(), p.vars[1].clone());
        p.procs[0].body[stream_start].kind = StmtKind::Swap(a, b);
    });
    assert!(lift_mem::wrapper(&f, &swap_stream, "swap_stream").is_err());

    // Extra variable restored in `w.program.vars`.
    let extra_var = relower(l.clone(), &|p| {
        p.vars.push(recant_syntax::ast::Name {
            text: "extra_var".to_string(),
            span: recant_syntax::span::Span::default(),
        });
    });
    assert!(lift_mem::wrapper(&f, &extra_var, "extra_var").is_err());

    // `Mem` or stored-output mention inserted into both scalar and wrapped `inv(C)`.
    let mut mem_in_inv = l.clone();
    {
        let mem_stmt = recant_syntax::ast::Stmt {
            kind: StmtKind::Mem {
                op: MemOp::Xor,
                x: mem_in_inv.program.vars[0].clone(),
                e: recant_syntax::ast::Expr {
                    kind: ExprKind::Lit(0),
                    span: recant_syntax::span::Span::default(),
                },
            },
            span: recant_syntax::span::Span::default(),
        };
        mem_in_inv.program.procs[0].body.push(mem_stmt.clone());
        mem_in_inv.program.procs[0].body.insert(0, mem_stmt.clone());
        mem_in_inv.module = recant_mir::lower::lower(&mem_in_inv.program).expect("lowers");
        let wm = mem_in_inv.memory.as_mut().expect("arrays");
        wm.program.procs[0].body.push(mem_stmt.clone());
        wm.program.procs[0].body.insert(load_len, mem_stmt);
        wm.module = recant_mir::lower::lower(&wm.program).expect("lowers");
    }
    assert!(lift_mem::wrapper(&f, &mem_in_inv, "mem_in_inv").is_err());

    let mut mention_in_inv = l.clone();
    {
        let scratch = mention_in_inv.program.vars[mention_in_inv.outputs[1]].clone();
        let touch = recant_syntax::ast::Stmt {
            kind: StmtKind::Update {
                op: recant_syntax::ast::UpdateOp::Xor,
                x: scratch,
                e: recant_syntax::ast::Expr {
                    kind: ExprKind::Lit(0),
                    span: recant_syntax::span::Span::default(),
                },
            },
            span: recant_syntax::span::Span::default(),
        };
        mention_in_inv.program.procs[0].body.push(touch.clone());
        mention_in_inv.program.procs[0]
            .body
            .insert(0, touch.clone());
        mention_in_inv.module = recant_mir::lower::lower(&mention_in_inv.program).expect("lowers");
        let wm = mention_in_inv.memory.as_mut().expect("arrays");
        wm.program.procs[0].body.push(touch.clone());
        wm.program.procs[0].body.insert(load_len, touch);
        wm.module = recant_mir::lower::lower(&wm.program).expect("lowers");
    }
    assert!(lift_mem::wrapper(&f, &mention_in_inv, "mention_in_inv").is_err());

    // `EXCH` in `copy_rets` (mutating memory before `<stream>`) is refused.
    let mut exch_in_copy_rets = l.clone();
    {
        let c_len = (core_len - n_out) / 2;
        let ret_exch = recant_syntax::ast::Stmt {
            kind: StmtKind::Mem {
                op: MemOp::Exch,
                x: exch_in_copy_rets.program.vars[exch_in_copy_rets.outputs[0]].clone(),
                e: recant_syntax::ast::Expr {
                    kind: ExprKind::Lit(0),
                    span: recant_syntax::span::Span::default(),
                },
            },
            span: recant_syntax::span::Span::default(),
        };
        exch_in_copy_rets.program.procs[0].body[c_len] = ret_exch.clone();
        exch_in_copy_rets.module =
            recant_mir::lower::lower(&exch_in_copy_rets.program).expect("lowers");
        let wm = exch_in_copy_rets.memory.as_mut().expect("arrays");
        wm.program.procs[0].body[load_len + c_len] = ret_exch;
        wm.module = recant_mir::lower::lower(&wm.program).expect("lowers");
    }
    assert!(lift_mem::wrapper(&f, &exch_in_copy_rets, "exch_in_copy_rets").is_err());

    // Extra or missing move (wrong total body length).
    let extra_move = relower(l.clone(), &|p| {
        let first = p.procs[0].body[0].clone();
        p.procs[0].body.insert(0, first);
    });
    assert!(lift_mem::wrapper(&f, &extra_move, "extra_move").is_err());
    let missing_move = relower(l.clone(), &|p| {
        p.procs[0].body.pop();
    });
    assert!(lift_mem::wrapper(&f, &missing_move, "missing_move").is_err());

    // Extra procedure alongside `main`.
    let extra_proc = relower(l.clone(), &|p| {
        p.procs.push(recant_syntax::ast::Procedure {
            name: recant_syntax::ast::Name {
                text: "extra".to_string(),
                span: recant_syntax::span::Span::default(),
            },
            body: vec![],
            span: recant_syntax::span::Span::default(),
        });
    });
    assert!(lift_mem::wrapper(&f, &extra_proc, "extra_proc").is_err());
}

/// The module the backend compiles, the wrapped program, is certified
/// against its source: `lower-sim` of `main` (with the load moves, scalar
/// body, and store moves inline) against recant-syntax's core terms of the
/// wrapped syntax tree, the data memory included.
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
/// check above, `main`'s rlimit ceiling (load and store moves are inlined
/// into `main`, #679; narrow XOR in place, #682; forwarded read-only return
/// load, #683): the measured rlimit on an empty cache times 1.25, rounded up
/// to two significant digits (measured 1,457; 67,531).
const TABLE_RLIMITS: [(&str, &str, u64); 2] = [
    ("arrays::lookup", MAIN, 1_900),
    ("arrays::crc32::update_block", MAIN, 85_000),
];
