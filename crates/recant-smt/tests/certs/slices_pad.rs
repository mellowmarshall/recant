//! Power-of-two slice padding and masked slice loads (#773). A read-only
//! slice of `1 < cap <= 4,096` words reserves `cap.next_power_of_two()`
//! data-memory slots, and a load of it at offset 0 with a run-time index
//! masks by `slots - 1`, so the backend drops its bounds guard. The lifter
//! and the checker agree on each slice's flag (`lift-mem`) and each load's
//! mask (`lift-struct`); the bounds premise stays at the exact capacity.
//!
//! Tier 1 reads `crc32::checksum` (RV32IM, cap 43, 64 slots) with zero
//! guard stubs, refuses forged masks (`& 31`, `& 127`) and a tampered
//! slice flag, checks that constant-index slice loads stay unmasked while
//! run-time ones mask (`adler32`), that cap 1 stays unmasked, and that
//! caps 4,096 and 8,192 mask while 4,097 does not. Tier 3 proves the
//! padded `crc32::checksum` through every lift certificate, `lift-trips`
//! and both backend simulation certificates (its loop is past the
//! unrolling `backend` and `backend-back` encodings), refutes the
//! narrowed mask, and proves the `adler32` and cap-1 lifts (`crc32_rv32`
//! refutes an out-of-bounds read at index 43 inside the 64 padded slots).

use crate::crc32_rv32::{CAP, SLOTS, both, rv32_ir};
use crate::slices::both_with;
use crate::slices_ptr::unrolled_func;
use crate::support::{arrays_ir, prove, suite, z3};
use recant_backend::compile_mem;
use recant_lift::Lifted;
use recant_mir::wf;
use recant_smt::backend_cert::{self, BackendError};
use recant_smt::cert::{Certificate, Outcome};
use recant_smt::llvm_ir::{Arg, Func, Kind};
use recant_smt::{cert_split, lift_mem, lift_struct, lift_trips, sim_backend, sim_lift};
use recant_syntax::ast::{BinOp, Expr, ExprKind, Stmt, StmtKind};

/// Apply `f` to every `Mem` statement's address (not a literal one)
/// in `body`, its branches and its loops.
fn each_addr(body: &mut [Stmt], f: &mut dyn FnMut(&mut Expr)) {
    for s in body {
        match &mut s.kind {
            StmtKind::Mem { e, .. } if !matches!(e.kind, ExprKind::Lit(_)) => f(e),
            StmtKind::If { t, f: e, .. } => {
                each_addr(t, f);
                each_addr(e, f);
            }
            StmtKind::Loop { b, r, .. } => {
                each_addr(b, f);
                each_addr(r, f);
            }
            _ => {}
        }
    }
}

/// Apply `f` to every literal `k` of an `x & k` in `e`.
fn each_mask(e: &mut Expr, f: &mut dyn FnMut(&mut u32)) {
    if let ExprKind::Bin(op, a, b) = &mut e.kind {
        if *op == BinOp::And
            && let ExprKind::Lit(k) = &mut b.kind
        {
            f(k);
        }
        each_mask(a, f);
        each_mask(b, f);
    }
}

/// The masks of the wrapped program's run-time memory addresses.
fn masks(l: &Lifted) -> Vec<u32> {
    let mut w = l.memory.clone().expect("wrapped");
    let mut out = Vec::new();
    for p in &mut w.program.procs {
        each_addr(&mut p.body, &mut |e| each_mask(e, &mut |k| out.push(*k)));
    }
    out
}

/// `l` with every address mask `from` replaced by `to`, in both the
/// scalar and the wrapped program.
fn forge_mask(l: &Lifted, from: u32, to: u32) -> Lifted {
    let mut l = l.clone();
    let mut swap = |e: &mut Expr| {
        each_mask(e, &mut |k| {
            if *k == from {
                *k = to;
            }
        })
    };
    for p in &mut l.program.procs {
        each_addr(&mut p.body, &mut swap);
    }
    l.module = recant_mir::lower::lower(&l.program).expect("lowers");
    let w = l.memory.as_mut().expect("wrapped");
    for p in &mut w.program.procs {
        each_addr(&mut p.body, &mut swap);
    }
    w.module = recant_mir::lower::lower(&w.program).expect("lowers");
    l
}

/// The bounds-guard stubs of `l`'s wrapped program.
fn stubs(l: &Lifted) -> usize {
    let w = l.memory.as_ref().expect("wrapped");
    let c = wf::check(&w.module).expect("checked");
    compile_mem(&c, w.msize()).expect("compiles").stubs().len()
}

/// The offset-0 loads of array 0 in `f`: (constant index, run-time index).
fn slice_loads(f: &Func) -> (usize, usize) {
    let mut n = (0, 0);
    for i in f.blocks.iter().flat_map(|b| &b.insts) {
        if let Kind::Load {
            array: 0,
            off: 0,
            idx,
            ..
        } = &i.kind
        {
            match idx {
                Arg::Int(_) => n.0 += 1,
                _ => n.1 += 1,
            }
        }
    }
    n
}

#[test]
fn crc32_checksum_pads_its_slice_and_refuses_forged_masks_and_flags() {
    let (f, l) = both(rv32_ir(), CAP);
    let fm = f.memory.as_ref().expect("mem");
    let a = &fm.arrays[0];
    assert!(a.slice, "the checker reads a slice");
    assert_eq!((a.len(), a.slot_len(), fm.msize), (CAP, Some(SLOTS), SLOTS));
    let w = l.memory.as_ref().expect("wrapped");
    assert!(w.memory.arrays[0].slice, "the lifter places a slice");
    assert_eq!(w.msize(), SLOTS);
    // the load's length (its bounds premise) stays the exact capacity
    for i in f.blocks.iter().flat_map(|b| &b.insts) {
        if let Kind::Load { len, .. } = i.kind {
            assert_eq!(len, CAP);
        }
    }
    // one direct load per byte (#777): no bracket to open and close
    assert_eq!(masks(&l), vec![SLOTS - 1], "the direct load");
    assert_eq!(stubs(&l), 0, "no bounds-guard stubs");
    lift_struct::check(&f, &l).expect("lift-struct");
    lift_mem::wrapper(&f, &l, "crc32@43").expect("lift-mem");

    // a narrowed mask reads index 32 at 0; a widened one leaves msize
    let narrow = forge_mask(&l, SLOTS - 1, 31);
    let e = lift_struct::check(&f, &narrow).expect_err("& 31 refused");
    assert!(e.contains("not its rule load's instance"), "{e}");
    let wide = forge_mask(&l, SLOTS - 1, 127);
    let e = lift_struct::check(&f, &wide).expect_err("& 127 refused");
    assert!(e.contains("not its rule load's instance"), "{e}");
    assert!(stubs(&wide) > 0, "& 127 passes msize 64 and keeps guards");

    // a lifter that does not mark the slice is not the checker's layout
    let mut flag = l.clone();
    flag.memory.as_mut().expect("wrapped").memory.arrays[0].slice = false;
    let e = lift_mem::wrapper(&f, &flag, "flag").expect_err("lift-mem refuses");
    assert!(e.to_string().contains("is not the checker's"), "{e}");
}

#[test]
fn slice_loads_mask_only_at_offset_0_with_a_run_time_index() {
    // `adler32::checksum` reads its first word at the constant index 0
    // and the others at a run-time index: lifter and checker agree that
    // only the run-time loads mask (`lift-struct`), at 4 and 16 slots
    let mut mixed = 0;
    for cap in [3u32, 9] {
        for func in ["update", "checksum"] {
            let path = format!("suite::adler32::{func}");
            let (f, l) = both_with(suite::ir(), &path, &[("data.0", cap)]);
            let slots = cap.next_power_of_two();
            assert_eq!(f.memory.as_ref().expect("mem").msize, slots);
            let (konst, run) = slice_loads(&unrolled_func(&f, &l.unrolled));
            assert!(run > 0, "{path}@{cap}: a run-time slice load");
            mixed += usize::from(konst > 0);
            // each masked address is a run-time load's; `lift-struct`
            // below checks every load's mask against the checker's
            let ms = masks(&l);
            assert!(!ms.is_empty(), "{path}@{cap}: a masked load");
            assert!(ms.iter().all(|&m| m == slots - 1), "{path}@{cap}: {ms:?}");
            assert_eq!(stubs(&l), 0, "{path}@{cap}: no guard stubs");
            lift_struct::check(&f, &l).unwrap_or_else(|e| panic!("{path}@{cap}: {e}"));
            lift_mem::wrapper(&f, &l, &path).expect("lift-mem");
        }
    }
    assert!(
        mixed > 0,
        "a constant-index slice load beside run-time ones"
    );

    // cap 1: one slot, no mask
    let path = "arrays::crc32::checksum";
    let (f, l) = both_with(arrays_ir(), path, &[("data.0", 1)]);
    assert_eq!(f.memory.as_ref().expect("mem").msize, 1);
    assert!(masks(&l).is_empty(), "cap 1 is unmasked");
    lift_struct::check(&f, &l).expect("cap 1 lift-struct");
    lift_mem::wrapper(&f, &l, path).expect("cap 1 lift-mem");

    // past MAX_SLICE_PAD_SLOTS (4,096) a slice keeps its exact length:
    // 4,097 is unmasked, while 4,096 and 8,192 are already powers of two
    for (cap, mask) in [(4_096u32, Some(4_095)), (4_097, None), (8_192, Some(8_191))] {
        let (f, l) = both(rv32_ir(), cap);
        let a = &f.memory.as_ref().expect("mem").arrays[0];
        assert_eq!(a.slot_len(), Some(cap), "cap {cap}");
        let want: Vec<u32> = mask.into_iter().collect();
        assert_eq!(masks(&l), want, "cap {cap}");
        lift_struct::check(&f, &l).unwrap_or_else(|e| panic!("cap {cap}: {e}"));
        lift_mem::wrapper(&f, &l, "crc32").expect("lift-mem");
    }
}

/// Prove each certificate of `certs`, labelled.
fn all_proved(z3: &recant_smt::solver::Z3, certs: &[(String, Certificate)]) {
    let verdicts = recant_smt::cert_par::each(certs, |(label, c)| {
        let v = prove(z3, c).expect("z3");
        println!(
            "{label}: {:?} rlimit {} in {:.2}s",
            v.outcome, v.rlimit, v.secs
        );
        (label.clone(), v.outcome)
    });
    for (label, outcome) in verdicts {
        assert_eq!(outcome, Outcome::Proved, "{label}");
    }
}

/// `lift-mem`, `lift-sim` and every `lift-struct` lemma of `(f, l)`.
fn lift_certs(f: &Func, l: &Lifted, tag: &str) -> Vec<(String, Certificate)> {
    let mut certs = vec![
        (
            format!("{tag} lift-mem"),
            lift_mem::wrapper(f, l, tag).expect("lift-mem"),
        ),
        (
            format!("{tag} lift-sim"),
            sim_lift::lift(f, l, tag).expect("lift-sim"),
        ),
    ];
    for lem in lift_struct::check(f, l).expect("lift-struct").lemmas {
        certs.push((format!("{tag} {}", lem.name), lem));
    }
    certs
}

#[test]
#[ignore = "needs Z3: scripts/smt/setup.sh"]
fn padded_crc32_checksum_is_certified_and_a_narrowed_mask_refuted() {
    let z3 = z3();
    let (f, l) = both(rv32_ir(), CAP);
    let tag = "crc32@43 padded";
    let mut certs = lift_certs(&f, &l, tag);
    let w = l.memory.as_ref().expect("wrapped");
    let c = wf::check(&w.module).expect("checked");
    let p = compile_mem(&c, w.msize()).expect("compiles");
    assert!(p.stubs().is_empty(), "no bounds-guard stubs");
    // the loop: the unrolling `backend` encoding refuses it and
    // `backend-back` passes its step bound, so the two simulation
    // certificates stand for the backend (as for every looping lift)
    let e = backend_cert::backend(&c, &p, tag).expect_err("a loop");
    assert!(matches!(e, BackendError::Rmir(_)), "{e:?}");
    let e = backend_cert::backend_back(&p, tag).expect_err("too long");
    assert!(matches!(e, BackendError::Pisa(_)), "{e:?}");
    let back = format!("{tag} back");
    certs.extend([
        (
            format!("{tag} backend-sim"),
            sim_backend::backend(&c, &p, tag).expect("backend-sim"),
        ),
        (
            format!("{tag} backend-back-sim"),
            sim_backend::backend_back(&c, &p, &back).expect("backend-back-sim"),
        ),
    ]);
    all_proved(&z3, &certs);
    let stated = lift_trips::stated(&l).expect("stated");
    let (v, _) = lift_trips::prove(&z3, &f, &l, &stated, 0, tag).expect("z3");
    assert_eq!(v.outcome, Outcome::Proved, "lift-trips");

    // `& 31` reads word 0 for index 32 of a 43-word slice
    let narrow = forge_mask(&l, SLOTS - 1, 31);
    let c = sim_lift::lift(&f, &narrow, "crc32@43 & 31").expect("lift-sim");
    let v = prove(&z3, &c).expect("z3");
    assert!(matches!(v.outcome, Outcome::Refuted(_)), "{:?}", v.outcome);
}

#[test]
#[ignore = "needs Z3: scripts/smt/setup.sh"]
fn padded_slices_with_constant_index_loads_and_cap_1_are_certified() {
    let z3 = z3();
    let mut certs = Vec::new();
    for func in ["update", "checksum"] {
        let path = format!("suite::adler32::{func}");
        let (f, l) = both_with(suite::ir(), &path, &[("data.0", 3)]);
        assert_eq!(stubs(&l), 0, "{path}@3: no guard stubs");
        let tag = format!("{path}@3");
        // lift-sim's `urem` chains split (#548), as in `slices_ptr`
        let c_sim = sim_lift::lift(&f, &l, &tag).expect("lift-sim");
        let v = cert_split::prove(&z3, &c_sim).expect("z3");
        assert_eq!(v.outcome, Outcome::Proved, "{tag} lift-sim");
        certs.push((
            format!("{tag} lift-mem"),
            lift_mem::wrapper(&f, &l, &tag).expect("lift-mem"),
        ));
        for lem in lift_struct::check(&f, &l).expect("lift-struct").lemmas {
            certs.push((format!("{tag} {}", lem.name), lem));
        }
    }
    let path = "arrays::crc32::checksum";
    let (f, l) = both_with(arrays_ir(), path, &[("data.0", 1)]);
    certs.extend(lift_certs(&f, &l, &format!("{path}@1")));
    all_proved(&z3, &certs);
}
