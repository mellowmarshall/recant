//! Emission order: where each block of a procedure is laid out (crate
//! README, Control flow). The `begin` block comes first, then the others
//! in R-MIR order, except that canonical lowered `if` diamonds defer one
//! arm out-of-line (#692) and some loops defer their return part
//! out-of-line (`defer_return`, #743, #770, #784), so that the other arm
//! or the loop's exit falls through.

use recant_mir::ir::{BinOp, Block, Expr, Label, Link, Proc, Region};
use std::collections::VecDeque;
use std::sync::Arc;

/// Whether `e` is cheaper to evaluate negated (`!e` cancels an outer `!` or
/// `==`, e.g. `!v` and `v == 0` branch directly on `v` when `negate = true`,
/// whereas `!!v` and `!(v == 0)` branch directly on `v` when `negate = false`),
/// so keeping `then` inline and deferring `else` out-of-line (`negate = true`
/// at both the fork and the join) is preferred over deferring `then`
/// (`negate = false` at both sides).
pub(crate) fn prefers_negate(e: &Expr) -> bool {
    match e {
        Expr::Bin(BinOp::Eq, ..) => true,
        Expr::Not(inner) => !matches!(inner.as_ref(), Expr::Not(_) | Expr::Bin(BinOp::Eq, ..)),
        _ => false,
    }
}

/// The R-MIR index of each block of `p` in emission order: the `begin`
/// block first, then the others in R-MIR order, except that canonical lowered
/// `if` diamonds (forward or inverted) defer one arm out-of-line to the end of
/// the procedure (`then` when `!prefers_negate`, so `else` falls through with
/// `negate = false`; `else` when `prefers_negate`, so `then` falls through
/// with `negate = true`, #692), and a loop's return part is deferred
/// out-of-line when it runs once or exits on a nonzero equality, or, in a
/// memory module (`stops`), on a zero equality (`defer_return`, #743,
/// #770, #784). The call sites of a target are numbered in this order
/// ([`crate::Target::site`]).
pub fn emission_order(p: &Proc, stops: bool) -> Vec<usize> {
    let begin = p
        .blocks
        .iter()
        .position(|b| matches!(b.head, Link::Ends(_)))
        .unwrap_or(0);
    let mut base = Vec::with_capacity(p.blocks.len());
    base.push(begin);
    base.extend((0..p.blocks.len()).filter(|k| *k != begin));
    let mut out = Vec::with_capacity(p.blocks.len());
    let mut deferred: VecDeque<&[usize]> = VecDeque::new();
    order_slice(&p.blocks, &base, &mut out, &mut deferred, stops);
    while let Some(arm) = deferred.pop_front() {
        order_slice(&p.blocks, arm, &mut out, &mut deferred, stops);
    }
    out
}

/// Lay out `slice` of block indices into `out`, deferring one arm of each
/// canonical `if` diamond to `deferred` (`then` when `!prefers_negate`,
/// `else` when `prefers_negate`, preserving `slice[0]` first and
/// `slice[len - 1]` last in `out`); `stops` as [`emission_order`].
fn order_slice<'a>(
    blocks: &[Arc<Block>],
    slice: &'a [usize],
    out: &mut Vec<usize>,
    deferred: &mut VecDeque<&'a [usize]>,
    stops: bool,
) {
    let is_jump =
        |idx: usize, want: Label| matches!(blocks[idx].head, Link::Jump(l, _) if l == want);
    let tail_jump =
        |idx: usize, want: Label| matches!(blocks[idx].tail, Link::Jump(l, _) if l == want);
    let mut i = 0;
    while i < slice.len() {
        let b_idx = slice[i];
        out.push(b_idx);
        if let Some(r_end) = defer_return(blocks, slice, i, out, stops) {
            deferred.push_back(&slice[i + 1..=r_end]);
            i = r_end + 1;
            continue;
        }
        if let Link::Fork(f) = &blocks[b_idx].tail
            && f.region == Region::If
            && i + 1 < slice.len()
        {
            // Forward lowered `if`: [b, then..., else..., join].
            if is_jump(slice[i + 1], f.labels[0])
                && let Some(e_off) = slice[i + 2..].iter().position(|&k| is_jump(k, f.labels[1]))
            {
                let e_pos = i + 2 + e_off;
                let join = slice[e_pos + 1..].iter().position(|&k| {
                    matches!(
                        &blocks[k].head,
                        Link::Fork(g)
                            if g.region == Region::If
                                && tail_jump(slice[e_pos - 1], g.labels[0])
                    )
                });
                if let Some(j_off) = join {
                    let j_pos = e_pos + 1 + j_off;
                    if let Link::Fork(g) = &blocks[slice[j_pos]].head
                        && tail_jump(slice[j_pos - 1], g.labels[1])
                    {
                        if prefers_negate(&f.cond) {
                            order_slice(blocks, &slice[i + 1..e_pos], out, deferred, stops);
                            deferred.push_back(&slice[e_pos..j_pos]);
                            i = j_pos;
                        } else {
                            deferred.push_back(&slice[i + 1..e_pos]);
                            i = e_pos;
                        }
                        continue;
                    }
                }
            }
            // Inverted lowered `if`: [inv(after), inv(else)..., inv(then)..., inv(before)].
            if is_jump(slice[i + 1], f.labels[1])
                && let Some(t_off) = slice[i + 2..].iter().position(|&k| is_jump(k, f.labels[0]))
            {
                let t_pos = i + 2 + t_off;
                let join = slice[t_pos + 1..].iter().position(|&k| {
                    matches!(
                        &blocks[k].head,
                        Link::Fork(g)
                            if g.region == Region::If
                                && tail_jump(slice[t_pos - 1], g.labels[1])
                    )
                });
                if let Some(j_off) = join {
                    let j_pos = t_pos + 1 + j_off;
                    if let Link::Fork(g) = &blocks[slice[j_pos]].head
                        && tail_jump(slice[j_pos - 1], g.labels[0])
                    {
                        if prefers_negate(&g.cond) {
                            deferred.push_back(&slice[i + 1..t_pos]);
                            i = t_pos;
                        } else {
                            order_slice(blocks, &slice[i + 1..t_pos], out, deferred, stops);
                            deferred.push_back(&slice[t_pos..j_pos]);
                            i = j_pos;
                        }
                        continue;
                    }
                }
            }
        }
        i += 1;
    }
}

/// When `slice[i]` ends with the exit of a loop whose return part is
/// deferred, the position in `slice` of the last block of that part, which
/// starts at `slice[i + 1]` and ends with the jump back to the top (a top
/// already laid out in `out`). Deferring it out-of-line lets the exit label
/// fall through. The return part is deferred when either
///
/// - the loop runs once: its exit condition, or its top's entry assertion,
///   is a nonzero literal, so the back edge never completes, as in the
///   lifter's one-iteration mark and its inverse (#743); or
/// - its exit condition is a nonzero equality `a == b` (no zero side,
///   [`crate::select::is_nonzero_eq`]) and the exit block comes right after
///   the return part: the exit then falls through, so the fork branches on
///   `!(a == b)`, which lowers as `a ^ b` (#769), not on `a == b` (#770); or
/// - in a memory module (`stops`), its exit condition is a zero equality
///   `v == 0` ([`crate::select::is_zero_eq`]) and the exit block comes right
///   after the return part: the fork then branches on `!(v == 0)`, directly
///   on `v`'s register when `v` is resident (#784). Words-only modules keep
///   their order.
pub(super) fn defer_return(
    blocks: &[Arc<Block>],
    slice: &[usize],
    i: usize,
    out: &[usize],
    stops: bool,
) -> Option<usize> {
    let Link::Fork(f) = &blocks[slice[i]].tail else {
        return None;
    };
    if f.region != Region::Loop
        || !matches!(blocks[*slice.get(i + 1)?].head, Link::Jump(l, _) if l == f.labels[1])
    {
        return None;
    }
    let top = |back: Label| {
        out.iter().find_map(|&k| match &blocks[k].head {
            Link::Fork(g) if g.region == Region::Loop && g.labels[1] == back => Some(g),
            _ => None,
        })
    };
    let (r_end, g) = (i + 1..slice.len()).find_map(|k| match blocks[slice[k]].tail {
        Link::Jump(back, _) => top(back).map(|g| (k, g)),
        _ => None,
    })?;
    let exit_next = || {
        slice
            .get(r_end + 1)
            .is_some_and(|&k| matches!(blocks[k].head, Link::Jump(l, _) if l == f.labels[0]))
    };
    let once = crate::regs::single_trip(&f.cond) || crate::regs::single_trip(&g.cond);
    let eq = crate::select::is_nonzero_eq(&f.cond) || (stops && crate::select::is_zero_eq(&f.cond));
    (once || (eq && exit_next())).then_some(r_end)
}
