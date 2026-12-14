use super::F;
use crate::ids::IdMap;
use crate::ir::{Value, Values};

const EXTRA_SLOTS: usize = 64;
const MAX_WINDOW: usize = 4096;

pub(super) struct BlockEnv {
    base: u32,
    dense: Vec<Option<(F, u32)>>,
    dense_live: usize,
    sparse: IdMap<Value, (F, u32)>,
}

impl BlockEnv {
    pub(super) fn new(width: usize) -> Self {
        let cap = if width == 0 {
            0
        } else {
            width.saturating_add(width.min(EXTRA_SLOTS)).min(MAX_WINDOW)
        };
        Self {
            base: 0,
            dense: vec![None; cap],
            dense_live: 0,
            sparse: IdMap::default(),
        }
    }

    #[inline]
    pub(super) fn is_empty(&self) -> bool {
        self.dense_live == 0 && self.sparse.is_empty()
    }

    #[inline]
    pub(super) fn prepare_block(&mut self, head: &Values, tail: &Values) {
        if self.dense_live != 0 {
            self.dense.fill(None);
            self.dense_live = 0;
        }
        if !self.sparse.is_empty() {
            self.sparse.clear();
        }
        self.base = self.anchor_block(head, tail);
    }

    #[inline]
    pub(super) fn reanchor_if_empty(&mut self, vs: &Values) {
        let len = self.dense.len() as u32;
        if len != 0 && self.is_empty() {
            self.base = Self::anchor_slice(vs, len);
        }
    }

    fn anchor_block(&self, head: &Values, tail: &Values) -> u32 {
        let len = self.dense.len() as u32;
        if len == 0 {
            return 0;
        }
        let h = Self::anchor_slice(head, len);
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

    #[inline]
    pub(super) fn insert(&mut self, v: Value, entry: (F, usize)) {
        let packed = (entry.0, entry.1 as u32);
        let off = v.0.wrapping_sub(self.base) as usize;
        if let Some(slot) = self.dense.get_mut(off) {
            if slot.replace(packed).is_none() {
                self.dense_live += 1;
            }
        } else {
            self.insert_sparse(v, packed);
        }
    }

    #[inline(never)]
    fn insert_sparse(&mut self, v: Value, entry: (F, u32)) {
        self.sparse.insert(v, entry);
    }

    #[inline]
    pub(super) fn remove(&mut self, v: Value) -> Option<(F, usize)> {
        let off = v.0.wrapping_sub(self.base) as usize;
        let prev = if let Some(slot) = self.dense.get_mut(off) {
            let prev = slot.take();
            if prev.is_some() {
                self.dense_live -= 1;
            }
            prev
        } else {
            self.remove_sparse(v)
        };
        prev.map(|(f, k)| (f, k as usize))
    }

    #[inline(never)]
    fn remove_sparse(&mut self, v: Value) -> Option<(F, u32)> {
        self.sparse.remove(&v)
    }

    #[inline]
    pub(super) fn get(&self, v: Value) -> Option<(F, usize)> {
        let off = v.0.wrapping_sub(self.base) as usize;
        let got = if let Some(slot) = self.dense.get(off) {
            *slot
        } else {
            self.get_sparse(v)
        };
        got.map(|(f, k)| (f, k as usize))
    }

    #[inline(never)]
    fn get_sparse(&self, v: Value) -> Option<(F, u32)> {
        self.sparse.get(&v).copied()
    }

    pub(super) fn for_each_value(&self, mut f: impl FnMut((F, usize))) {
        if self.dense_live != 0 {
            for &(flag, k) in self.dense.iter().flatten() {
                f((flag, k as usize));
            }
        }
        for &(flag, k) in self.sparse.values() {
            f((flag, k as usize));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::park::charge::ChargeState;

    #[test]
    fn dense_storage_is_bounded_and_independent_of_value_ids() {
        let mut env = BlockEnv::new(4);
        assert_eq!(env.dense.len(), 8);
        let huge_head = [
            Value(u32::MAX - 3),
            Value(u32::MAX),
            Value(7),
            Value(500_000),
        ];
        env.prepare_block(&huge_head.into(), &huge_head.into());
        for (k, &v) in huge_head.iter().enumerate() {
            env.insert(v, (F::Start(k as u32), k));
        }
        assert_eq!(env.dense.len(), 8);
        assert!(env.dense_live > 0);
        assert!(!env.sparse.is_empty());
        for (k, &v) in huge_head.iter().enumerate() {
            assert_eq!(env.get(v), Some((F::Start(k as u32), k)));
        }
        for (k, &v) in huge_head.iter().enumerate() {
            assert_eq!(env.remove(v), Some((F::Start(k as u32), k)));
        }
        assert!(env.is_empty());
        assert_eq!(env.dense.len(), 8);

        let capped = BlockEnv::new(100_000);
        assert_eq!(capped.dense.len(), MAX_WINDOW);

        let empty = BlockEnv::new(0);
        assert_eq!(empty.dense.len(), 0);
    }

    #[test]
    fn anchor_handles_rewritten_head_and_reuses_buffer_across_blocks() {
        let mut env = BlockEnv::new(4);
        let ptr = env.dense.as_ptr();
        let head = [Value(u32::MAX - 10), Value(101), Value(102), Value(103)];
        let tail = [Value(100), Value(101), Value(102), Value(103)];
        env.prepare_block(&head.into(), &tail.into());
        assert_eq!(env.base, 100);
        for (k, &v) in head.iter().enumerate() {
            env.insert(v, (F::Is(ChargeState::Live), k));
        }
        assert_eq!(env.dense_live, 3);
        assert_eq!(env.sparse.len(), 1);
        for &v in &head {
            assert!(env.remove(v).is_some());
        }
        assert!(env.is_empty());

        let next = [Value(10_000), Value(10_001), Value(10_002), Value(10_003)];
        env.prepare_block(&next.into(), &next.into());
        assert_eq!(env.base, 10_000);
        assert_eq!(env.dense.as_ptr(), ptr);
    }
}
