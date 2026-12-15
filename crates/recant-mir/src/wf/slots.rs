use crate::ids::IdMap;
use crate::ir::{Block, Instr, Link, Proc, Value};
use std::sync::Arc;

pub(crate) type BlockTouched = Option<Arc<Vec<(usize, usize)>>>;

pub(super) const MAX_DENSE_CAP: usize = 4096;

pub(super) fn dense_cap(values: usize, max_id: Option<usize>) -> Option<usize> {
    match max_id {
        None => Some(0),
        Some(m) => {
            let cap = m + 1;
            (cap <= MAX_DENSE_CAP && m < values.saturating_mul(4).saturating_add(64)).then_some(cap)
        }
    }
}

pub(super) fn block_touched_for(
    b: &Block,
    width: usize,
    active: &Option<(Vec<usize>, Vec<bool>)>,
) -> BlockTouched {
    let store_len = active.as_ref().map_or(width, |(slots, _)| slots.len());
    if store_len <= 16 || b.head.values().len() != width || b.tail.values().len() != width {
        return None;
    }
    if b.body.iter().any(|i| matches!(i, Instr::Call { .. })) {
        return None;
    }
    let mut links = b.head.values().iter().zip(b.tail.values()).enumerate();
    let mut touched = vec![false; store_len];
    let mut head_slot: IdMap<Value, usize> = IdMap::default();
    for (st_idx, flag) in touched.iter_mut().enumerate() {
        let s = active.as_ref().map_or(st_idx, |(slots, _)| slots[st_idx]);
        let (_, (h, t)) = links
            .find(|(k, _)| *k == s)
            .expect("an active slot is a slot of the store");
        if h != t {
            *flag = true;
        } else {
            head_slot.insert(h, st_idx);
        }
    }
    let mut mark = |v: Value| {
        if let Some(&st_idx) = head_slot.get(&v) {
            touched[st_idx] = true;
        }
    };
    if let Link::Fork(f) = &b.head {
        f.cond.each_value(&mut mark);
    }
    for ins in &b.body {
        match ins {
            Instr::Update { src, e, .. } => {
                mark(*src);
                e.each_value(&mut mark);
            }
            Instr::Mem { src, addr, .. } => {
                mark(*src);
                addr.each_value(&mut mark);
            }
            Instr::Swap { src, .. } => {
                mark(src.0);
                mark(src.1);
            }
            Instr::Flag { src, .. } => mark(*src),
            Instr::Call { .. } => {}
        }
    }
    if let Link::Fork(f) = &b.tail {
        f.cond.each_value(&mut mark);
    }
    let pairs: Vec<(usize, usize)> = (0..store_len)
        .filter(|&st_idx| touched[st_idx])
        .map(|st_idx| {
            (
                st_idx,
                active.as_ref().map_or(st_idx, |(slots, _)| slots[st_idx]),
            )
        })
        .collect();
    (pairs.len() * 2 < store_len).then(|| Arc::new(pairs))
}

pub(super) fn active_slots(
    p: &Proc,
    width: usize,
    is_main: bool,
) -> Option<(Vec<usize>, Vec<bool>)> {
    if is_main || width <= 32 {
        return None;
    }
    if p.blocks
        .iter()
        .flat_map(|b| &b.body)
        .any(|i| matches!(i, Instr::Call { .. }))
    {
        return None;
    }
    let mut active = vec![false; width];
    let mut head_slot: IdMap<Value, usize> = IdMap::default();
    for b in &p.blocks {
        head_slot.clear();
        let mut tail = b.tail.values().iter();
        for (s, v) in b.head.values().iter().enumerate() {
            if tail
                .next()
                .expect("a tail passes as many values as its head")
                != v
            {
                active[s] = true;
            } else if !active[s] {
                head_slot.insert(v, s);
            }
        }
        let mut mark = |v: Value| {
            if let Some(&s) = head_slot.get(&v) {
                active[s] = true;
            }
        };
        if let Link::Fork(f) = &b.head {
            f.cond.each_value(&mut mark);
        }
        for ins in &b.body {
            match ins {
                Instr::Update { e, .. } | Instr::Mem { addr: e, .. } => e.each_value(&mut mark),
                Instr::Swap { .. } | Instr::Flag { .. } | Instr::Call { .. } => {}
            }
        }
        if let Link::Fork(f) = &b.tail {
            f.cond.each_value(&mut mark);
        }
    }
    let slots: Vec<usize> = (0..width).filter(|&s| active[s]).collect();
    (slots.len() * 2 < width).then_some((slots, active))
}
