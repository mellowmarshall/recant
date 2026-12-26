//! Emission order: where each block of a procedure is laid out (crate
//! README, Control flow). The `begin` block comes first, then the others
//! in R-MIR order, except that canonical lowered `if` diamonds defer one
//! arm out-of-line (#692) and some loops defer their return part
//! out-of-line (`defer_return`, #743, #770, #784), so that the other arm
//! or the loop's exit falls through.

use recant_mir::ids::IdMap;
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

struct Index {
    jump_head: IdMap<Label, usize>,
    if_fork_l0: IdMap<Label, usize>,
    if_fork_l1: IdMap<Label, usize>,
    loop_tops: IdMap<Label, usize>,
}

impl Index {
    fn of(blocks: &[Arc<Block>], base: &[usize]) -> Self {
        let mut jump_head = IdMap::default();
        let mut if_fork_l0 = IdMap::default();
        let mut if_fork_l1 = IdMap::default();
        for (pos, &k) in base.iter().enumerate() {
            match &blocks[k].head {
                Link::Jump(l, _) => {
                    jump_head.entry(*l).or_insert(pos);
                }
                Link::Fork(g) if g.region == Region::If => {
                    if_fork_l0.entry(g.labels[0]).or_insert(pos);
                    if_fork_l1.entry(g.labels[1]).or_insert(pos);
                }
                _ => {}
            }
        }
        Self {
            jump_head,
            if_fork_l0,
            if_fork_l1,
            loop_tops: IdMap::default(),
        }
    }

    fn record_emitted(&mut self, blocks: &[Arc<Block>], b_idx: usize) {
        if let Link::Fork(g) = &blocks[b_idx].head
            && g.region == Region::Loop
        {
            self.loop_tops.entry(g.labels[1]).or_insert(b_idx);
        }
    }
}

/// The R-MIR index of each block of `p` in emission order: the `begin`
/// block first, then the others in R-MIR order, except that canonical lowered
/// `if` diamonds (forward or inverted) defer one arm out-of-line to the end of
/// the procedure (`else` when `prefers_negate` — or, for a forward `if`, when
/// the entry is a nonzero literal (`single_trip`) and the join `prefers_negate`
/// — so `then` falls through with `negate = true`; `then` otherwise, so `else`
/// falls through with `negate = false`, #692, #2211), and a loop's return part
/// is deferred out-of-line when it runs once or exits on a nonzero equality,
/// or, in a memory module (`stops`), on a zero equality (`defer_return`, #743,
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
    let mut idx = Index::of(&p.blocks, &base);
    let mut out = Vec::with_capacity(p.blocks.len());
    let mut deferred: VecDeque<(usize, usize)> = VecDeque::new();
    order_slice(
        &p.blocks,
        &base,
        (0, base.len()),
        &mut idx,
        &mut out,
        &mut deferred,
        stops,
    );
    while let Some(range) = deferred.pop_front() {
        order_slice(
            &p.blocks,
            &base,
            range,
            &mut idx,
            &mut out,
            &mut deferred,
            stops,
        );
    }
    out
}

/// Lay out `base[lo..hi]` of block indices into `out`, deferring one arm of each
/// canonical `if` diamond to `deferred` (`else` when `prefers_negate` — or,
/// for a forward `if`, when `single_trip(&f.cond) && prefers_negate(&g.cond)`
/// — and `then` otherwise, preserving `slice[0]` first and `slice[len - 1]`
/// last in `out`); `stops` as [`emission_order`].
fn order_slice(
    blocks: &[Arc<Block>],
    base: &[usize],
    (lo, hi): (usize, usize),
    idx: &mut Index,
    out: &mut Vec<usize>,
    deferred: &mut VecDeque<(usize, usize)>,
    stops: bool,
) {
    let is_jump = |k: usize, want: Label| matches!(blocks[k].head, Link::Jump(l, _) if l == want);
    let tail_jump = |k: usize, want: Label| matches!(blocks[k].tail, Link::Jump(l, _) if l == want);
    let mut i = lo;
    while i < hi {
        let b_idx = base[i];
        out.push(b_idx);
        idx.record_emitted(blocks, b_idx);
        if let Some(r_end) = defer_return(blocks, &base[lo..hi], i - lo, &idx.loop_tops, stops) {
            let abs_end = lo + r_end;
            deferred.push_back((i + 1, abs_end + 1));
            i = abs_end + 1;
            continue;
        }
        if let Link::Fork(f) = &blocks[b_idx].tail
            && f.region == Region::If
            && i + 1 < hi
        {
            // Forward lowered `if`: [b, then..., else..., join].
            if is_jump(base[i + 1], f.labels[0])
                && let Some(&e_pos) = idx.jump_head.get(&f.labels[1])
                && e_pos >= i + 2
                && e_pos < hi
                && let Link::Jump(tl, _) = blocks[base[e_pos - 1]].tail
                && let Some(&j_pos) = idx.if_fork_l0.get(&tl)
                && j_pos > e_pos
                && j_pos < hi
                && let Link::Fork(g) = &blocks[base[j_pos]].head
                && tail_jump(base[j_pos - 1], g.labels[1])
            {
                if prefers_negate(&f.cond)
                    || (crate::regs::single_trip(&f.cond) && prefers_negate(&g.cond))
                {
                    order_slice(blocks, base, (i + 1, e_pos), idx, out, deferred, stops);
                    deferred.push_back((e_pos, j_pos));
                    i = j_pos;
                } else {
                    deferred.push_back((i + 1, e_pos));
                    i = e_pos;
                }
                continue;
            }
            // Inverted lowered `if`: [inv(after), inv(else)..., inv(then)..., inv(before)].
            if is_jump(base[i + 1], f.labels[1])
                && let Some(&t_pos) = idx.jump_head.get(&f.labels[0])
                && t_pos >= i + 2
                && t_pos < hi
                && let Link::Jump(tl, _) = blocks[base[t_pos - 1]].tail
                && let Some(&j_pos) = idx.if_fork_l1.get(&tl)
                && j_pos > t_pos
                && j_pos < hi
                && let Link::Fork(g) = &blocks[base[j_pos]].head
                && tail_jump(base[j_pos - 1], g.labels[0])
            {
                if prefers_negate(&g.cond) {
                    deferred.push_back((i + 1, t_pos));
                    i = t_pos;
                } else {
                    order_slice(blocks, base, (i + 1, t_pos), idx, out, deferred, stops);
                    deferred.push_back((t_pos, j_pos));
                    i = j_pos;
                }
                continue;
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
    loop_tops: &IdMap<Label, usize>,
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
    let (r_end, g) = (i + 1..slice.len()).find_map(|k| match blocks[slice[k]].tail {
        Link::Jump(back, _) => loop_tops.get(&back).and_then(|&tb| match &blocks[tb].head {
            Link::Fork(g) => Some((k, g)),
            _ => None,
        }),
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
