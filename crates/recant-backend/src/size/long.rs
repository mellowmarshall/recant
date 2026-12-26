use super::NEAR;
use super::long_index::{
    LongIndex, PartLongSummary, ResolvedCall, ResolvedLink, ResolvedLinkKind, ResolvedShort,
    build_from_parts, label_abs_pos, update_index,
};
use super::target::Part;
use crate::far;
use crate::long;
use crate::regs::Layout;
use std::sync::Arc;

fn shift_pos(
    pos: u32,
    before: usize,
    call_pos: &[(u32, u32, u32)],
    chunks: &[i64],
    prefix_total: &[u32],
) -> Option<u32> {
    let mut out = pos.checked_add(prefix_total[before])?;
    if let Some(&(_, _, p_pos)) = call_pos.get(before)
        && p_pos == pos
        && chunks[before] != 0
    {
        let (before_site, _) = long::delta(chunks[before])?;
        out = out.checked_add(before_site)?;
    }
    Some(out)
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum LongCount {
    Exact(u32),
    TooFar,
    Fallback,
}

#[cfg(test)]
pub(super) fn count(layout: Layout, parts: &[Arc<Part>]) -> LongCount {
    count_with_index(layout, parts).0
}

pub(super) fn count_with_index(
    layout: Layout,
    parts: &[Arc<Part>],
) -> (LongCount, Option<Arc<LongIndex>>) {
    if layout.is_scratch() {
        return (LongCount::Fallback, None);
    }
    match build_from_parts(parts) {
        Some(idx) => (idx.result, Some(idx)),
        None => (LongCount::Fallback, None),
    }
}

pub(super) fn count_incremental(
    layout: Layout,
    prev_parts: &[Arc<Part>],
    next_parts: &[Arc<Part>],
    prev: &Arc<LongIndex>,
) -> (LongCount, Option<Arc<LongIndex>>) {
    if layout.is_scratch() {
        return (LongCount::Fallback, None);
    }
    match update_index(prev, prev_parts, next_parts) {
        Some(idx) => (idx.result, Some(idx)),
        None => (LongCount::Fallback, None),
    }
}

pub(super) fn eval_fixpoint(
    base_len: u32,
    part_starts: &[u32],
    summaries: &[Arc<PartLongSummary>],
    calls: &[ResolvedCall],
    shorts: &[ResolvedShort],
    links: &[ResolvedLink],
) -> Option<LongCount> {
    let call_pos: Vec<(u32, u32, u32)> = calls
        .iter()
        .map(|c| {
            (
                label_abs_pos(part_starts, summaries, c.entry),
                label_abs_pos(part_starts, summaries, c.exit),
                label_abs_pos(part_starts, summaries, c.site),
            )
        })
        .collect();

    let mut chunks = vec![0i64; calls.len()];
    let mut next_chunks = vec![0i64; calls.len()];
    let mut prefix_total = vec![0u32; calls.len() + 1];
    let max_rounds = calls.len().saturating_mul(4).saturating_add(16);
    let mut converged = false;

    for _ in 0..max_rounds {
        prefix_total[0] = 0;
        for (i, &k) in chunks.iter().enumerate() {
            let extra = if k == 0 { 0 } else { long::delta(k)?.1 };
            prefix_total[i + 1] = prefix_total[i].checked_add(extra)?;
        }
        let cur_len = base_len.checked_add(prefix_total[calls.len()])?;
        if cur_len > NEAR {
            return None;
        }
        let mut changed = false;
        for (i, (call, &(c_pos, e_pos, p_pos))) in calls.iter().zip(&call_pos).enumerate() {
            let c = shift_pos(c_pos, call.c_before, &call_pos, &chunks, &prefix_total)?;
            let e = shift_pos(e_pos, call.e_before, &call_pos, &chunks, &prefix_total)?;
            let p = shift_pos(p_pos, i, &call_pos, &chunks, &prefix_total)?;
            let now = (chunks[i] != 0).then_some(chunks[i]);
            if let Some(k) = long::needs(
                i64::from(c) - i64::from(p),
                i64::from(e) - i64::from(p),
                now,
            ) {
                long::delta(k)?;
                if now.is_some()
                    && (k.unsigned_abs() <= chunks[i].unsigned_abs()
                        || k.signum() != chunks[i].signum())
                {
                    return None;
                }
                next_chunks[i] = k;
                changed = true;
            } else {
                next_chunks[i] = chunks[i];
            }
        }
        if !changed {
            converged = true;
            break;
        }
        std::mem::swap(&mut chunks, &mut next_chunks);
    }

    if !converged {
        return None;
    }

    let final_len = base_len.checked_add(prefix_total[calls.len()])?;
    if final_len > NEAR {
        return None;
    }

    for s in shorts {
        let s_pos = label_abs_pos(part_starts, summaries, s.s);
        let t_pos = label_abs_pos(part_starts, summaries, s.t);
        let a = shift_pos(s_pos, s.s_before, &call_pos, &chunks, &prefix_total)?;
        let b = shift_pos(t_pos, s.t_before, &call_pos, &chunks, &prefix_total)?;
        if !far::fits(i64::from(b) - i64::from(a)) {
            return None;
        }
    }

    for l in links {
        if let ResolvedLinkKind::Call(ci) = l.kind
            && chunks[ci] != 0
        {
            continue;
        }
        let to_pos = label_abs_pos(part_starts, summaries, l.to);
        let from_pos = label_abs_pos(part_starts, summaries, l.from);
        let a = shift_pos(to_pos, l.to_before, &call_pos, &chunks, &prefix_total)?;
        let b = shift_pos(from_pos, l.from_before, &call_pos, &chunks, &prefix_total)?;
        if !long::fits(i64::from(a) - i64::from(b)) {
            return Some(LongCount::TooFar);
        }
    }

    for (i, (call, &(c_pos, e_pos, p_pos))) in calls.iter().zip(&call_pos).enumerate() {
        let k = chunks[i];
        if k == 0 {
            continue;
        }
        let c = shift_pos(c_pos, call.c_before, &call_pos, &chunks, &prefix_total)?;
        let e = shift_pos(e_pos, call.e_before, &call_pos, &chunks, &prefix_total)?;
        let p = shift_pos(p_pos, i, &call_pos, &chunks, &prefix_total)?;
        if !long::fits(i64::from(c) - i64::from(p) - k) || !long::fits(i64::from(e) - i64::from(c))
        {
            return Some(LongCount::TooFar);
        }
    }

    if !chunks.iter().any(|&k| k != 0) {
        return None;
    }

    Some(LongCount::Exact(final_len))
}

#[cfg(test)]
#[path = "long_tests.rs"]
mod tests;
