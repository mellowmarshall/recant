use crate::ir::Value;
use std::collections::BTreeMap;

/// The values a check has seen defined, as disjoint runs (#2094): a range
/// that values in order extend, and once one is out of order, each run's
/// first value and the value after its last. A candidate's blocks take
/// new value numbers, so after the optimizer's rewrites most values were
/// outside one dense range, and a set of them grew with the values.
#[derive(Default)]
pub(crate) struct DefinedSet {
    lo: u64,
    hi: u64,
    runs: BTreeMap<u64, u64>,
    count: usize,
}

impl DefinedSet {
    #[inline]
    pub(super) fn insert(&mut self, v: Value) -> bool {
        let x = u64::from(v.0);
        if self.runs.is_empty() {
            if self.lo == self.hi {
                (self.lo, self.hi) = (x, x + 1);
                self.count += 1;
                return true;
            }
            if (self.lo..self.hi).contains(&x) {
                return false;
            }
            if x == self.hi {
                self.hi += 1;
                self.count += 1;
                return true;
            }
            self.runs.insert(self.lo, self.hi);
        }
        self.insert_run(x)
    }

    fn insert_run(&mut self, x: u64) -> bool {
        let left = self.runs.range(..=x).next_back().map(|(&a, &b)| (a, b));
        if left.is_some_and(|(_, end)| end > x) {
            return false;
        }
        let right = self.runs.remove(&(x + 1));
        let (start, end) = match left.filter(|(_, end)| *end == x) {
            Some((a, _)) => (a, right.unwrap_or(x + 1)),
            None => (x, right.unwrap_or(x + 1)),
        };
        self.runs.insert(start, end);
        self.count += 1;
        true
    }

    #[inline]
    pub(super) fn insert_range(&mut self, first: Value, len: usize) -> bool {
        if len == 0 {
            return true;
        }
        let start = u64::from(first.0);
        let Some(end) = start.checked_add(len as u64) else {
            return false;
        };
        if end > (1u64 << 32) {
            return false;
        }
        if self.runs.is_empty() {
            if self.lo == self.hi {
                (self.lo, self.hi) = (start, end);
                self.count += len;
                return true;
            }
            if start == self.hi {
                self.hi = end;
                self.count += len;
                return true;
            }
            if end == self.lo {
                self.lo = start;
                self.count += len;
                return true;
            }
            if start < self.hi && self.lo < end {
                return false;
            }
            self.runs.insert(self.lo, self.hi);
        }
        self.insert_range_runs(start, end, len)
    }

    fn insert_range_runs(&mut self, start: u64, end: u64, len: usize) -> bool {
        let left = self.runs.range(..=start).next_back().map(|(&a, &b)| (a, b));
        if left.is_some_and(|(_, b)| b > start) {
            return false;
        }
        let next = self.runs.range(start..).next();
        if next.is_some_and(|(&next_a, _)| next_a < end) {
            return false;
        }
        let right = self.runs.remove(&end);
        let (new_start, new_end) = match left.filter(|(_, b)| *b == start) {
            Some((a, _)) => (a, right.unwrap_or(end)),
            None => (start, right.unwrap_or(end)),
        };
        self.runs.insert(new_start, new_end);
        self.count += len;
        true
    }

    pub(super) fn len(&self) -> usize {
        self.count
    }

    pub(super) fn max_id(&self) -> Option<usize> {
        match self.runs.last_key_value() {
            Some((_, end)) => Some((end - 1) as usize),
            None => (self.lo < self.hi).then(|| (self.hi - 1) as usize),
        }
    }

    pub(super) fn iter(&self) -> impl Iterator<Item = Value> + '_ {
        let open = match self.runs.is_empty() {
            true => self.lo..self.hi,
            false => 0..0,
        };
        let runs = self.runs.iter().map(|(&a, &b)| a..b);
        std::iter::once(open)
            .chain(runs)
            .flatten()
            .map(|x| Value(x as u32))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::HashSet;

    #[test]
    fn sequential_and_sparse_values_match_set_semantics() {
        let mut s = DefinedSet::default();
        assert_eq!(s.len(), 0);
        assert_eq!(s.max_id(), None);
        for id in 0..1024u32 {
            assert!(s.insert(Value(id)));
        }
        assert!(s.runs.is_empty());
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
        assert_eq!(sparse.runs.len(), 1);
        assert_eq!(
            sparse.runs.get(&u64::from(u32::MAX - 3)),
            Some(&(1u64 << 32))
        );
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

    #[test]
    fn mixed_runs_match_a_set() {
        let mut s = DefinedSet::default();
        let mut ref_set = HashSet::new();
        let mut seed = 0x2094u64;
        for k in 0..20_000u32 {
            seed = seed
                .wrapping_mul(6364136223846793005)
                .wrapping_add(1442695040888963407);
            let id = match seed >> 62 {
                0 => (seed >> 40) as u32 % 4096,
                _ => k / 2,
            };
            assert_eq!(s.insert(Value(id)), ref_set.insert(id));
        }
        assert_eq!(s.len(), ref_set.len());
        assert_eq!(s.max_id(), ref_set.iter().max().map(|v| *v as usize));
        let got: Vec<u32> = s.iter().map(|v| v.0).collect();
        let mut want: Vec<u32> = ref_set.into_iter().collect();
        want.sort_unstable();
        assert_eq!(got, want);
    }

    #[test]
    fn insert_range_matches_hash_set_and_handles_boundaries() {
        let mut s = DefinedSet::default();
        let mut ref_set = HashSet::new();
        for (first, len) in [
            (10u32, 5usize),
            (15, 4),
            (6, 4),
            (8, 3),
            (18, 2),
            (25, 3),
            (20, 5),
            (19, 1),
            (u32::MAX - 2, 3),
            (u32::MAX, 1),
            (0, 0),
        ] {
            let disjoint = (0..len as u32).all(|i| !ref_set.contains(&(first + i)));
            let got = s.insert_range(Value(first), len);
            assert_eq!(got, disjoint, "range ({first}, {len})");
            if disjoint {
                for i in 0..len as u32 {
                    ref_set.insert(first + i);
                }
            }
            assert_eq!(s.len(), ref_set.len());
            assert_eq!(s.max_id(), ref_set.iter().max().map(|v| *v as usize));
        }
        let got: Vec<u32> = s.iter().map(|v| v.0).collect();
        let mut want: Vec<u32> = ref_set.into_iter().collect();
        want.sort_unstable();
        assert_eq!(got, want);
    }
}
