//! #1056 on the core: the research-only ARX-256 permutation
//! ([`super::arx256_src`], recant-engine's source) as R-MIR, compiled by
//! the backend, and its CTR blocks of Baseline A's message.

use super::arx256_src::{self as arx, Mutant, WORDS};
use super::chacha::baseline_a;
use recant_backend::Compiled;
use recant_mir::ir::Module;

/// `rounds` rounds of `mutant` as R-MIR, lowered and compiled.
pub fn compile(rounds: usize, mutant: Mutant) -> (Module, Compiled) {
    let text = arx::source(rounds, mutant);
    let p = recant_syntax::parse(&text).unwrap_or_else(|d| panic!("{d:?}"));
    let m = recant_mir::lower::lower(&p).unwrap_or_else(|d| panic!("{d:?}"));
    let c = recant_mir::wf::check(&m).unwrap_or_else(|e| panic!("{e:?}"));
    let b = recant_backend::compile(&c).unwrap_or_else(|e| panic!("{e}"));
    (m, b)
}

/// ARX-256 as stated, compiled once per test binary.
pub fn program() -> &'static (Module, Compiled) {
    static P: recant_meter::Once<(Module, Compiled)> = recant_meter::Once::new();
    P.get_or_init(|| compile(arx::ROUNDS, Mutant::None))
}

/// The start stores of Baseline A's message in CTR blocks (its key,
/// nonce and first counter, ChaCha20's): one block per 32 bytes, four.
pub fn baseline_a_starts() -> Vec<Vec<u32>> {
    let (key, counter, nonce, data) = baseline_a();
    let k: [u32; WORDS] = arx::words(&key);
    (0..data.len().div_ceil(arx::BLOCK_BYTES) as u32)
        .map(|j| arx::store(&arx::ctr_block(counter + j, &nonce), &k))
        .collect()
}

/// The permuted block of an end store.
pub fn out(end: &[u32]) -> [u32; WORDS] {
    arx::block(end)
}
