use super::NEAR;
use super::target::Part;
use crate::far;
use crate::long;
use crate::regs::Layout;
use std::collections::HashMap;
use std::sync::Arc;

struct CallInfo<'a> {
    entry: &'a str,
    exit: &'a str,
    site: &'a str,
    c_pos: u32,
    e_pos: u32,
    p_pos: u32,
    c_before: usize,
    e_before: usize,
}

struct ShortInfo {
    s_pos: u32,
    t_pos: u32,
    s_before: usize,
    t_before: usize,
}

enum LinkKind {
    Fixed,
    Call(usize),
}

struct LinkInfo {
    to_pos: u32,
    from_pos: u32,
    to_before: usize,
    from_before: usize,
    kind: LinkKind,
}

fn shift_pos(
    pos: u32,
    before: usize,
    calls: &[CallInfo<'_>],
    chunks: &[i64],
    prefix_total: &[u32],
) -> Option<u32> {
    let mut out = pos.checked_add(prefix_total[before])?;
    if let Some(c) = calls.get(before)
        && c.p_pos == pos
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

pub(super) fn count(layout: Layout, parts: &[Arc<Part>]) -> LongCount {
    count_inner(layout, parts).unwrap_or(LongCount::Fallback)
}

fn count_inner(layout: Layout, parts: &[Arc<Part>]) -> Option<LongCount> {
    if layout.is_scratch() {
        return None;
    }
    let mut base_len = 0u32;
    let mut label_pos: HashMap<&str, u32> = HashMap::new();
    let mut raw_calls: Vec<(&str, &str, &str)> = Vec::new();
    let mut raw_shorts: Vec<(&str, &str)> = Vec::new();
    let mut raw_links: Vec<(&str, &str)> = Vec::new();

    for part in parts {
        let pass = part.passes.last()?;
        if !pass.spans_ok() {
            return None;
        }
        let mut target_len = 0u32;
        for piece in &pass.pieces {
            let block_start = base_len.checked_add(target_len)?;
            for (l, o) in &piece.labels {
                if *o >= piece.len {
                    return None;
                }
                let pos = block_start.checked_add(*o)?;
                if label_pos.insert(l.as_str(), pos).is_some() {
                    return None;
                }
            }
            for [entry, exit, site] in &piece.calls {
                raw_calls.push((entry.as_str(), exit.as_str(), site.as_str()));
            }
            for (s, t) in &piece.shorts {
                raw_shorts.push((s.as_str(), t.as_str()));
            }
            for (to, from) in &piece.links {
                raw_links.push((to.as_str(), from.as_str()));
            }
            target_len = target_len.checked_add(piece.len)?;
        }
        if target_len != part.len {
            return None;
        }
        base_len = base_len.checked_add(target_len)?;
        if base_len > NEAR {
            return None;
        }
    }

    if raw_calls.is_empty() {
        return None;
    }

    let mut calls = Vec::with_capacity(raw_calls.len());
    let mut site_by_name: HashMap<&str, usize> = HashMap::with_capacity(raw_calls.len());
    let mut prev_end = 0u32;
    for (idx, (entry, exit, site)) in raw_calls.into_iter().enumerate() {
        let c_pos = *label_pos.get(entry)?;
        let e_pos = *label_pos.get(exit)?;
        let p_pos = *label_pos.get(site)?;
        if p_pos < 1 || p_pos.checked_add(1)? >= base_len {
            return None;
        }
        if idx > 0 && p_pos - 1 < prev_end {
            return None;
        }
        prev_end = p_pos.checked_add(2)?;
        if site_by_name.insert(site, idx).is_some() {
            return None;
        }
        calls.push(CallInfo {
            entry,
            exit,
            site,
            c_pos,
            e_pos,
            p_pos,
            c_before: 0,
            e_before: 0,
        });
    }

    for (&name, &pos) in &label_pos {
        let j = calls.partition_point(|c| c.p_pos < pos);
        if let Some(c) = calls.get(j) {
            if c.p_pos == pos {
                if c.site != name {
                    return None;
                }
            } else if pos + 1 == c.p_pos {
                return None;
            }
        }
        if j > 0 && calls[j - 1].p_pos + 1 == pos {
            return None;
        }
    }

    for i in 0..calls.len() {
        let c_pos = calls[i].c_pos;
        let e_pos = calls[i].e_pos;
        let p_pos = calls[i].p_pos;
        if c_pos == p_pos || e_pos == p_pos {
            return None;
        }
        let c_before = calls.partition_point(|c| c.p_pos < c_pos);
        let e_before = calls.partition_point(|c| c.p_pos < e_pos);
        calls[i].c_before = c_before;
        calls[i].e_before = e_before;
    }

    let mut shorts = Vec::with_capacity(raw_shorts.len());
    for (s, t) in raw_shorts {
        let s_pos = *label_pos.get(s)?;
        let t_pos = *label_pos.get(t)?;
        let s_before = calls.partition_point(|c| c.p_pos < s_pos);
        let t_before = calls.partition_point(|c| c.p_pos < t_pos);
        shorts.push(ShortInfo {
            s_pos,
            t_pos,
            s_before,
            t_before,
        });
    }

    let mut links = Vec::with_capacity(raw_links.len());
    for (to, from) in raw_links {
        let to_pos = *label_pos.get(to)?;
        let from_pos = *label_pos.get(from)?;
        let to_before = calls.partition_point(|c| c.p_pos < to_pos);
        let from_before = calls.partition_point(|c| c.p_pos < from_pos);
        let kind = match site_by_name.get(from) {
            Some(&ci) if to == calls[ci].entry || to == calls[ci].exit => LinkKind::Call(ci),
            _ => LinkKind::Fixed,
        };
        links.push(LinkInfo {
            to_pos,
            from_pos,
            to_before,
            from_before,
            kind,
        });
    }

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
        for (i, call) in calls.iter().enumerate() {
            let c = shift_pos(call.c_pos, call.c_before, &calls, &chunks, &prefix_total)?;
            let e = shift_pos(call.e_pos, call.e_before, &calls, &chunks, &prefix_total)?;
            let p = shift_pos(call.p_pos, i, &calls, &chunks, &prefix_total)?;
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

    for s in &shorts {
        let a = shift_pos(s.s_pos, s.s_before, &calls, &chunks, &prefix_total)?;
        let b = shift_pos(s.t_pos, s.t_before, &calls, &chunks, &prefix_total)?;
        if !far::fits(i64::from(b) - i64::from(a)) {
            return None;
        }
    }

    for l in &links {
        if let LinkKind::Call(ci) = l.kind
            && chunks[ci] != 0
        {
            continue;
        }
        let a = shift_pos(l.to_pos, l.to_before, &calls, &chunks, &prefix_total)?;
        let b = shift_pos(l.from_pos, l.from_before, &calls, &chunks, &prefix_total)?;
        if !long::fits(i64::from(a) - i64::from(b)) {
            return Some(LongCount::TooFar);
        }
    }

    for (i, call) in calls.iter().enumerate() {
        let k = chunks[i];
        if k == 0 {
            continue;
        }
        let c = shift_pos(call.c_pos, call.c_before, &calls, &chunks, &prefix_total)?;
        let e = shift_pos(call.e_pos, call.e_before, &calls, &chunks, &prefix_total)?;
        let p = shift_pos(call.p_pos, i, &calls, &chunks, &prefix_total)?;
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
