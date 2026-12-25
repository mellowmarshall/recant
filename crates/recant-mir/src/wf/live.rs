use crate::ids::IdMap;
use crate::ir::{Block, Value, Values};

const EXTRA_SLOTS: usize = 64;
const MAX_WINDOW: usize = 4096;

pub(super) struct LiveTable<T> {
    base: u32,
    dense: Vec<Option<T>>,
    dense_live: usize,
    sparse: IdMap<Value, T>,
}

impl<T: Copy> LiveTable<T> {
    pub(super) fn new() -> Self {
        Self {
            base: 0,
            dense: Vec::new(),
            dense_live: 0,
            sparse: IdMap::default(),
        }
    }

    #[inline]
    pub(super) fn is_empty(&self) -> bool {
        self.dense_live == 0 && self.sparse.is_empty()
    }

    pub(super) fn prepare_block(&mut self, block: &Block, width: usize) {
        if self.dense_live != 0 {
            self.dense.fill(None);
            self.dense_live = 0;
        }
        if !self.sparse.is_empty() {
            self.sparse.clear();
        }
        let head = block.head.values();
        let bounds = values_min_max(head);
        let head_span = bounds.map(|(lo, hi)| (u64::from(hi) - u64::from(lo)) + 1);
        let desired = match head_span {
            Some(span) if span <= MAX_WINDOW as u64 => (span as usize)
                .saturating_add(block.body.len())
                .saturating_add(EXTRA_SLOTS)
                .min(MAX_WINDOW),
            _ => width
                .saturating_add(block.body.len())
                .saturating_add(width.min(EXTRA_SLOTS))
                .min(MAX_WINDOW),
        };
        if self.dense.len() < desired {
            self.dense.resize(desired, None);
        }
        let len = self.dense.len() as u32;
        if len == 0 {
            self.base = 0;
        } else if let Some((lo, hi)) = bounds
            && hi - lo < len
        {
            self.base = lo;
        } else {
            self.base = anchor_block(head, block.tail.values(), len);
        }
    }

    #[inline]
    pub(super) fn reanchor_if_empty(&mut self, vs: &Values) {
        let len = self.dense.len() as u32;
        if len == 0 || !self.is_empty() {
            return;
        }
        if let Some((lo, hi)) = values_min_max(vs)
            && hi - lo < len
        {
            self.base = lo;
        } else {
            self.base = anchor_slice(vs, len);
        }
    }

    #[inline]
    pub(super) fn insert(&mut self, v: Value, val: T) {
        let off = v.0.wrapping_sub(self.base) as usize;
        if let Some(slot) = self.dense.get_mut(off) {
            if slot.replace(val).is_none() {
                self.dense_live += 1;
            }
        } else {
            self.insert_sparse(v, val);
        }
    }

    #[inline(never)]
    fn insert_sparse(&mut self, v: Value, val: T) {
        self.sparse.insert(v, val);
    }

    #[inline]
    pub(super) fn insert_fresh_span(&mut self, first: Value, len: usize, val: T) -> bool {
        let off = first.0.wrapping_sub(self.base) as usize;
        if len <= self.dense.len() && off <= self.dense.len() - len {
            debug_assert!(self.dense[off..off + len].iter().all(Option::is_none));
            self.dense[off..off + len].fill(Some(val));
            self.dense_live += len;
            true
        } else {
            false
        }
    }

    #[inline]
    pub(super) fn remove(&mut self, v: Value) -> Option<T> {
        let off = v.0.wrapping_sub(self.base) as usize;
        if let Some(slot) = self.dense.get_mut(off) {
            let prev = slot.take();
            if prev.is_some() {
                self.dense_live -= 1;
            }
            prev
        } else {
            self.remove_sparse(v)
        }
    }

    #[inline(never)]
    fn remove_sparse(&mut self, v: Value) -> Option<T> {
        self.sparse.remove(&v)
    }

    #[inline]
    pub(super) fn contains(&self, v: Value) -> bool {
        let off = v.0.wrapping_sub(self.base) as usize;
        if let Some(slot) = self.dense.get(off) {
            slot.is_some()
        } else {
            self.contains_sparse(v)
        }
    }

    #[inline(never)]
    fn contains_sparse(&self, v: Value) -> bool {
        self.sparse.contains_key(&v)
    }

    #[inline]
    pub(super) fn consume_span(
        &mut self,
        first: Value,
        len: usize,
        mut on_run: impl FnMut(Value, usize, T),
        mut on_missing: impl FnMut(Value),
    ) -> bool
    where
        T: PartialEq,
    {
        let off = first.0.wrapping_sub(self.base) as usize;
        if len > self.dense.len() || off > self.dense.len() - len {
            return false;
        }
        let mut i = 0;
        while i < len {
            match self.dense[off + i].take() {
                Some(def) => {
                    self.dense_live -= 1;
                    let run_start = i;
                    i += 1;
                    while i < len && self.dense[off + i] == Some(def) {
                        self.dense[off + i] = None;
                        self.dense_live -= 1;
                        i += 1;
                    }
                    let run_first = Value(first.0.wrapping_add(run_start as u32));
                    on_run(run_first, i - run_start, def);
                }
                None => {
                    on_missing(Value(first.0.wrapping_add(i as u32)));
                    i += 1;
                }
            }
        }
        true
    }

    pub(super) fn drain_remaining_ids(&mut self, out: &mut Vec<u32>) {
        if self.dense_live != 0 {
            for (off, slot) in self.dense.iter_mut().enumerate() {
                if slot.take().is_some() {
                    out.push(self.base.wrapping_add(off as u32));
                }
            }
            self.dense_live = 0;
        }
        if !self.sparse.is_empty() {
            out.extend(self.sparse.drain().map(|(v, _)| v.0));
        }
    }
}

fn values_min_max(vs: &Values) -> Option<(u32, u32)> {
    let mut lo = u32::MAX;
    let mut hi = 0u32;
    let mut any = false;
    for (first, len) in vs.spans() {
        if len == 0 {
            continue;
        }
        any = true;
        let last = first.0.wrapping_add((len - 1) as u32);
        lo = lo.min(first.0);
        hi = hi.max(last);
    }
    any.then_some((lo, hi))
}

fn anchor_block(head: &Values, tail: &Values, len: u32) -> u32 {
    let h = anchor_slice(head, len);
    if let Some(t0) = tail.first()
        && h.wrapping_sub(t0.0) < len
    {
        return t0.0;
    }
    h
}

fn anchor_slice(vs: &Values, len: u32) -> u32 {
    let Some(v0) = vs.first() else {
        return 0;
    };
    let n = vs.len();
    if n == 1 {
        return v0.0;
    }
    let c0 = v0.0;
    let c1 = vs.at(1).0.wrapping_sub(1);
    if c0 == c1 {
        return c0;
    }
    let last = n - 1;
    let c3 = vs.at(last).0.wrapping_sub(last as u32);
    if c0 == c3 {
        return c0;
    }
    if n == 2 {
        return if c0.wrapping_sub(c1) < len { c1 } else { c0 };
    }
    if c1 == c3 {
        return c1;
    }
    let mid = n / 2;
    let c2 = vs.at(mid).0.wrapping_sub(mid as u32);
    if c0 == c2 {
        return c0;
    }
    if c1 == c2 || c2 == c3 {
        return c2;
    }
    let mut base = c0;
    for cand in [c1, c2, c3] {
        if base.wrapping_sub(cand) < len {
            base = cand;
        }
    }
    base
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::charge::Pos;
    use crate::ir::Link;

    #[test]
    fn live_table_handles_dense_sparse_duplicates_and_wraparound() {
        let mut table = LiveTable::<Pos>::new();
        let head = [
            Value(u32::MAX - 2),
            Value(u32::MAX),
            Value(7),
            Value(500_000),
        ];
        let block = Block {
            head: Link::Ends(head.into()),
            body: Vec::new(),
            tail: Link::Ends(head.into()),
        };
        table.prepare_block(&block, head.len());
        for &v in &head {
            table.insert(v, Pos::Head);
        }
        table.insert(head[0], Pos::Instr(0));
        assert!(table.contains(head[0]));
        assert_eq!(table.remove(head[0]), Some(Pos::Instr(0)));
        assert_eq!(table.remove(head[0]), None);
        assert_eq!(table.remove(head[2]), Some(Pos::Head));
        let mut rem = Vec::new();
        table.drain_remaining_ids(&mut rem);
        rem.sort_unstable();
        assert_eq!(rem, vec![500_000, u32::MAX]);
        assert!(table.is_empty());

        let dense_head: Values = (100..112).map(Value).collect();
        let dense_block = Block {
            head: Link::Ends(dense_head.clone()),
            body: Vec::new(),
            tail: Link::Ends(dense_head),
        };
        table.prepare_block(&dense_block, 12);
        assert!(table.insert_fresh_span(Value(100), 12, Pos::Head));
        assert_eq!(table.remove(Value(105)), Some(Pos::Head));
        table.insert(Value(105), Pos::Instr(2));
        let mut runs = Vec::new();
        let mut missing = Vec::new();
        let ok = table.consume_span(
            Value(100),
            12,
            |v, n, p| runs.push((v, n, p)),
            |v| missing.push(v),
        );
        assert!(ok);
        assert!(missing.is_empty());
        assert_eq!(
            runs,
            vec![
                (Value(100), 5, Pos::Head),
                (Value(105), 1, Pos::Instr(2)),
                (Value(106), 6, Pos::Head),
            ]
        );
        assert!(table.is_empty());
    }
}
