//! Stores at a run-time index (#387, `recant_lift::store`) on
//! hand-written IR in rustc's form: a store, read-modify-writes with a
//! load after a store of the same word, a store outside the block that
//! returns, and one behind a declared `noalias` scope, each run with its
//! data memory on the R-MIR interpreter and the backend, forward and
//! backward, against a model; a store before and after a loop (#423) on
//! the interpreter; the read-modify-write forms (#432) of 8, 16 and 32
//! bits on both machines, both ways; and each store rule's near miss refused
//! by name. The checker's twins are in recant-smt `tests/certs/stores.rs`.

use crate::stores_ir;

use recant_backend::exec::Outcome;
use recant_emu::machine::Dir as EmuDir;
use recant_lift::wrap::FUEL;
use recant_lift::{Error, Lifted};
use recant_mir::interp::run;
use recant_mir::ir::Dir;
use stores_ir::{
    RMW_FORMS, at, branch_ir, global_fixed_store_ir, global_store_ir, looped_ir, mixed_ir,
    poison_ir, put_ir, rmw_ir, scoped_ir, store_fn, update_ir,
};

fn lifted(ir: &str) -> Lifted {
    recant_lift::lift(ir, "f").unwrap_or_else(|e| panic!("{e}"))
}

/// The forward run of `l`'s wrapped program from `i`, `v` and the data
/// memory `mem` (`t`, `u`, the shadow of `t`) must end with `t` replaced
/// by `want` and every other data word as it was; the backward run from
/// that end gives the start back. On the interpreter and the backend.
fn check(l: &Lifted, (i, v): (u32, u32), mem: &[u32], want: &[u32; 8]) {
    let w = l.memory.as_ref().expect("the data memory");
    assert_eq!((w.msize(), w.memory.arrays[0].shadow), (24, Some(16)));
    let mut start = w.store(l, &[i, v]);
    start.extend_from_slice(mem);
    let c = recant_mir::wf::check(&w.module).expect("checked");
    let end = run(&c, Dir::Forward, FUEL, 64, &start).expect("runs");
    let vars = w.module.vars.len();
    let mut data = mem.to_vec();
    data[..8].copy_from_slice(want);
    assert_eq!(&end[vars..], &data[..], "i {i} v {v}");
    assert_eq!(run(&c, Dir::Backward, FUEL, 64, &end), Ok(start.clone()));
    let b = recant_backend::compile_mem(&c, w.msize()).expect("compiles");
    for (from, to, dir) in [
        (&start, &end, EmuDir::Forward),
        (&end, &start, EmuDir::Backward),
    ] {
        match b.run(b.load(from, dir), 1_000_000) {
            Outcome::Done(m) => assert_eq!(&m, to, "{dir:?}"),
            o => panic!("{dir:?}: {o:?}"),
        }
    }
}

/// The inputs: `(i, v)` pairs that hit every word, and a data memory
/// (`t`, `u`, garbage in the shadow).
fn inputs() -> (Vec<(u32, u32)>, Vec<u32>) {
    let pairs = (0..16)
        .map(|k| (k * 9 + (k >> 2), 0x0101_0101 * k))
        .collect();
    let mem = (0..24)
        .map(|k: u32| k.wrapping_mul(0x9e37_79b9) ^ 0x55)
        .collect();
    (pairs, mem)
}

/// A store before and after a loop (`looped_ir`, of `u32` and of `u16`
/// words) runs as its model on the interpreter, forward and backward:
/// `t[i & 7] = v`, `i` passes of a loop, `t[(i >> 3) & 7] = v`.
#[test]
fn stores_around_a_loop_run_as_their_model() {
    for (narrow, v) in [(false, 0xdead_beef), (true, 0xbeef)] {
        let l = lifted(&looped_ir(narrow));
        assert_eq!(l.headers.len(), 1);
        let w = l.memory.as_ref().expect("the data memory");
        assert_eq!((w.msize(), w.memory.arrays[0].shadow), (16, Some(8)));
        let c = recant_mir::wf::check(&w.module).expect("checked");
        let vars = w.module.vars.len();
        for i in [1, 7, 9, 26, 63] {
            let mem: Vec<u32> = (0..16u32).map(|k| (k * 0x111) & 0x7fff).collect();
            let mut start = w.store(&l, &[i, v]);
            start.extend_from_slice(&mem);
            let end = run(&c, Dir::Forward, FUEL, 64, &start).expect("runs");
            let mut want = mem.clone();
            want[(i & 7) as usize] = v;
            want[((i >> 3) & 7) as usize] = v;
            assert_eq!(&end[vars..], &want[..], "i {i}");
            assert_eq!(run(&c, Dir::Backward, FUEL, 64, &end), Ok(start.clone()));
        }
    }
}

/// Each store form runs as its model: `t[i & 7] = v`; the updates (a
/// load after a store of the same word); the store on one arm of a
/// branch; and the updates behind a declared `noalias` scope, which both
/// readers drop.
#[test]
fn run_time_stores_run_as_their_models() {
    let put = lifted(&put_ir(7));
    let update = lifted(&update_ir());
    let branch = lifted(&branch_ir());
    let scoped = lifted(&scoped_ir());
    let poisoned = lifted(&poison_ir(true, false));
    let (pairs, mem) = inputs();
    for (i, v) in pairs {
        let t: [u32; 8] = mem[..8].try_into().expect("8");
        let k = (i & 7) as usize;
        let mut want = t;
        want[k] = v;
        check(&put, (i, v), &mem, &want);
        if v != 0 {
            check(&branch, (i, v), &mem, &want);
        } else {
            check(&branch, (i, v), &mem, &t);
        }
        let mut want = t;
        want[k] = (want[k] ^ mem[9]).wrapping_add(v);
        want[((i >> 3) & 7) as usize] = want[k];
        check(&update, (i, v), &mem, &want);
        check(&scoped, (i, v), &mem, &want);
        let mut want = t;
        want[k] = v.wrapping_add(mem[8]);
        want[((i >> 3) & 7) as usize] = v;
        check(&poisoned, (i, v), &mem, &want);
    }
}

/// Each read-modify-write form (`rmw_ir`: `t[i & 7] += c` of 8, 16 and 32
/// bits, `c` a constant or `v`) lifts with one carrier and no history word
/// (3 statements at 32 bits, 5 rotate/add/rotate statements at 8 and 16 bits,
/// #482); with a second use of the load, as a load and a store with its
/// history word. Each runs as its model on the
/// interpreter and the backend, forward and backward, with sums that
/// wrap at `2^w`.
#[test]
fn read_modify_writes_run_as_their_models() {
    for (w, k, twice) in RMW_FORMS {
        let l = lifted(&rmw_ir(w, k, twice));

        let what = format!("{w} {k:?} {twice}: {:?}", l.program);
        let carriers = l
            .roles
            .iter()
            .filter(|r| **r == recant_lift::walk::Role::Carrier);
        let one = !twice;
        assert_eq!(carriers.count(), usize::from(one), "{what}");
        // each direction: the fill, then two exchanges for the
        // read-modify-write, else one per store
        let stores = if one { 2 } else { 1 + usize::from(twice) };
        assert_eq!(
            crate::support::memory_ops(&l.program, recant_ast::ast::MemOp::Exch),
            2 * (8 + stores),
            "{what}"
        );
        // a load (MXOR) of the word, unless one read-modify-write
        use recant_ast::ast::{BinOp, ExprKind, MemOp};
        let loads_shadow = crate::support::memory_addresses(&l.program, MemOp::Xor)
            .iter()
            .any(|e| {
                matches!(&e.kind, ExprKind::Bin(BinOp::Add, base, _)
                    if base.kind == ExprKind::Lit(8))
            });
        assert_eq!(loads_shadow, !one, "{what}");
        let wm = l.memory.as_ref().expect("the data memory");
        assert_eq!((wm.msize(), wm.memory.arrays[0].shadow), (16, Some(8)));
        let c = recant_mir::wf::check(&wm.module).expect("checked");
        let b = recant_backend::compile_mem(&c, wm.msize()).expect("compiles");
        let vars = wm.module.vars.len();
        let mask = recant_lift::ops::mask(w);
        for (i, v) in [(0, 1), (13, 0xffff_ffff), (58, 0x8000_0001), (63, 7)] {
            let v = v & mask;
            let t: Vec<u32> = (0..8u32).map(|j| (mask - j * 3) & mask).collect();
            let mut mem = t.clone();
            mem.extend((0..8u32).map(|j| j.wrapping_mul(0x9e37_79b9)));
            let mut start = wm.store(&l, &[i, v]);
            start.extend_from_slice(&mem);
            let end = run(&c, Dir::Forward, FUEL, 64, &start).expect("runs");
            let add = k.map_or(v, |k| k as u32) & mask;
            let mut want = mem.clone();
            let old = t[(i & 7) as usize];
            want[(i & 7) as usize] = old.wrapping_add(add) & mask;
            if twice {
                want[((i >> 3) & 7) as usize] = old;
            }
            assert_eq!(&end[vars..], &want[..], "i {i} v {v}: {what}");
            assert_eq!(run(&c, Dir::Backward, FUEL, 64, &end), Ok(start.clone()));
            for (from, to, dir) in [
                (&start, &end, EmuDir::Forward),
                (&end, &start, EmuDir::Backward),
            ] {
                match b.run(b.load(from, dir), 1_000_000) {
                    Outcome::Done(m) => assert_eq!(&m, to, "{dir:?}: {what}"),
                    o => panic!("{dir:?}: {o:?}"),
                }
            }
        }
    }
}

fn refused(ir: &str, want: &str) {
    match recant_lift::lift(ir, "f") {
        Err(Error::Unsupported { construct, .. }) => {
            assert!(construct.contains(want), "{want:?} not in {construct:?}")
        }
        Err(e) => panic!("{want:?}: not an unsupported construct: {e}"),
        Ok(_) => panic!("{want:?}: lifted"),
    }
}

/// Each store rule's near miss is refused by name: an index bound one
/// past the array (`i & 8`), a step that is not the store's width, an
/// array stored at a run-time index and read at a constant one, a store
/// into a constant global, and a store in a loop, with or without a
/// trip-count bound (no certificate covers it yet, #51).
#[test]
fn near_misses_of_the_store_rules_are_refused() {
    refused(&put_ir(8), "that the lifter bounds at 8");
    refused(
        &store_fn(&format!(
            "{}  store i32 %v, ptr %p, align 4\n  ret void\n",
            at(7, "i8")
        )),
        "in steps of 1 bytes",
    );
    refused(
        &mixed_ir(),
        "at a constant index and stored at a run-time index",
    );
    refused(&global_store_ir(), "a store into constant global `@G`");
    refused(
        &global_fixed_store_ir(),
        "a store into constant global `@G`",
    );
    let looped = store_fn(&format!(
        "  br label %l\nl:\n  %n = phi i32 [ 0, %start ], [ %n1, %l ]\n{}  store i32 %n, ptr %p, align 4\n  %n1 = add i32 %n, 1\n  %c = icmp eq i32 %n1, %v\n  br i1 %c, label %done, label %l\ndone:\n  ret void\n",
        at(7, "[4 x i8]").replace("%i, 7", "%n, 7")
    ));
    refused(&looped, "a store at a run-time index in a loop");
    // with the trip count 4 the lifter could unroll it
    refused(
        &looped.replace("icmp eq i32 %n1, %v", "icmp eq i32 %n1, 4"),
        "a store at a run-time index in a loop",
    );
    // a loop of two blocks with the trip count 4, which the lifter unrolls
    // before it reads the blocks
    let unrolled = store_fn(&format!(
        "  br label %l\nl:\n  %n = phi i32 [ 0, %start ], [ %n1, %b ]\n{}  store i32 %n, ptr %p, align 4\n  br label %b\nb:\n  %n1 = add i32 %n, 1\n  %c = icmp eq i32 %n1, 4\n  br i1 %c, label %done, label %l\ndone:\n  ret void\n",
        at(7, "[4 x i8]").replace("%i, 7", "%n, 7")
    ));
    refused(&unrolled, "a store at a run-time index in a loop");
    // a read-modify-write in a loop (#432), in place or unrolled
    let rmw = store_fn(&format!(
        "  br label %l\nl:\n  %n = phi i32 [ 0, %start ], [ %n1, %l ]\n{}  %x = load i32, ptr %p, align 4\n  %y = add i32 %x, 1\n  store i32 %y, ptr %p, align 4\n  %n1 = add i32 %n, 1\n  %c = icmp eq i32 %n1, %v\n  br i1 %c, label %done, label %l\ndone:\n  ret void\n",
        at(7, "[4 x i8]").replace("%i, 7", "%n, 7")
    ));
    refused(&rmw, "a store at a run-time index in a loop");
    refused(
        &rmw.replace("icmp eq i32 %n1, %v", "icmp eq i32 %n1, 4"),
        "a store at a run-time index in a loop",
    );
}

/// #490: `bounded_address` folds `len == 1` to `base`, masks power-of-two
/// `len > 1` with `len - 1`, and leaves non-power-of-two lengths unmasked so
/// the backend keeps their bounds guards.
#[test]
fn bounded_address_masks_only_powers_of_two_and_elides_backend_guards() {
    use recant_ast::ast::BinOp;
    use recant_lift::ops::{bin, lit, var};
    use recant_lift::store::bounded_address;

    assert_eq!(bounded_address(32, 1, var("x")), lit(32));
    assert_eq!(
        bounded_address(0, 8, var("x")),
        bin(BinOp::And, var("x"), lit(7))
    );
    assert_eq!(
        bounded_address(32, 16, var("x")),
        bin(BinOp::Add, lit(32), bin(BinOp::And, var("x"), lit(15)))
    );
    assert_eq!(
        bounded_address(8, 9, var("x")),
        bin(BinOp::Add, lit(8), var("x"))
    );
    assert_eq!(bounded_address(0, 0, lit(3)), lit(3));

    let guarded = |ir: &str| -> usize {
        let l = lifted(ir);
        let w = l.memory.as_ref().expect("wrapped");
        let c = recant_mir::wf::check(&w.module).expect("wf");
        let b = recant_backend::compile_mem(&c, w.msize()).expect("compile");
        b.steps
            .iter()
            .flat_map(|s| &s.insts)
            .filter(|i| i.rule.ends_with("-guarded"))
            .count()
    };
    assert_eq!(guarded(&put_ir(7)), 0, "8-word store shadow");
    assert_eq!(guarded(&update_ir()), 0, "8-word load + store");
    assert_eq!(guarded(&rmw_ir(16, Some(1), false)), 0, "8-word rmw");
    let non_pow2 = update_ir().replace("dereferenceable(32)", "dereferenceable(36)");
    assert!(guarded(&non_pow2) >= 4, "9-word region keeps guards");
}
