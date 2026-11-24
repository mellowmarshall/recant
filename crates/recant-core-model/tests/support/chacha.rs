//! ChaCha20 as Baseline A's `chacha20` workload runs it (#401):
//! `chacha20::encrypt(KEY_0_TO_31, 1, CHACHA20_NONCE, SUNSCREEN)`, the
//! 114-byte RFC 8439 §2.4.2 plaintext in two blocks from counter 1, on the
//! core. The lifter lifts the workload's `chacha20::rounds` (#360, #361)
//! and refuses the rest of `encrypt` (`block_words`, `initial_state` and
//! `block` take an `alloca`; `encrypt` a slice and a `Vec`), so each block
//! is two programs on one thread's data bank:
//! - **the rounds**, `arrays::chacha20::rounds` as lifted (msize 16): the
//!   20 rounds on the state in place, the start words kept in its input
//!   variables (the copy contract);
//! - **the finish**, a Recant program written here ([`finish_src`]): the
//!   initial-state add on all 16 words, as `block_words` does, then the
//!   keystream XORed into the chunk's plaintext words in place, the last
//!   word masked to the chunk's bytes.
//!
//! The host builds each block's initial state (`chacha20::initial_state`,
//! counter 1 + block), packs the plaintext into little-endian words (the
//! last zero-padded, as Baseline A's `emit_bytes` packs its output), moves
//! the rounds' end words (the state and the kept start words) into the
//! finish's memory, and reads the ciphertext words: they are the words
//! Baseline A emits.

use recant_backend::Compiled;
use recant_backend::exec::Outcome as Done;
use recant_core_model::events::{Bits, Events};
use recant_core_model::lockstep::there_and_back_on;

use recant_emu::machine::{Dir, Machine, Res, Trap};
use recant_emu::step::run;
use recant_lift::Lifted;
use recant_mir::ir::Module;
use recant_workloads::chacha20::{block_words, encrypt, initial_state};

use super::{bits, core, timing};
use recant_backend::regs::Home;

use super::ir;

/// The step limit of each run.
pub const LIMIT: u64 = 100_000;

/// The finish's data memory: the rounds' end state at 0..16, the kept start
/// words at [`INIT`]..32, the chunk's plaintext words at [`DATA`]..48.
pub const INIT: usize = 16;
pub const DATA: usize = 32;
pub const MSIZE: u32 = 48;

/// PISA-T retired per run of Baseline A's chacha20 on the core (#401),
/// pinned: all, the lifted rounds', the finish's (`chacha.rs`, `dual.rs`).
/// (5,513 and 4,900 before #784 branches directly on resident loop
/// variables; 5,697 and 5,084 before #770 defers the rounds loop's return
/// part; 5,817 and 5,204 before #769 branches on `a ^ b`.)
pub const RETIRED: (u64, u64, u64) = (5_369, 4_756, 613);

/// The state's words, each block's.
pub const STATE_WORDS: usize = 16;

/// A block's work: its key, counter, nonce and chunk.
#[derive(Clone, Debug)]
pub struct Block {
    pub key: [u8; 32],
    pub counter: u32,
    pub nonce: [u8; 12],
    pub chunk: Vec<u8>,
}

/// Baseline A's workload (`recant_baseline::suite::crypto::chacha20`):
/// the key, the first counter, the nonce and the plaintext.
pub fn baseline_a() -> ([u8; 32], u32, [u8; 12], &'static [u8]) {
    use recant_baseline::suite::crypto::{CHACHA20_NONCE, KEY_0_TO_31, SUNSCREEN};
    (KEY_0_TO_31, 1, CHACHA20_NONCE, SUNSCREEN)
}

/// `data` in 64-byte chunks, block `j` at counter `counter + j` (wrapping,
/// as `encrypt`).
pub fn blocks(key: [u8; 32], counter: u32, nonce: [u8; 12], data: &[u8]) -> Vec<Block> {
    (0u32..)
        .zip(data.chunks(64))
        .map(|(j, c)| Block {
            key,
            counter: counter.wrapping_add(j),
            nonce,
            chunk: c.to_vec(),
        })
        .collect()
}

/// `bytes` as little-endian words, the last zero-padded (Baseline A's
/// `emit_bytes`).
pub fn words(bytes: &[u8]) -> Vec<u32> {
    bytes
        .chunks(4)
        .map(|c| {
            let mut w = [0u8; 4];
            w[..c.len()].copy_from_slice(c);
            u32::from_le_bytes(w)
        })
        .collect()
}

/// The words Baseline A emits for `data`: `encrypt`'s bytes, packed.
pub fn emitted(key: [u8; 32], counter: u32, nonce: [u8; 12], data: &[u8]) -> Vec<u32> {
    words(&encrypt(&key, counter, &nonce, data))
}

/// The lifted rounds, compiled with their data memory (16 words).
pub fn rounds() -> &'static (Lifted, Compiled) {
    static R: recant_meter::Once<(Lifted, Compiled)> = recant_meter::Once::new();
    R.get_or_init(|| {
        let src = concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/../recant-lift-kernels/src/arrays.rs"
        );
        let name = "arrays::chacha20::rounds";
        let l = recant_lift::lift(&ir::compile_crate_default(src, "arrays", 0), name)
            .unwrap_or_else(|e| panic!("{name}: {e}"));
        let w = l.memory.as_ref().expect("a program with the data memory");
        assert_eq!(w.msize() as usize, STATE_WORDS);
        let checked = recant_mir::wf::check(&w.module).expect("checked");
        let c = recant_backend::compile_mem(&checked, w.msize()).expect("compiles");
        (l, c)
    })
}

/// The finish for a chunk of `bytes` bytes (1 to 64), in Recant: for each
/// state word `k`, `s` takes it, `x` the start word, `s += x`, `x` gives
/// it back; for each of the chunk's words, `d` takes it, XORs in `s` (the
/// last word's keystream masked to the chunk's bytes) and puts it back;
/// `s` puts the keystream word back. Every address is a literal below
/// `MSIZE`, so no access is guarded. Start and end: `s`, `x`, `d` 0.
pub fn finish_src(bytes: usize) -> String {
    assert!((1..=64).contains(&bytes), "a chunk of 1 to 64 bytes");
    let mut st = Vec::new();
    for k in 0..STATE_WORDS {
        st.push(format!("s <=> m[{k}]"));
        st.push(format!("x ^= m[{}]", INIT + k));
        st.push("s += x".into());
        st.push(format!("x ^= m[{}]", INIT + k));
        if 4 * k < bytes {
            let ks = match bytes - 4 * k {
                4.. => "s".to_string(),
                n => format!("s & {:#x}", (1u32 << (8 * n)) - 1),
            };
            st.push(format!("d <=> m[{}]", DATA + k));
            st.push(format!("d ^= {ks}"));
            st.push(format!("d <=> m[{}]", DATA + k));
        }
        st.push(format!("s <=> m[{k}]"));
    }
    format!(
        "// ChaCha20's finish for a {bytes}-byte chunk (tests/support/chacha.rs)\n\ns x d\n\nprocedure main\n  {}\n",
        st.join(";\n  ")
    )
}

/// The finish for `bytes`, checked and compiled.
pub fn finish(bytes: usize) -> (Module, Compiled) {
    let src = finish_src(bytes);
    let p = recant_syntax::parse(&src).unwrap_or_else(|d| panic!("{d:?}"));
    let m = recant_mir::lower::lower(&p).unwrap_or_else(|d| panic!("{d:?}"));
    let c = recant_mir::wf::check(&m).unwrap_or_else(|e| panic!("{e:?}"));
    let b = recant_backend::compile_mem(&c, MSIZE).unwrap_or_else(|e| panic!("{e}"));
    (m, b)
}

/// The rounds' start store for block `b`: no variable set, the memory its
/// initial state (the host's `initial_state`).
pub fn rounds_start(b: &Block) -> Vec<u32> {
    let (l, _) = rounds();
    let w = l.memory.as_ref().expect("memory");
    let mut s = w.store(l, &[]);
    s.extend(initial_state(&b.key, b.counter, &b.nonce));
    s
}

/// The rounds' end words, from its end store: the state (its memory) and
/// the start words its copy contract kept (its input variables).
pub fn rounds_end(end: &[u32]) -> ([u32; 16], [u32; 16]) {
    let (l, _) = rounds();
    let w = l.memory.as_ref().expect("memory");
    let vars = w.module.vars.len();
    // every variable but the inputs ends 0, so the host drops nothing
    for (i, v) in end[..vars].iter().enumerate() {
        assert!(w.inputs.contains(&i) || *v == 0, "variable {i} ends {v:#x}");
    }
    let mut state = [0u32; 16];
    let mut kept = [0u32; 16];
    for (word, x) in w.memory.words.iter().zip(&w.inputs) {
        let a = w.memory.address(word) as usize;
        state[a] = end[vars + a];
        kept[a] = end[*x];
    }
    (state, kept)
}

/// The finish's start store for `b` from the rounds' end words: the host
/// moves the state and the kept start words in, and the chunk's words.
pub fn finish_start(m: &Module, b: &Block, end: &[u32]) -> Vec<u32> {
    let (state, kept) = rounds_end(end);
    let mut s = vec![0u32; m.vars.len()];
    let mut mem = vec![0u32; MSIZE as usize];
    mem[..INIT].copy_from_slice(&state);
    mem[INIT..DATA].copy_from_slice(&kept);
    for (m, w) in mem[DATA..].iter_mut().zip(words(&b.chunk)) {
        *m = w;
    }
    s.extend(mem);
    s
}

/// The finish's end store must hold: the keystream (`block_words`) at
/// 0..16, the start words, and the chunk's ciphertext words.
pub fn finish_end(m: &Module, b: &Block) -> Vec<u32> {
    let mut s = vec![0u32; m.vars.len()];
    let mut mem = vec![0u32; MSIZE as usize];
    mem[..INIT].copy_from_slice(&block_words(&b.key, b.counter, &b.nonce));
    mem[INIT..DATA].copy_from_slice(&initial_state(&b.key, b.counter, &b.nonce));
    let ct = encrypt(&b.key, b.counter, &b.nonce, &b.chunk);
    for (m, w) in mem[DATA..].iter_mut().zip(words(&ct)) {
        *m = w;
    }
    s.extend(mem);
    s
}

/// The ciphertext words of a finish's end store.
pub fn ciphertext(m: &Module, b: &Block, end: &[u32]) -> Vec<u32> {
    let at = m.vars.len() + DATA;
    end[at..at + b.chunk.len().div_ceil(4)].to_vec()
}

/// `p`'s run from `start` in `dir` on the emulator: its end store.
pub fn emu(p: &Compiled, start: &[u32], dir: Dir) -> Vec<u32> {
    match p.run(p.load(start, dir), LIMIT) {
        Done::Done(w) => w,
        o => panic!("{dir:?}: {o:?}"),
    }
}

/// The emulator's steps from `m` to its halt (the halt left out), and its
/// end.
fn steps(m: Machine) -> (u64, Res) {
    let mut n = 0u64;
    let end = recant_emu::step::run_seen(LIMIT, Res::Run(m), |_| n += 1);
    (n - 1, end)
}

/// What a run on the core gives: its events, the bits it held, PISA-T
/// retired by block and stage (rounds, finish), each thread's data-bank
/// words, and the ciphertext words in order.
pub struct OnCore {
    pub events: Events,
    pub bits: Bits,
    pub retired: Vec<[u64; 2]>,
    pub touched: Vec<usize>,
    /// MEM accesses (EXCH, MXOR) by stage: the rounds', the finish's.
    pub mem: [u64; 2],
    /// PISA-T retired by each stage's back run on the core, in lockstep
    /// with the emulator, by block as `retired`.
    pub back: Vec<[u64; 2]>,
    pub out: Vec<u32>,
}

/// The rounds' layout: variables, those in registers, and the bank words
/// of its spill frame (`Home::Word`), lowest and highest.
pub fn rounds_layout() -> (usize, usize, Option<(u32, u32)>) {
    let (_, rc) = rounds();
    let n = rc.layout.vars();
    let words: Vec<u32> = (0..n)
        .filter_map(|i| match rc.layout.home(i) {
            Home::Word(a) => Some(a),
            Home::Reg(_) => None,
        })
        .collect();
    let span = words.iter().min().zip(words.iter().max());
    (n, n - words.len(), span.map(|(a, b)| (*a, *b)))
}

/// An upper bound on the host's move between the two programs, were the
/// core to make it: per block, each kept start word from its home in the
/// rounds' layout into the finish's slot (from a register, one EXCH; from
/// a spill-frame word, an EXCH out and an EXCH in), and each plaintext word
/// from a bank slot outside the rounds' frame (where an image would hold
/// it from the start) into the finish's (an EXCH out and an EXCH in); one
/// ADDI to step the address with every access. The state is at 0..16 in
/// both programs and does not move. PISA-T and bank accesses per run.
pub fn move_bound(blocks: &[Block]) -> (u64, u64) {
    let (l, rc) = rounds();
    let w = l.memory.as_ref().expect("memory");
    let kept: u64 = w
        .inputs
        .iter()
        .map(|&x| match rc.layout.home(x) {
            Home::Reg(_) => 1,
            Home::Word(_) => 2,
        })
        .sum();
    let data: u64 = blocks
        .iter()
        .map(|b| 2 * b.chunk.len().div_ceil(4) as u64)
        .sum();
    let accesses = kept * blocks.len() as u64 + data;
    (2 * accesses, accesses)
}

/// `blocks` on a core of shape `timing()`, block `j` a thread of its own:
/// the rounds, then the finish on the same thread (the host loads it with
/// the rounds' end words); the host takes each block's result as its
/// finish halts. Every stage's stop and machine equal the emulator's; then
/// each stage runs there and back in lockstep with the emulator, back to
/// its start. With dual issue if `dual` (#404).
pub fn on_core(blocks: &[Block], dual: bool) -> OnCore {
    let t = timing();
    assert!(blocks.len() <= t.threads);
    let (_, rc) = rounds();
    let fin: Vec<_> = blocks.iter().map(|b| finish(b.chunk.len())).collect();
    let starts: Vec<Machine> = blocks
        .iter()
        .map(|b| rc.load(&rounds_start(b), Dir::Forward))
        .collect();
    let mut core = core(t, starts.clone(), dual);
    core.run(LIMIT, |_, _| {}).expect("no invariant fails");
    let mut retired = Vec::new();
    let mut seconds = Vec::new();
    for (k, s) in starts.iter().enumerate() {
        let (n, emu_end) = steps(s.clone());
        let model = core.outcome(k);
        assert_eq!(model.trap(), Some(Trap::THalt), "block {k}'s rounds");
        assert_eq!(model, emu_end, "block {k}'s rounds");
        let start = finish_start(&fin[k].0, &blocks[k], &rc.store(model.machine()));
        let m = fin[k].1.load(&start, Dir::Forward);
        let (f, _) = steps(m.clone());
        retired.push([n, f]);
        core.load(k, m.clone()).expect("a drained thread");
        seconds.push(m);
    }
    // run to each finish's halt in turn, so a finished block's context is
    // released
    let mut order: Vec<usize> = (0..blocks.len()).collect();
    order.sort_by_key(|&k| retired[k][1]);
    let mut done = 0;
    let mut out = vec![Vec::new(); blocks.len()];
    for &k in &order {
        core.run(retired[k][1] + 1 - done, |_, _| {})
            .expect("no invariant fails");
        done = retired[k][1] + 1;
        let model = core.take(k);
        assert_eq!(model.trap(), Some(Trap::THalt), "block {k}'s finish");
        assert_eq!(model, run(LIMIT, Res::Run(seconds[k].clone())), "block {k}");
        let end = fin[k].1.store(model.machine());
        assert_eq!(end, finish_end(&fin[k].0, &blocks[k]), "block {k}");
        out[k] = ciphertext(&fin[k].0, &blocks[k], &end);
    }
    let mut mem = [0u64; 2];
    let mut back = vec![[0u64; 2]; blocks.len()];
    for (stage, ms) in [starts, seconds].into_iter().enumerate() {
        let r = there_and_back_on(super::core(t, ms.clone(), dual), LIMIT)
            .unwrap_or_else(|e| panic!("stage {stage}: {e}"));
        assert_eq!(r.events.passes, r.emu_classes);
        assert_eq!(r.events.mem_accesses, r.emu_mem);
        // the same accesses each way
        assert_eq!(r.emu_mem % 2, 0);
        mem[stage] = r.emu_mem / 2;
        for (k, leg) in r.legs.iter().enumerate() {
            assert_eq!(leg[0].retired, retired[k][stage], "block {k}");
            assert_eq!(leg[1].retired, leg[0].retired, "block {k} back");
            back[k][stage] = leg[1].retired;
        }
    }
    let touched: Vec<usize> = core.threads.iter().map(|t| t.touched).collect();
    let prog = rc.program.machine.prog.len()
        + fin
            .iter()
            .map(|f| f.1.program.machine.prog.len())
            .max()
            .unwrap_or(0);
    let nregs = rc.program.machine.regs.len();
    let bits = bits(&t, Bits::of(&t, nregs, &touched, prog), nregs, dual);
    OnCore {
        events: core.events.clone(),
        bits,
        retired,
        touched,
        mem,
        back,
        out: out.concat(),
    }
}
