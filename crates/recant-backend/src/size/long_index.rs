use super::NEAR;
use super::long::{LongCount, eval_fixpoint};
use super::target::Part;
use std::collections::HashMap;
use std::sync::Arc;

#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct PartLongSummary {
    len: u32,
    labels: Vec<(String, u32)>,
    calls: Vec<[String; 3]>,
    shorts: Vec<(String, String)>,
    links: Vec<(String, String)>,
    has_label_at_0: bool,
    has_label_at_last: bool,
}

impl PartLongSummary {
    fn from_part(part: &Part) -> Option<Self> {
        let pass = part.passes.last()?;
        if !pass.spans_ok() {
            return None;
        }
        let mut labels = Vec::new();
        let mut calls = Vec::new();
        let mut shorts = Vec::new();
        let mut links = Vec::new();
        let mut target_len = 0u32;
        for piece in &pass.pieces {
            for (l, o) in &piece.labels {
                if *o >= piece.len {
                    return None;
                }
                let local_off = target_len.checked_add(*o)?;
                labels.push((l.clone(), local_off));
            }
            calls.extend(piece.calls.iter().cloned());
            shorts.extend(piece.shorts.iter().cloned());
            links.extend(piece.links.iter().cloned());
            target_len = target_len.checked_add(piece.len)?;
        }
        if target_len != part.len {
            return None;
        }
        let has_label_at_0 = target_len > 0 && labels.iter().any(|(_, o)| *o == 0);
        let has_label_at_last = target_len > 0 && labels.iter().any(|(_, o)| *o + 1 == target_len);
        Some(Self {
            len: target_len,
            labels,
            calls,
            shorts,
            links,
            has_label_at_0,
            has_label_at_last,
        })
    }

    fn same_names_and_topology(&self, other: &Self) -> bool {
        self.labels.len() == other.labels.len()
            && self.calls == other.calls
            && self.shorts == other.shorts
            && self.links == other.links
            && self
                .labels
                .iter()
                .zip(&other.labels)
                .all(|((a, _), (b, _))| a == b)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct LabelRef {
    part: u32,
    idx: u32,
}

#[derive(Clone, Copy, Debug)]
pub(super) struct ResolvedCall {
    pub(super) entry: LabelRef,
    pub(super) exit: LabelRef,
    pub(super) site: LabelRef,
    pub(super) c_before: usize,
    pub(super) e_before: usize,
}

#[derive(Clone, Copy, Debug)]
pub(super) struct ResolvedShort {
    pub(super) s: LabelRef,
    pub(super) t: LabelRef,
    pub(super) s_before: usize,
    pub(super) t_before: usize,
}

#[derive(Clone, Copy, Debug)]
pub(super) enum ResolvedLinkKind {
    Fixed,
    Call(usize),
}

#[derive(Clone, Copy, Debug)]
pub(super) struct ResolvedLink {
    pub(super) to: LabelRef,
    pub(super) from: LabelRef,
    pub(super) to_before: usize,
    pub(super) from_before: usize,
    pub(super) kind: ResolvedLinkKind,
}

#[derive(Clone, Debug)]
pub(super) struct LongIndex {
    part_summaries: Vec<Arc<PartLongSummary>>,
    calls: Arc<Vec<ResolvedCall>>,
    shorts: Arc<Vec<ResolvedShort>>,
    links: Arc<Vec<ResolvedLink>>,
    pub(super) result: LongCount,
}

#[inline]
pub(super) fn label_abs_pos(
    part_starts: &[u32],
    summaries: &[Arc<PartLongSummary>],
    r: LabelRef,
) -> u32 {
    part_starts[r.part as usize] + summaries[r.part as usize].labels[r.idx as usize].1
}

fn compute_part_starts(summaries: &[Arc<PartLongSummary>]) -> Option<(Vec<u32>, u32)> {
    let mut part_starts = Vec::with_capacity(summaries.len());
    let mut base_len = 0u32;
    for s in summaries {
        part_starts.push(base_len);
        base_len = base_len.checked_add(s.len)?;
        if base_len > NEAR {
            return None;
        }
    }
    Some((part_starts, base_len))
}

fn label_collides_call(
    lref: LabelRef,
    pos: u32,
    calls: &[ResolvedCall],
    call_p_pos: &[u32],
) -> bool {
    let j = call_p_pos.partition_point(|&p| p < pos);
    if let Some(&p) = call_p_pos.get(j) {
        if p == pos {
            if calls[j].site != lref {
                return true;
            }
        } else if pos + 1 == p {
            return true;
        }
    }
    j > 0 && call_p_pos[j - 1] + 1 == pos
}

pub(super) fn build_from_parts(parts: &[Arc<Part>]) -> Option<Arc<LongIndex>> {
    let mut summaries = Vec::with_capacity(parts.len());
    for part in parts {
        summaries.push(Arc::new(PartLongSummary::from_part(part)?));
    }
    build_from_summaries(summaries).map(Arc::new)
}

fn build_from_summaries(summaries: Vec<Arc<PartLongSummary>>) -> Option<LongIndex> {
    let (part_starts, base_len) = compute_part_starts(&summaries)?;
    let total_labels: usize = summaries.iter().map(|s| s.labels.len()).sum();
    let total_calls: usize = summaries.iter().map(|s| s.calls.len()).sum();
    if total_calls == 0 {
        return None;
    }
    let mut label_ref: HashMap<&str, (LabelRef, u32)> = HashMap::with_capacity(total_labels);
    for (pi, s) in summaries.iter().enumerate() {
        for (li, (name, local_off)) in s.labels.iter().enumerate() {
            let pos = part_starts[pi].checked_add(*local_off)?;
            let lref = LabelRef {
                part: pi as u32,
                idx: li as u32,
            };
            if label_ref.insert(name.as_str(), (lref, pos)).is_some() {
                return None;
            }
        }
    }

    let mut calls = Vec::with_capacity(total_calls);
    let mut call_p_pos = Vec::with_capacity(total_calls);
    let mut site_by_name: HashMap<&str, usize> = HashMap::with_capacity(total_calls);
    let mut prev_end = 0u32;
    let mut idx = 0usize;
    for s in &summaries {
        for [entry, exit, site] in &s.calls {
            let &(entry_ref, _) = label_ref.get(entry.as_str())?;
            let &(exit_ref, _) = label_ref.get(exit.as_str())?;
            let &(site_ref, p_pos) = label_ref.get(site.as_str())?;
            if p_pos < 1 || p_pos.checked_add(1)? >= base_len {
                return None;
            }
            if idx > 0 && p_pos - 1 < prev_end {
                return None;
            }
            prev_end = p_pos.checked_add(2)?;
            if site_by_name.insert(site.as_str(), idx).is_some() {
                return None;
            }
            calls.push(ResolvedCall {
                entry: entry_ref,
                exit: exit_ref,
                site: site_ref,
                c_before: 0,
                e_before: 0,
            });
            call_p_pos.push(p_pos);
            idx += 1;
        }
    }

    for &(lref, pos) in label_ref.values() {
        if label_collides_call(lref, pos, &calls, &call_p_pos) {
            return None;
        }
    }

    for (i, call) in calls.iter_mut().enumerate() {
        let c_pos = label_abs_pos(&part_starts, &summaries, call.entry);
        let e_pos = label_abs_pos(&part_starts, &summaries, call.exit);
        let p_pos = call_p_pos[i];
        if c_pos == p_pos || e_pos == p_pos {
            return None;
        }
        call.c_before = call_p_pos.partition_point(|&p| p < c_pos);
        call.e_before = call_p_pos.partition_point(|&p| p < e_pos);
    }

    let total_shorts: usize = summaries.iter().map(|s| s.shorts.len()).sum();
    let mut shorts = Vec::with_capacity(total_shorts);
    for s in &summaries {
        for (src, dst) in &s.shorts {
            let &(s_ref, s_pos) = label_ref.get(src.as_str())?;
            let &(t_ref, t_pos) = label_ref.get(dst.as_str())?;
            shorts.push(ResolvedShort {
                s: s_ref,
                t: t_ref,
                s_before: call_p_pos.partition_point(|&p| p < s_pos),
                t_before: call_p_pos.partition_point(|&p| p < t_pos),
            });
        }
    }

    let total_links: usize = summaries.iter().map(|s| s.links.len()).sum();
    let mut links = Vec::with_capacity(total_links);
    for s in &summaries {
        for (to, from) in &s.links {
            let &(to_ref, to_pos) = label_ref.get(to.as_str())?;
            let &(from_ref, from_pos) = label_ref.get(from.as_str())?;
            let kind = match site_by_name.get(from.as_str()) {
                Some(&ci) if to_ref == calls[ci].entry || to_ref == calls[ci].exit => {
                    ResolvedLinkKind::Call(ci)
                }
                _ => ResolvedLinkKind::Fixed,
            };
            links.push(ResolvedLink {
                to: to_ref,
                from: from_ref,
                to_before: call_p_pos.partition_point(|&p| p < to_pos),
                from_before: call_p_pos.partition_point(|&p| p < from_pos),
                kind,
            });
        }
    }

    let result = eval_fixpoint(base_len, &part_starts, &summaries, &calls, &shorts, &links)?;
    Some(LongIndex {
        part_summaries: summaries,
        calls: Arc::new(calls),
        shorts: Arc::new(shorts),
        links: Arc::new(links),
        result,
    })
}

pub(super) fn update_index(
    prev: &Arc<LongIndex>,
    prev_parts: &[Arc<Part>],
    next_parts: &[Arc<Part>],
) -> Option<Arc<LongIndex>> {
    if prev_parts.len() != next_parts.len() || prev.part_summaries.len() != next_parts.len() {
        return build_from_parts(next_parts);
    }
    let changed: Vec<usize> = prev_parts
        .iter()
        .zip(next_parts)
        .enumerate()
        .filter_map(|(pi, (a, b))| (!Arc::ptr_eq(a, b)).then_some(pi))
        .collect();
    if changed.is_empty() {
        return Some(Arc::clone(prev));
    }

    let mut new_sums = Vec::with_capacity(changed.len());
    for &pi in &changed {
        new_sums.push((pi, PartLongSummary::from_part(&next_parts[pi])?));
    }
    if new_sums
        .iter()
        .all(|(pi, s)| *s == *prev.part_summaries[*pi])
    {
        return Some(Arc::clone(prev));
    }

    let mut summaries = prev.part_summaries.clone();
    let mut is_changed = vec![false; next_parts.len()];
    let mut same_topo = true;
    for (pi, s) in new_sums {
        is_changed[pi] = true;
        same_topo &= s.same_names_and_topology(&prev.part_summaries[pi]);
        summaries[pi] = Arc::new(s);
    }
    if !same_topo {
        return build_from_summaries(summaries).map(Arc::new);
    }

    let (part_starts, base_len) = compute_part_starts(&summaries)?;
    let mut call_p_pos = Vec::with_capacity(prev.calls.len());
    let mut prev_end = 0u32;
    for (idx, call) in prev.calls.iter().enumerate() {
        let p_pos = label_abs_pos(&part_starts, &summaries, call.site);
        if p_pos < 1 || p_pos.checked_add(1)? >= base_len {
            return None;
        }
        if idx > 0 && p_pos - 1 < prev_end {
            return None;
        }
        prev_end = p_pos.checked_add(2)?;
        call_p_pos.push(p_pos);
    }

    for &pi in &changed {
        for (li, (_, local_off)) in summaries[pi].labels.iter().enumerate() {
            let pos = part_starts[pi] + *local_off;
            let lref = LabelRef {
                part: pi as u32,
                idx: li as u32,
            };
            if label_collides_call(lref, pos, &prev.calls, &call_p_pos) {
                return None;
            }
        }
    }

    for call in prev.calls.iter() {
        let cp = call.site.part as usize;
        let o_site = summaries[cp].labels[call.site.idx as usize].1;
        if o_site == 0
            && let Some(q) = (0..cp).rfind(|&q| summaries[q].len > 0)
            && summaries[q].has_label_at_last
        {
            return None;
        }
        if o_site + 1 == summaries[cp].len
            && let Some(q) = (cp + 1..summaries.len()).find(|&q| summaries[q].len > 0)
            && summaries[q].has_label_at_0
        {
            return None;
        }
    }

    let mut calls = Arc::clone(&prev.calls);
    for (i, &call) in prev.calls.iter().enumerate() {
        let c_pos = label_abs_pos(&part_starts, &summaries, call.entry);
        let e_pos = label_abs_pos(&part_starts, &summaries, call.exit);
        let p_pos = call_p_pos[i];
        if c_pos == p_pos || e_pos == p_pos {
            return None;
        }
        let cb = if is_changed[call.entry.part as usize] {
            call_p_pos.partition_point(|&p| p < c_pos)
        } else {
            call.c_before
        };
        let eb = if is_changed[call.exit.part as usize] {
            call_p_pos.partition_point(|&p| p < e_pos)
        } else {
            call.e_before
        };
        if cb != call.c_before || eb != call.e_before {
            let slot = &mut Arc::make_mut(&mut calls)[i];
            slot.c_before = cb;
            slot.e_before = eb;
        }
    }

    let mut shorts = Arc::clone(&prev.shorts);
    for (i, &s) in prev.shorts.iter().enumerate() {
        let sb = if is_changed[s.s.part as usize] {
            let pos = label_abs_pos(&part_starts, &summaries, s.s);
            call_p_pos.partition_point(|&p| p < pos)
        } else {
            s.s_before
        };
        let tb = if is_changed[s.t.part as usize] {
            let pos = label_abs_pos(&part_starts, &summaries, s.t);
            call_p_pos.partition_point(|&p| p < pos)
        } else {
            s.t_before
        };
        if sb != s.s_before || tb != s.t_before {
            let slot = &mut Arc::make_mut(&mut shorts)[i];
            slot.s_before = sb;
            slot.t_before = tb;
        }
    }

    let mut links = Arc::clone(&prev.links);
    for (i, &l) in prev.links.iter().enumerate() {
        let to_b = if is_changed[l.to.part as usize] {
            let pos = label_abs_pos(&part_starts, &summaries, l.to);
            call_p_pos.partition_point(|&p| p < pos)
        } else {
            l.to_before
        };
        let from_b = if is_changed[l.from.part as usize] {
            let pos = label_abs_pos(&part_starts, &summaries, l.from);
            call_p_pos.partition_point(|&p| p < pos)
        } else {
            l.from_before
        };
        if to_b != l.to_before || from_b != l.from_before {
            let slot = &mut Arc::make_mut(&mut links)[i];
            slot.to_before = to_b;
            slot.from_before = from_b;
        }
    }

    let result = eval_fixpoint(base_len, &part_starts, &summaries, &calls, &shorts, &links)?;
    Some(Arc::new(LongIndex {
        part_summaries: summaries,
        calls,
        shorts,
        links,
        result,
    }))
}
