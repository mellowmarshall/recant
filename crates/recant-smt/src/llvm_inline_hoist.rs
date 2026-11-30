//! The checker's move of a callee's static `alloca`s (#1017), written
//! apart from the lifter's (`recant_lift::inline_hoist`). Trusted code:
//! when the inliner (`crate::llvm_inline`) replaces a call outside the
//! caller's entry block (as written) by a callee with `alloca`s (all in
//! the callee's entry block), those lines, renamed as every callee line,
//! stand in the caller's entry block, in the callee's order, after the
//! `alloca` lines that open it; the callee's other lines stay at the
//! call. `poly1305::mac` calls `mul_mod` (its `%t [40 x i8]`) from its
//! loop body.
//!
//! **Why it is sound.** A gated `alloca` has a constant type, so it is a
//! static slot: LLVM's own inliner moves such slots to the caller's entry
//! block. The callee writes its slot before reading it at each call
//! (`llvm.lifetime.start`, then a `memset` in `mul_mod`); the readings of
//! a local array then decide from the lines themselves what it holds
//! (`crate::llvm_alloca`), never from the slot's place.

use crate::llvm_target::Target;

/// A numbered line.
type Numbered = (usize, String);

fn alloca(raw: &str, t: Target) -> bool {
    crate::llvm_tail::text(raw)
        .ok()
        .and_then(|line| crate::llvm_gate::gate(line, t).ok())
        .is_some_and(|(p, _)| p == "alloca")
}

/// `f` (its `define` line, then its entry label, then the rest) with
/// `moved` after the `alloca` lines that open the entry block.
pub(crate) fn hoisted(f: Vec<Numbered>, moved: Vec<Numbered>, t: Target) -> Vec<Numbered> {
    if moved.is_empty() {
        return f;
    }
    let mut at = 2;
    while at < f.len() && alloca(&f[at].1, t) {
        at += 1;
    }
    let mut out: Vec<Numbered> = f[..at].to_vec();
    out.extend(moved);
    out.extend(f[at..].iter().cloned());
    out
}
