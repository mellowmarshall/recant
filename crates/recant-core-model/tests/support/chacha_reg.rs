//! #732 Stage 1 on the core: the register-resident ChaCha20 block
//! ([`super::chacha_reg_src`], RFC 8439, `vetted`) compiled by the backend,
//! and beside it the lifted Rust `chacha20::block` compiled under its entry
//! contract, the scorecard's form (#766, #782; `scorecard_entry_chacha.rs`).
//! Each runs Baseline A's two keystream blocks (RFC 8439 §2.4.2's key and
//! nonce, counters 1 and 2), one block a thread, on the core and in
//! lockstep with the emulator there and back.

use super::chacha::{LIMIT, emu};
use super::chacha_reg_src::{self as src, Mutant};
use recant_backend::Compiled;
use recant_core_model::events::{Bits, Events};
use recant_core_model::lockstep::there_and_back_on;
use recant_emu::machine::{Dir, Machine, Trap};
use recant_lift::Lifted;
use recant_mir::ir::Module;

use super::{core, ir, timing};

/// The register-resident block with `mutant`, lowered and compiled
/// (registers-only when it fits, with r29 a temporary when nothing
/// branches, #1046; else the backend's spilled layout).
pub fn compile(mutant: Mutant) -> (Module, Compiled) {
    let text = src::source(mutant);
    let p = recant_syntax::parse(&text).unwrap_or_else(|d| panic!("{d:?}"));
    let m = recant_mir::lower::lower(&p).unwrap_or_else(|d| panic!("{d:?}"));
    let c = recant_mir::wf::check(&m).unwrap_or_else(|e| panic!("{e:?}"));
    let b = recant_backend::compile(&c).unwrap_or_else(|e| panic!("{e}"));
    (m, b)
}

/// The register-resident block as RFC 8439 states it, compiled once per
/// test binary.
pub fn program() -> &'static (Module, Compiled) {
    static P: recant_meter::Once<(Module, Compiled)> = recant_meter::Once::new();
    P.get_or_init(|| compile(Mutant::None))
}

/// The lifted `chacha20::block`: the lift, its program compiled under its
/// entry contract, and the store indices of its 16 result words.
pub struct LiftedBlock {
    pub lifted: Lifted,
    pub compiled: Compiled,
    pub out: Vec<usize>,
}

/// `arrays::chacha20::block` (the workloads' `chacha20.rs`, compiled in
/// the lifter's `arrays` fixture crate for RV32IM), lifted whole and
/// compiled under its entry contract once per test binary.
pub fn lifted() -> &'static LiftedBlock {
    static L: recant_meter::Once<LiftedBlock> = recant_meter::Once::new();
    L.get_or_init(|| {
        let root = concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/../recant-lift-kernels/src/arrays.rs"
        );
        let name = "arrays::chacha20::block";
        let ir = ir::compile_crate_default(root, "arrays", 0);
        let l = recant_lift::lift(&ir, name).unwrap_or_else(|e| panic!("{name}: {e}"));
        let w = l.memory.as_ref().expect("fixed arrays in the data memory");
        let c = recant_mir::wf::check(&w.module).expect("checked");
        let compiled = recant_backend::compile_mem_under(&c, w.msize(), &w.contract(&l))
            .unwrap_or_else(|e| panic!("{name}: {e}"));
        assert!(!compiled.zero.is_empty(), "compiled under the contract");
        let out = l
            .outputs
            .iter()
            .map(|&o| w.var(&l, o).expect("a result word"))
            .collect::<Vec<_>>();
        assert_eq!(out.len(), 16);
        LiftedBlock {
            lifted: l,
            compiled,
            out,
        }
    })
}

/// The lifted block's start store at `counter`: the scalar `counter`, the
/// `key` and `nonce` arrays in their data words.
pub fn lifted_start(key: &[u8; 32], counter: u32, nonce: &[u8; 12]) -> Vec<u32> {
    let lb = lifted();
    let w = lb.lifted.memory.as_ref().expect("memory");
    let mut s = w.store(&lb.lifted, &[counter]);
    let mut mem = vec![0u32; w.msize() as usize];
    let words = |b: &[u8]| -> Vec<u32> {
        b.chunks(4)
            .map(|c| u32::from_le_bytes(c.try_into().expect("4 bytes")))
            .collect()
    };
    for a in w.memory.arrays.iter().filter(|a| a.init.is_none()) {
        let ws = match a.param.as_str() {
            "key" => words(key),
            "nonce" => words(nonce),
            p => panic!("an unexpected parameter array `{p}`"),
        };
        assert_eq!(ws.len(), a.len() as usize, "{}", a.param);
        mem[a.base as usize..][..ws.len()].copy_from_slice(&ws);
    }
    for (base, ws) in w.memory.tables() {
        mem[base as usize..][..ws.len()].copy_from_slice(ws);
    }
    s.extend(mem);
    s
}

/// The lifted block's 16 result words from its end store.
pub fn lifted_keystream(end: &[u32]) -> [u32; 16] {
    core::array::from_fn(|i| end[lifted().out[i]])
}

/// A run of blocks on the core, a thread each: its forward events and
/// bits, PISA-T retired forward and back by block, the MEM accesses of one
/// leg, each thread's data-bank words, and each block's `N` result words
/// (ChaCha20's 16; ARX-256's 8, `arx256_reg`).
pub struct OnCore<const N: usize = 16> {
    pub events: Events,
    pub bits: Bits,
    pub retired: Vec<u64>,
    pub back: Vec<u64>,
    pub mem: u64,
    pub touched: Vec<usize>,
    pub keystream: Vec<[u32; N]>,
}

/// `starts` on `p`, each a thread of a core of shape `timing()`: every
/// thread halts with the emulator's machine, and then the threads run there
/// and back in lockstep with the emulator to their starts; `keystream`
/// reads the result words of an end store.
pub fn on_core<const N: usize>(
    p: &Compiled,
    starts: &[Vec<u32>],
    keystream: fn(&[u32]) -> [u32; N],
) -> OnCore<N> {
    let t = timing();
    let ms: Vec<Machine> = starts.iter().map(|s| p.load(s, Dir::Forward)).collect();
    let mut c = core(t, ms.clone(), false);
    c.run(LIMIT, |_, _| {}).expect("no invariant fails");
    let mut ks = Vec::new();
    for (k, s) in starts.iter().enumerate() {
        let model = c.outcome(k);
        assert_eq!(model.trap(), Some(Trap::THalt), "block {k}");
        let end = p.store(model.machine());
        assert_eq!(end, emu(p, s, Dir::Forward), "block {k}: core and emulator");
        ks.push(keystream(&end));
    }
    let r = there_and_back_on(core(t, ms, false), LIMIT).unwrap_or_else(|e| panic!("{e}"));
    assert_eq!(r.events.passes, r.emu_classes);
    assert_eq!(r.emu_mem % 2, 0, "the same accesses each way");
    let retired: Vec<u64> = r.legs.iter().map(|l| l[0].retired).collect();
    let back: Vec<u64> = r.legs.iter().map(|l| l[1].retired).collect();
    let touched: Vec<usize> = c.threads.iter().map(|t| t.touched).collect();
    let nregs = p.program.machine.regs.len();
    let bits = Bits::of(&t, nregs, &touched, p.program.machine.prog.len());
    OnCore {
        events: c.events.clone(),
        bits,
        retired,
        back,
        mem: r.emu_mem / 2,
        touched,
        keystream: ks,
    }
}
