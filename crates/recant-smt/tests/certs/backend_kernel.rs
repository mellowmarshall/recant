//! A lifted workload kernel with arrays through the backend certificates
//! (#449): the workload suite's DEFLATE code-length count
//! (`huffman::count_lengths`, 16 read-modify-writes at a run-time index;
//! recant-lift `tests/arrays.rs` runs it on the R-MIR interpreter, the
//! emulator and core.bend, both ways, and `stores*.rs` prove its lift
//! certificates), compiled at the memory size its arrays need (48 words),
//! with its `backend-sim`, `backend-back-sim` and backward form.
//!
//! What the kernel needed (#449):
//! - **A frame variable's flag across a call.** The kernel had 112 variables
//!   in #449 (80 since #482, so 59 live in the frame), and originally called
//!   wrapper helpers before #679 inlined them into `main`. A call's outcome
//!   was free, so a frame variable could come back parked, which no PISA-T
//!   machine holds: `backend-sim` was refuted at `main`'s end. Every cut, a
//!   callee's exit included, claims a frame variable live, from a start that
//!   has it live (the call site's obligation), so the callee's exit relation
//!   now states it (`sim_state::returned`), verified directly by
//!   `a_spilled_call_puts_frame_flags_in_the_exit_relation`.
//! - **The backward run's terms by name.** `backend-back-sim` undoes the
//!   forward run from each of its ends. An exchange or an exclusive or with
//!   the data memory undone gives back the memory and word before it as
//!   the same terms, and code that computes a word again (the uncompute
//!   half) gives the same term (`rmir_word::Known`), so the paths that meet
//!   join. Before, 32 aliasing exchanges were undone as new stores, and the
//!   query was undecided at the attempt limit.
//! - **A pool register at a backward stop.** Where a statement swaps a
//!   frame variable's word into a pool register and then reads a parked
//!   register, the backward stop discipline kept the frame word's move
//!   but not the pool register's word (`backend_struct_back`): the stop
//!   machine held the word nowhere, and the backward form was refuted.

use crate::backend_memory_near::{changed, outcome, refuted};
use crate::backend_memory_sim_near::parsed;
use crate::proofs::prove_all;
use crate::stores::{KERNEL, both_in};
use crate::support::arrays_ir;
use recant_backend::{Compiled, compile_mem};
use recant_mir::ir::Module;
use recant_mir::wf;
use recant_smt::cert::{Certificate, Outcome};
use recant_smt::sim_backend::{
    backend, backend_back, backend_backward, backend_words, backward_fallbacks,
};

/// The kernel's wrapped module and its code at its memory size.
pub fn kernel() -> (Module, Compiled) {
    let (_, l) = both_in(arrays_ir(), KERNEL);
    let w = l.memory.as_ref().expect("a program with the data memory");
    let c = wf::check(&w.module).expect("checked");
    assert_eq!((w.msize(), w.module.vars.len()), (48, 80));
    let p = compile_mem(&c, w.msize()).expect("compiles");
    (w.module.clone(), p)
}

/// `backend-sim`, `backend-back-sim` and the backward form of the kernel.
fn certificates() -> Vec<Certificate> {
    let (m, p) = kernel();
    let c = wf::check(&m).expect("checked");
    let built = [
        backend(&c, &p, KERNEL),
        backend_back(&c, &p, &format!("{KERNEL} back")),
        backend_backward(&c, &p, KERNEL),
    ];
    built
        .into_iter()
        .map(|r| r.unwrap_or_else(|e| panic!("{KERNEL}: {e}")))
        .collect()
}

/// Each is built, twice to the same text; every end of the backward form
/// is undone as its effect or lemma (none runs its words), and the inlined
/// kernel has no helper procedures. Light: about 2 s (builds three queries
/// of 0.4 to 1.7 MB, no solver).
#[test]
fn the_kernel_builds_its_backend_certificates() {
    let (a, b) = (certificates(), certificates());
    for (x, y) in a.iter().zip(&b) {
        assert_eq!(x.query, y.query, "{}", x.name);
        assert!(x.query.starts_with("(set-logic QF_ABV)"), "{}", x.name);
    }
    let bytes: Vec<usize> = a.iter().map(|c| c.query.len()).collect();
    println!("{KERNEL}: query bytes {bytes:?}");
    let (m, p) = kernel();
    assert!(m.procs.is_empty(), "inlined wrap has no helper procedures");
    let c = wf::check(&m).expect("checked");
    let f = backward_fallbacks(&c, &p).expect("built");
    let n = [f.spans, f.paths, f.links, f.transfers, f.exchs];
    assert_eq!(n, [0; 5]);
    // #676 / #679 / #689: intra-block spill caching with inlined load/store
    // moves (130 -> 120), plus omitting `main-start`/`main-end` on leaf
    // `main` (120 -> 118).
    assert_eq!((f.taken, f.guarded, f.stopped), (118, 0, 170));
}

/// A spilled module with a call puts every frame variable's park flag in the
/// callee's exit relation (`sim_state::returned`, #449) in both span mode
/// (`backend`) and word mode (`backend_words`).
#[test]
fn a_spilled_call_puts_frame_flags_in_the_exit_relation() {
    let vars: Vec<String> = (0..30).map(|i| format!("v{i}")).collect();
    let src = format!(
        "{}\n\nprocedure helper\n  v29 <=> m[0]\n\nprocedure main\n  call helper\n",
        vars.join(" ")
    );
    let m = parsed(&src);
    let c = wf::check(&m).expect("checked");
    let p = compile_mem(&c, 1).expect("compiles");
    for cert in [
        backend(&c, &p, "spilled call span").expect("span built"),
        backend_words(&c, &p, "spilled call words").expect("words built"),
    ] {
        // 30 variables: 21 resident registers, 9 frame variables.
        let returned = (0..30)
            .filter(|i| {
                let live = format!("(=> c0_b0_c0_ok (= c0_b0_c0_p{i} (_ bv0 2)))");
                cert.query.contains(&live)
            })
            .count();
        assert_eq!(returned, 9, "{}", cert.name);
    }
}

/// `backend-sim`, `backend-back-sim` and the backward form prove the
/// kernel (#449, #456, #490: with the bounds guards omitted on the masked
/// shadow addresses and the backward form's memory operations kept
/// unfolded to match `inv(P)`, the merged backward form proves directly as
/// well as by its parts in `backend_split`).
#[test]
#[ignore = "needs Z3: scripts/smt/setup.sh"]
fn the_kernel_simulation_certificates_prove() {
    let certs = certificates();
    let n = prove_all("backend-sim kernel", &certs, &|_, _| String::new());
    assert_eq!(n, 3);
}

/// The backward stop at a pool register (#449): 30 variables, so v29
/// lives in the frame, in a module that never parks. `v29 += v0` swaps
/// v29's word into a pool register, then reads v0; backward with v0
/// parked, the run stops there with v29's word in the pool register. The
/// backward form proves the program (before, its stop machine held the
/// word nowhere, and it was refuted).
#[test]
#[ignore = "needs Z3: scripts/smt/setup.sh"]
fn a_backward_stop_with_a_word_in_a_pool_register_proves() {
    let vars: Vec<String> = (0..30).map(|i| format!("v{i}")).collect();
    let pin = "v0 += v1; v0 -= v1; v2 += v3; v2 -= v3; v4 += v5; v4 -= v5; v6 += v7; v6 -= v7; v8 += v9; v8 -= v9; v10 += v11; v10 -= v11; v12 += v13; v12 -= v13; v14 += v15; v14 -= v15; v16 += v17; v16 -= v17; v18 += v19; v18 -= v19; v20 += 1; v20 -= 1; v0 += v1; v0 -= v1; v2 += v3; v2 -= v3; v4 += v5; v4 -= v5; v6 += v7; v6 -= v7; v8 += v9; v8 -= v9; v10 += v11; v10 -= v11; v12 += v13; v12 -= v13; v14 += v15; v14 -= v15; v16 += v17; v16 -= v17; v18 += v19; v18 -= v19; v20 += 1; v20 -= 1";
    let src = format!(
        "{}\n\nprocedure main\n  v29 += v0;\n  v2 <=> m[0];\n  {pin}\n",
        vars.join(" ")
    );
    let m = parsed(&src);
    let c = wf::check(&m).expect("checked");
    let p = compile_mem(&c, 1).expect("compiles");
    assert!(p.asm.contains("ADD r23, r1"), "{}", p.asm);
    let cert = backend_backward(&c, &p, "pool register").expect("built");
    assert_eq!(outcome(&cert), Outcome::Proved);
}

/// The near miss of the callee's exit relation (#449): `call_park.rc`
/// with `wake b` after the call made `WAKEZ`. It wakes b only when b
/// comes back live, which the core stops on; where b comes back parked
/// at the peak, it stops with `TPark` and the core wakes b. The exit
/// relation states only the frame variables live, so the words form
/// refutes it (with every flag live, it would prove).
#[test]
#[ignore = "needs Z3: scripts/smt/setup.sh"]
fn a_wake_that_needs_a_live_flag_after_a_call_is_refuted() {
    let m = crate::backend_memory_near::module("call_park.rc");
    let c = wf::check(&m).expect("checked");
    let p = compile_mem(&c, 0).expect("compiles");
    let near = changed(&p, &|a: &str| a.replace("WAKE r2", "WAKEZ r2"));
    refuted(&backend_words(&c, &near, "wakez after a call").expect("built"));
}

/// The exchange's fold needs the word exchanged (#449): `x <=> m[a]; y
/// <=> m[a]` undoes the second exchange to a memory that the first one's
/// undo meets with x, not y; a fold by the memory and address alone gives
/// back the wrong memory there. Both backward certificates prove it.
#[test]
#[ignore = "needs Z3: scripts/smt/setup.sh"]
fn two_exchanges_at_one_address_prove_both_ways() {
    let m = parsed("a x y\n\nprocedure main\n  x <=> m[a];\n  y <=> m[a]\n");
    let c = wf::check(&m).expect("checked");
    let p = compile_mem(&c, 2).expect("compiles");
    for cert in [
        backend_back(&c, &p, "two exchanges back").expect("built"),
        backend_backward(&c, &p, "two exchanges").expect("built"),
    ] {
        assert_eq!(outcome(&cert), Outcome::Proved, "{}", cert.name);
    }
}
