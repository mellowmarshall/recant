//! The inliner's static `alloca`s called from a later block (#1017): a
//! callee's entry-block `alloca`s, inlined at a call outside the caller's
//! entry block, go to the caller's entry block, as LLVM's own inliner
//! moves static allocas. `poly1305::mac` calls `mul_mod` (its `%t [40 x
//! i8]`) from its loop body `%bb20`.
//!
//! **Where.** The `alloca` lines are renamed as every callee line is
//! (`crate::inline`) and placed, in the callee's order, right after the
//! run of `alloca` lines that opens the caller's entry block (after its
//! label); every other callee line stays where the call was. An `alloca`
//! of the subset has a constant size, so its slot is the same at every
//! pass of the call site: the callee's own lines (`llvm.lifetime.start`,
//! a `memset`) give it its value at each call, as they did before.
//!
//! recant-smt moves them apart (`llvm_inline_hoist`), to the same place.

use crate::lex::Tok;
use crate::target::Target;

/// A line and its line in the module.
type Line = (usize, String);

/// Whether line `raw` is an `alloca` of the gate.
pub(crate) fn is_alloca(raw: &str, target: Target) -> bool {
    let t = crate::line::text(raw).ok();
    let g = t.and_then(|t| crate::gate::gate(t, target).ok());
    g.is_some_and(|(p, _): (&str, Vec<Tok>)| p == "alloca")
}

/// `body` (its `define` line first, then its entry label) with `hoisted`
/// placed after the `alloca` lines that open its entry block.
pub(crate) fn place(mut body: Vec<Line>, hoisted: Vec<Line>, target: Target) -> Vec<Line> {
    if hoisted.is_empty() {
        return body;
    }
    let at = 2 + body[2..]
        .iter()
        .take_while(|(_, l)| is_alloca(l, target))
        .count();
    body.splice(at..at, hoisted);
    body
}
