use crate::ids::IdHasher;
use crate::ir::Value;
use std::collections::HashSet;
use std::hash::BuildHasherDefault;

#[derive(Default)]
pub(super) struct DefinedSet {
    lo: u64,
    hi: u64,
    rest: HashSet<Value, BuildHasherDefault<IdHasher>>,
}

impl DefinedSet {
    #[inline]
    pub(super) fn insert(&mut self, v: Value) -> bool {
        let x = u64::from(v.0);
        if self.lo == self.hi {
            self.lo = x;
            self.hi = x + 1;
            return true;
        }
        if x >= self.lo && x < self.hi {
            return false;
        }
        if x == self.hi {
            self.hi += 1;
            if !self.rest.is_empty() {
                while self.hi <= u64::from(u32::MAX) && self.rest.remove(&Value(self.hi as u32)) {
                    self.hi += 1;
                }
            }
            return true;
        }
        if x + 1 == self.lo {
            self.lo = x;
            if !self.rest.is_empty() {
                while self.lo > 0 && self.rest.remove(&Value((self.lo - 1) as u32)) {
                    self.lo -= 1;
                }
            }
            return true;
        }
        self.rest.insert(v)
    }

    pub(super) fn len(&self) -> usize {
        (self.hi - self.lo) as usize + self.rest.len()
    }

    pub(super) fn max_id(&self) -> Option<usize> {
        if self.lo == self.hi {
            return None;
        }
        let sparse_max = self.rest.iter().map(|v| v.0 as usize).max().unwrap_or(0);
        Some(sparse_max.max((self.hi - 1) as usize))
    }

    pub(super) fn iter(&self) -> impl Iterator<Item = Value> + '_ {
        (self.lo..self.hi)
            .map(|x| Value(x as u32))
            .chain(self.rest.iter().copied())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sequential_and_sparse_values_match_set_semantics() {
        let mut s = DefinedSet::default();
        assert_eq!(s.len(), 0);
        assert_eq!(s.max_id(), None);
        for id in 0..1024u32 {
            assert!(s.insert(Value(id)));
        }
        assert!(s.rest.is_empty());
        assert_eq!(s.len(), 1024);
        assert_eq!(s.max_id(), Some(1023));
        assert!(!s.insert(Value(0)));
        assert!(!s.insert(Value(512)));
        assert!(!s.insert(Value(1023)));

        let mut sparse = DefinedSet::default();
        assert!(sparse.insert(Value(u32::MAX)));
        assert!(!sparse.insert(Value(u32::MAX)));
        assert!(sparse.insert(Value(u32::MAX - 1)));
        assert!(sparse.insert(Value(u32::MAX - 3)));
        assert!(!sparse.insert(Value(u32::MAX - 3)));
        assert!(sparse.insert(Value(u32::MAX - 2)));
        assert!(sparse.rest.is_empty());
        assert_eq!(sparse.len(), 4);
        assert_eq!(sparse.max_id(), Some(u32::MAX as usize));
        let mut all: Vec<u32> = sparse.iter().map(|v| v.0).collect();
        all.sort_unstable();
        assert_eq!(
            all,
            vec![u32::MAX - 3, u32::MAX - 2, u32::MAX - 1, u32::MAX]
        );
    }

    #[test]
    fn out_of_order_insertion_merges_and_rejects_duplicates() {
        let mut s = DefinedSet::default();
        let mut ref_set = HashSet::new();
        for id in [
            10, 12, 11, 8, 9, 10, 11, 12, 1000, 0, 1000, 7, 13, 14, 15, 7,
        ] {
            assert_eq!(s.insert(Value(id)), ref_set.insert(id));
        }
        assert_eq!(s.len(), ref_set.len());
        assert_eq!(s.max_id(), Some(1000));
        let got: HashSet<u32> = s.iter().map(|v| v.0).collect();
        assert_eq!(got, ref_set);
    }
}
