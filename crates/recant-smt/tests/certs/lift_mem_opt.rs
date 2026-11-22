//! The `lift-mem-opt` certificate (#705, `recant_smt::lift_mem_opt`) on the
//! real beachhead memory kernels `sha256::round` (`&mut [u32; 8]`) and
//! `poly1305::carry` (`&mut [u64; 5]`): the lifter's own wrapped program,
//! taken as the candidate, is proved; near-miss candidates that move a
//! stored word to the wrong data word or turn its exchange into an xor are
//! refuted, and an xor that stores a word always 0 is proved (Tier 3); the query is deterministic and a candidate on other
//! variables is refused (Tier 1). The optimized candidates of `--opt` are
//! proved in `recant-cli` (tests/cli/lifted_opt_mem.rs).

use crate::beachhead_12::{both, ir_rv32};
use crate::support::z3;
use recant_lift::Lifted;
use recant_mir::ir::{Expr, Instr, MemOp, Module};
use recant_mir::wf;
use recant_smt::cert::{self, Certificate, Claim, Outcome};
use recant_smt::lift_mem_opt;
use recant_smt::llvm_ir::Func;

/// The kernels, as `(module, function)`.
const KERNELS: &[(&str, &str)] = &[("sha256", "round"), ("poly1305", "carry")];

/// The `lift-mem-opt` certificate of the candidate `m` for `l`.
fn certificate(f: &Func, l: &Lifted, m: &Module, name: &str) -> Certificate {
    let c = wf::check(m).unwrap_or_else(|e| panic!("{name}: not well formed: {e:?}"));
    lift_mem_opt::candidate(f, l, &c, name).unwrap_or_else(|e| panic!("{name}: {e}"))
}

/// The positions (block, instruction) of every `EXCH` of `main`, in order.
fn exchanges(m: &Module) -> Vec<(usize, usize)> {
    let mut out = Vec::new();
    for (b, blk) in m.main.blocks.iter().enumerate() {
        for (i, ins) in blk.body.iter().enumerate() {
            if matches!(
                ins,
                Instr::Mem {
                    op: MemOp::Exch,
                    ..
                }
            ) {
                out.push((b, i));
            }
        }
    }
    out
}

/// The address of the memory instruction at `at`.
fn addr(m: &mut Module, at: (usize, usize)) -> &mut Expr {
    match &mut std::sync::Arc::make_mut(&mut m.main.blocks[at.0]).body[at.1] {
        Instr::Mem { addr, .. } => addr,
        other => panic!("not a memory instruction: {other:?}"),
    }
}

/// The store moves of `m`: the last `stored` exchanges of `main`, in order.
fn stores(m: &Module, stored: usize) -> Vec<(usize, usize)> {
    let ex = exchanges(m);
    assert!(ex.len() >= stored && stored >= 2, "two stores at least");
    ex[ex.len() - stored..].to_vec()
}

/// `m` with the exchange at `at` turned into an xor: its data word gets the
/// word, its variable keeps it.
fn xored(m: &Module, at: (usize, usize)) -> Module {
    let mut x = m.clone();
    let blk = std::sync::Arc::make_mut(&mut x.main.blocks[at.0]);
    if let Instr::Mem { op, .. } = &mut blk.body[at.1] {
        *op = MemOp::Xor;
    }
    x
}

/// The near misses of the wrapped module `m` with `stored` stored words:
/// the first two stored words written to each other's data words, and the
/// first store's exchange turned into an xor.
fn near_misses(m: &Module, stored: usize) -> Vec<(&'static str, Module)> {
    let st = stores(m, stored);
    let (a, b) = (st[0], st[1]);
    let mut swapped = m.clone();
    let (x, y) = (addr(&mut swapped, a).clone(), addr(&mut swapped, b).clone());
    assert_ne!(x, y, "two stores to two data words");
    *addr(&mut swapped, a) = y;
    *addr(&mut swapped, b) = x;
    vec![("stores swapped", swapped), ("store as xor", xored(m, a))]
}

/// The number of stored words of `l`.
fn stored(l: &Lifted) -> usize {
    let w = l.memory.as_ref().expect("uses memory");
    w.memory.words.iter().filter(|x| x.stored).count()
}

/// Tier 1: the certificate of each kernel's wrapped program is built, the
/// same twice; it claims `LiftMemOpt` and states the word premises; a
/// candidate with a variable fewer is refused.
#[test]
fn the_candidate_certificate_is_built_on_the_real_kernels() {
    let ir = ir_rv32(0);
    for &(module, func) in KERNELS {
        let (_, f, l) = both(ir, module, func);
        let name = format!("{module}::{func}");
        let w = l.memory.as_ref().expect("uses memory");
        let a = certificate(&f, &l, &w.module, &name);
        let b = certificate(&f, &l, &w.module, &name);
        assert_eq!(a.query, b.query, "{name}: deterministic");
        assert_eq!(a.claim, Claim::LiftMemOpt);
        assert!(a.query.contains("pre_word_0"), "{name}");
        assert!(a.query.contains("lift_mem_opt_differs"), "{name}");
        let mut fewer = w.module.clone();
        fewer.vars.pop();
        if let Ok(c) = wf::check(&fewer) {
            let e = lift_mem_opt::candidate(&f, &l, &c, &name).expect_err("refused");
            assert!(e.to_string().contains("variables"), "{name}: {e}");
        }
        for (what, m) in near_misses(&w.module, stored(&l)) {
            certificate(&f, &l, &m, &format!("{name} {what}"));
        }
    }
}

/// Tier 3: Z3 proves the certificate of each kernel's own wrapped program
/// (the end it states is the lifter's) and refutes each near miss.
#[test]
#[ignore = "needs Z3 (scripts/smt/setup.sh): lift-mem-opt on sha256::round and poly1305::carry, and its near misses refuted"]
fn the_candidate_certificate_proves_the_wrapped_kernels_and_refutes_near_misses() {
    let z3 = z3();
    let ir = ir_rv32(0);
    for &(module, func) in KERNELS {
        let (_, f, l) = both(ir, module, func);
        let name = format!("{module}::{func}");
        let w = l.memory.as_ref().expect("uses memory");
        let v = cert::prove(&z3, &certificate(&f, &l, &w.module, &name)).expect("decided");
        println!(
            "{name}: wrapped program {:?}, rlimit {}, {:.2}s",
            v.outcome, v.rlimit, v.secs
        );
        assert_eq!(v.outcome, Outcome::Proved, "{name}");
        for (what, m) in near_misses(&w.module, stored(&l)) {
            let v = cert::prove(&z3, &certificate(&f, &l, &m, &name)).expect("decided");
            println!("{name}: {what}: rlimit {}, {:.2}s", v.rlimit, v.secs);
            assert!(
                matches!(v.outcome, Outcome::Refuted(_)),
                "{name}: {what}: {:?}",
                v.outcome
            );
        }
    }
    // the claim is the words, not the syntax: `carry` masks every limb to
    // 26 bits, so the last stored word (the top limb's high word) is always
    // 0, and its exchange with the cleared data word is an xor
    let (_, f, l) = both(ir, "poly1305", "carry");
    let w = l.memory.as_ref().expect("uses memory");
    let last = *stores(&w.module, stored(&l)).last().expect("a store");
    let same = certificate(&f, &l, &xored(&w.module, last), "poly1305::carry");
    let v = cert::prove(&z3, &same).expect("decided");
    assert_eq!(v.outcome, Outcome::Proved, "a store of 0 as an xor");
}
