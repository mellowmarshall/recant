#![doc = "Flat per-procedure step accumulator for `crate::analyze`."]

use crate::analyze::{Attribution, Counts, ProcId};
use crate::analyze_sites::PcSites;
use crate::profile::{CLASS_COUNT, Class};
use std::collections::{BTreeMap, HashMap};

const CACHE_LINES: usize = 4;

#[derive(Default)]
struct ProcAccum {
    own: Counts,
    inclusive: Counts,
    cache: [(u32, Counts); CACHE_LINES],
    cache_len: usize,
    evict: usize,
    lines: HashMap<u32, Counts>,
}

impl ProcAccum {
    #[inline]
    fn add_inclusive(&mut self, line: u32, c: usize) {
        self.inclusive[c] += 1;
        for (key, counts) in &mut self.cache[..self.cache_len] {
            if *key == line {
                counts[c] += 1;
                return;
            }
        }
        let slot = if self.cache_len < CACHE_LINES {
            let s = self.cache_len;
            self.cache_len += 1;
            s
        } else {
            let s = self.evict;
            self.evict = (s + 1) % CACHE_LINES;
            self.flush_slot(s);
            s
        };
        let mut fresh = [0; CLASS_COUNT];
        fresh[c] = 1;
        self.cache[slot] = (line, fresh);
    }

    fn flush_slot(&mut self, slot: usize) {
        let (line, counts) = self.cache[slot];
        if counts == [0; CLASS_COUNT] {
            return;
        }
        let entry = self.lines.entry(line).or_default();
        for (dst, src) in entry.iter_mut().zip(counts) {
            *dst += src;
        }
        self.cache[slot].1 = [0; CLASS_COUNT];
    }

    fn flush_cache(&mut self) {
        for slot in 0..self.cache_len {
            self.flush_slot(slot);
        }
        self.cache_len = 0;
        self.evict = 0;
    }

    fn clear(&mut self) {
        self.own = [0; CLASS_COUNT];
        self.inclusive = [0; CLASS_COUNT];
        self.cache_len = 0;
        self.evict = 0;
        self.lines.clear();
    }
}

#[derive(Default)]
pub(crate) struct AttrAccum {
    procs: Vec<ProcAccum>,
    seen: Vec<u64>,
    stamp: u64,
    pisa_calls: Vec<u32>,
    pisa_chain: Vec<ProcId>,
}

impl AttrAccum {
    pub(crate) fn prepare(&mut self, proc_count: usize) {
        let len = proc_count + 1;
        if self.procs.len() < len {
            self.procs.resize_with(len, ProcAccum::default);
            self.seen.resize(len, 0);
        }
    }

    pub(crate) fn clear(&mut self) {
        for slot in &mut self.procs {
            slot.clear();
        }
        self.seen.fill(0);
        self.stamp = 0;
        self.pisa_calls.clear();
        self.pisa_chain.clear();
    }

    pub(crate) fn clear_pisa_chain(&mut self) {
        self.pisa_calls.clear();
        self.pisa_chain.clear();
    }

    #[inline]
    pub(crate) fn add(&mut self, owner: ProcId, line: u32, c: Class, chain: &[ProcId]) {
        record_step(
            &mut self.procs,
            &mut self.seen,
            &mut self.stamp,
            (owner, line, c),
            chain,
        );
    }

    #[inline]
    pub(crate) fn add_pisa(
        &mut self,
        owner: ProcId,
        line: u32,
        c: Class,
        calls: &[u32],
        sites: &PcSites,
    ) {
        if self.pisa_chain.is_empty() || self.pisa_calls.as_slice() != calls {
            self.pisa_calls.clear();
            self.pisa_calls.extend_from_slice(calls);
            self.pisa_chain.clear();
            self.pisa_chain.push(None);
            self.pisa_chain
                .extend(calls.iter().map(|e| sites.proc_of_entry(*e)));
        }
        record_step(
            &mut self.procs,
            &mut self.seen,
            &mut self.stamp,
            (owner, line, c),
            &self.pisa_chain,
        );
    }

    pub(crate) fn finish(&mut self) -> Attribution {
        let mut own = BTreeMap::new();
        let mut inclusive = BTreeMap::new();
        let mut lines = BTreeMap::new();
        for (idx, slot) in self.procs.iter_mut().enumerate() {
            let pid = idx_proc(idx);
            if slot.own != [0; CLASS_COUNT] {
                own.insert(pid, slot.own);
                slot.own = [0; CLASS_COUNT];
            }
            if slot.inclusive != [0; CLASS_COUNT] {
                inclusive.insert(pid, slot.inclusive);
                slot.inclusive = [0; CLASS_COUNT];
            }
            slot.flush_cache();
            for (line, counts) in slot.lines.drain() {
                if counts != [0; CLASS_COUNT] {
                    lines.insert((pid, line), counts);
                }
            }
        }
        self.seen.fill(0);
        self.stamp = 0;
        self.pisa_calls.clear();
        self.pisa_chain.clear();
        Attribution {
            own,
            inclusive,
            lines,
        }
    }
}

#[inline]
fn record_step(
    procs: &mut Vec<ProcAccum>,
    seen: &mut Vec<u64>,
    stamp: &mut u64,
    (owner, line, c): (ProcId, u32, Class),
    chain: &[ProcId],
) {
    let ci = c as usize;
    let oidx = proc_idx(owner);
    if oidx >= procs.len() {
        procs.resize_with(oidx + 1, ProcAccum::default);
        seen.resize(oidx + 1, 0);
    }
    procs[oidx].own[ci] += 1;
    *stamp += 1;
    let cur = *stamp;
    for &p in chain {
        let idx = proc_idx(p);
        if idx >= procs.len() {
            procs.resize_with(idx + 1, ProcAccum::default);
            seen.resize(idx + 1, 0);
        }
        if seen[idx] == cur {
            continue;
        }
        seen[idx] = cur;
        procs[idx].add_inclusive(line, ci);
    }
}

#[inline]
fn proc_idx(p: ProcId) -> usize {
    p.map_or(0, |i| i + 1)
}

#[inline]
fn idx_proc(idx: usize) -> ProcId {
    idx.checked_sub(1)
}
