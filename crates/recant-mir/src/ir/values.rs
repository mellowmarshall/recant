//! The values of a link or a call, as runs of consecutive values (#2121).
//! A head defines a new value for every store word, in order, and a tail
//! passes them on with the few that its block changed, so a list is a few
//! runs and not one entry per store word. The meaning is that of a plain
//! list: one value per store word, in store order.

use super::Value;
use std::fmt;

/// A list of values, kept as maximal runs of consecutive values: each
/// run's first value and the list's length at the run's end. The runs are
/// maximal, so two equal lists have equal runs.
#[derive(Clone, Default, PartialEq, Eq)]
pub struct Values {
    runs: Vec<(u32, u32)>,
}

impl Values {
    /// The empty list.
    pub const fn new() -> Values {
        Values { runs: Vec::new() }
    }

    /// Append `v`.
    #[inline]
    pub fn push(&mut self, v: Value) {
        self.extend([v]);
    }

    #[inline]
    fn start(&self, k: usize) -> usize {
        match k {
            0 => 0,
            _ => self.runs[k - 1].1 as usize,
        }
    }

    /// The number of values.
    #[inline]
    pub fn len(&self) -> usize {
        self.runs.last().map_or(0, |r| r.1 as usize)
    }

    /// Is the list empty?
    #[inline]
    pub fn is_empty(&self) -> bool {
        self.runs.is_empty()
    }

    /// The `i`-th value.
    #[inline]
    pub fn get(&self, i: usize) -> Option<Value> {
        let k = self.runs.partition_point(|r| (r.1 as usize) <= i);
        let r = self.runs.get(k)?;
        Some(Value(r.0 + (i - self.start(k)) as u32))
    }

    /// The `i`-th value; `i` must be below [`Values::len`].
    #[inline]
    pub fn at(&self, i: usize) -> Value {
        self.get(i).expect("a value list index is below its length")
    }

    /// The values at places `at`, in their order: one pass over the runs
    /// while the places go up.
    pub fn pick<'a>(
        &'a self,
        at: impl IntoIterator<Item = usize> + 'a,
    ) -> impl Iterator<Item = Value> + 'a {
        let mut k = 0;
        at.into_iter().map(move |i| {
            if k >= self.runs.len() || i < self.start(k) {
                k = 0;
            }
            while k < self.runs.len() && self.runs[k].1 as usize <= i {
                k += 1;
            }
            let r = self.runs[k];
            Value(r.0 + (i - self.start(k)) as u32)
        })
    }

    /// The first value.
    #[inline]
    pub fn first(&self) -> Option<Value> {
        self.runs.first().map(|r| Value(r.0))
    }

    /// Is `v` in the list?
    #[inline]
    pub fn contains(&self, v: &Value) -> bool {
        self.position(*v).is_some()
    }

    /// The first place of `v` in the list.
    #[inline]
    pub fn position(&self, v: Value) -> Option<usize> {
        self.spans()
            .scan(0, |start, (first, n)| {
                let at = *start;
                *start += n;
                Some((at, first, n))
            })
            .find(|&(_, first, n)| (v.0.wrapping_sub(first.0) as usize) < n)
            .map(|(at, first, _)| at + (v.0 - first.0) as usize)
    }

    /// The values, in order.
    #[inline]
    pub fn iter(&self) -> Iter<'_> {
        let last = self.runs.len().saturating_sub(1);
        let (back, back_left) = self.runs.last().map_or((0, 0), |r| {
            let n = r.1 - self.start(last) as u32;
            (r.0.wrapping_add(n), n)
        });
        Iter {
            runs: &self.runs,
            left: self.len(),
            front: (
                0,
                self.first().map_or(0, |v| v.0),
                self.runs.first().map_or(0, |r| r.1),
            ),
            back: (last, back, back_left),
        }
    }

    /// The runs: each one's first value and length, in order.
    #[inline]
    pub fn spans(&self) -> impl Iterator<Item = (Value, usize)> + '_ {
        (0..self.runs.len()).map(|k| {
            let r = self.runs[k];
            (Value(r.0), r.1 as usize - self.start(k))
        })
    }

    /// Replace each value `v` with `f(v)`.
    pub fn rename(&mut self, f: impl FnMut(Value) -> Value) {
        *self = self.iter().map(f).collect();
    }

    /// Change the values as a plain list with `f`.
    pub fn edit(&mut self, f: impl FnOnce(&mut Vec<Value>)) {
        let mut list = self.to_vec();
        f(&mut list);
        *self = list.into();
    }

    /// The values as a plain list.
    #[inline]
    pub fn to_vec(&self) -> Vec<Value> {
        let mut out = Vec::with_capacity(self.len());
        for (first, n) in self.spans() {
            out.extend((0..n as u32).map(|i| Value(first.0.wrapping_add(i))));
        }
        out
    }
}

/// The values of a [`Values`], in order: the number left, and from each
/// end the run it is in, the next value (from the back, the one after it)
/// and the values left in that run.
#[derive(Clone)]
pub struct Iter<'a> {
    runs: &'a [(u32, u32)],
    left: usize,
    front: (usize, u32, u32),
    back: (usize, u32, u32),
}

impl Iter<'_> {
    #[inline]
    fn run_len(&self, k: usize) -> u32 {
        self.runs[k].1 - k.checked_sub(1).map_or(0, |j| self.runs[j].1)
    }
}

impl Iterator for Iter<'_> {
    type Item = Value;

    #[inline]
    fn next(&mut self) -> Option<Value> {
        if self.left == 0 {
            return None;
        }
        if self.front.2 == 0 {
            let k = self.front.0 + 1;
            self.front = (k, self.runs[k].0, self.run_len(k));
        }
        let (k, v, n) = self.front;
        self.front = (k, v.wrapping_add(1), n - 1);
        self.left -= 1;
        Some(Value(v))
    }

    #[inline]
    fn size_hint(&self) -> (usize, Option<usize>) {
        (self.left, Some(self.left))
    }

    #[inline]
    fn fold<B, F: FnMut(B, Value) -> B>(self, init: B, mut f: F) -> B {
        let (mut k, mut v, mut n) = self.front;
        let (mut acc, mut left) = (init, self.left);
        while left > 0 {
            if n == 0 {
                k += 1;
                (v, n) = (self.runs[k].0, self.run_len(k));
            }
            let take = left.min(n as usize);
            for i in 0..take as u32 {
                acc = f(acc, Value(v.wrapping_add(i)));
            }
            left -= take;
            n = 0;
        }
        acc
    }
}

impl DoubleEndedIterator for Iter<'_> {
    #[inline]
    fn next_back(&mut self) -> Option<Value> {
        if self.left == 0 {
            return None;
        }
        if self.back.2 == 0 {
            let k = self.back.0 - 1;
            let n = self.run_len(k);
            self.back = (k, self.runs[k].0.wrapping_add(n), n);
        }
        let (k, v, n) = self.back;
        let v = v.wrapping_sub(1);
        self.back = (k, v, n - 1);
        self.left -= 1;
        Some(Value(v))
    }
}

impl ExactSizeIterator for Iter<'_> {}

impl<'a> IntoIterator for &'a Values {
    type Item = Value;
    type IntoIter = Iter<'a>;

    #[inline]
    fn into_iter(self) -> Iter<'a> {
        self.iter()
    }
}

impl FromIterator<Value> for Values {
    fn from_iter<I: IntoIterator<Item = Value>>(iter: I) -> Values {
        let mut out = Values::new();
        out.extend(iter);
        out
    }
}

impl Extend<Value> for Values {
    fn extend<I: IntoIterator<Item = Value>>(&mut self, iter: I) {
        let mut len = self.len();
        let mut next = self.iter().next_back().map(|v| u64::from(v.0) + 1);
        for v in iter {
            len += 1;
            let end = u32::try_from(len).expect("a list has fewer than 2^32 values");
            match self.runs.last_mut() {
                Some(last) if next == Some(u64::from(v.0)) => last.1 = end,
                _ => self.runs.push((v.0, end)),
            }
            next = Some(u64::from(v.0) + 1);
        }
    }
}

impl From<&[Value]> for Values {
    fn from(vs: &[Value]) -> Values {
        vs.iter().copied().collect()
    }
}

impl From<Vec<Value>> for Values {
    fn from(vs: Vec<Value>) -> Values {
        vs.into_iter().collect()
    }
}

impl<const N: usize> From<[Value; N]> for Values {
    fn from(vs: [Value; N]) -> Values {
        vs.into_iter().collect()
    }
}

impl PartialEq<[Value]> for Values {
    fn eq(&self, other: &[Value]) -> bool {
        self.len() == other.len() && self.iter().eq(other.iter().copied())
    }
}

impl fmt::Debug for Values {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_list().entries(self.iter()).finish()
    }
}
