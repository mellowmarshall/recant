//! A two-word `i64` `phi` (#1017) in the checker's reading beside
//! four-word `i128` values (`crate::llvm_wide128_two`) and in its
//! two-word reading with slice capacities (#507), written apart from
//! `recant_lift::two64_phi`. Trusted code. `%v = phi i64 [ a, %P ], ...`
//! is two 32-bit phis, `%v.lo` then `%v.hi`, of the same predecessors in
//! the same order, each taking the matching word of each incoming value
//! (`a.lo`, `a.hi`; of a constant its low and high 32 bits). A phi picks
//! one incoming value whole by the edge a run takes, and the words of
//! the value picked are the words picked by the same edge, so the pair is
//! the 64-bit phi's two words. The real program is `poly1305::mac`, whose
//! accumulator words meet at its loop's header and after its loop
//! (`crate::llvm_alloca_region`), and `fir::filter_into`, whose
//! accumulator meets at its inner loop's header.

use crate::llvm_ir::Phi;
use crate::llvm_two64_groups::words;

/// The word phis `%v.lo` and `%v.hi` of the 64-bit phi `p`, or `None`
/// when an incoming value has no words (`poison`, `undef`).
pub(crate) fn split(p: &Phi) -> Option<[Phi; 2]> {
    let mut lo = Vec::with_capacity(p.incoming.len());
    let mut hi = Vec::with_capacity(p.incoming.len());
    for (a, from) in &p.incoming {
        let (l, h) = words(a)?;
        lo.push((l, from.clone()));
        hi.push((h, from.clone()));
    }
    let word = |w: &str, incoming| Phi {
        name: format!("{}.{w}", p.name),
        width: 32,
        incoming,
    };
    Some([word("lo", lo), word("hi", hi)])
}
