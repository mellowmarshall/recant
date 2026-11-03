//! LZ77 parsing for the DEFLATE encoder: hash chains over 3-byte prefixes
//! with a fixed chain limit, and an optional one-step lazy rule.
//!
//! # Match finder
//!
//! - The hash of position p is `((d[p] << 10) ^ (d[p+1] << 5) ^ d[p+2]) &
//!   0x7FFF` (15 bits). Positions p with p + 3 ≤ n are hashed.
//! - Every position is inserted into its hash chain, including positions
//!   inside matches. Before the search at p, every position q < p (that can
//!   be hashed) has been inserted, and no other.
//! - The search at p walks the chain of p's hash from the most recent
//!   position back, visiting at most [`Params::max_chain`] candidates and
//!   stopping at the first one more than [`WINDOW`] bytes back. A candidate's
//!   length is the number of equal bytes from it and from p, at most
//!   [`MAX_MATCH`] and at most `end − p`, where `end` is the end of the
//!   current block's input (a match never crosses into the next block, but
//!   may reach back into earlier ones).
//! - The best candidate is the longest; on equal length the first visited
//!   (the nearest) wins. Lengths below [`MIN_MATCH`] are no match. The walk
//!   stops early once a candidate reaches the length limit.
//!
//! # Parse
//!
//! Greedy: at p, a match of length L is emitted and p advances by L; with no
//! match the literal d[p] is emitted and p advances by 1.
//!
//! Lazy ([`Params::lazy`]): a match of length L < 258 at p is emitted only if
//! the search at p + 1 does not find a strictly longer match; otherwise the
//! literal d[p] is emitted and the decision repeats at p + 1. Any match of
//! length ≥ 3 is used, however far back it is.

use alloc::vec;
use alloc::vec::Vec;

use crate::inflate::WINDOW;

/// The shortest match DEFLATE can code.
pub const MIN_MATCH: usize = 3;

/// The longest match DEFLATE can code.
pub const MAX_MATCH: usize = 258;

/// Bits of the hash.
const HASH_BITS: u32 = 15;

/// No position (an empty chain link).
const NONE: usize = usize::MAX;

/// One LZ77 token.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Token {
    /// A byte sent as itself.
    Literal(u8),
    /// Copy `len` bytes from `dist` bytes back.
    Match {
        /// 3..=258.
        len: u16,
        /// 1..=32768.
        dist: u16,
    },
}

/// The match-finder settings (module docs).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Params {
    /// The most chain candidates visited per search (at least 1).
    pub max_chain: usize,
    /// Use the one-step lazy rule instead of greedy parsing.
    pub lazy: bool,
}

impl Params {
    /// The default: lazy, 128 candidates.
    pub const DEFAULT: Self = Self {
        max_chain: 128,
        lazy: true,
    };
    /// A fast setting: greedy, 8 candidates.
    pub const FAST: Self = Self {
        max_chain: 8,
        lazy: false,
    };
}

/// Hash chains over a whole input.
pub struct Matcher<'a> {
    data: &'a [u8],
    /// The most recent position with each hash.
    head: Vec<usize>,
    /// `prev[q]` is the previous position with the hash of q.
    prev: Vec<usize>,
    /// Positions below this are inserted.
    inserted: usize,
}

impl<'a> Matcher<'a> {
    /// Empty chains over `data`.
    pub fn new(data: &'a [u8]) -> Self {
        Self {
            data,
            head: vec![NONE; 1 << HASH_BITS],
            prev: vec![NONE; data.len()],
            inserted: 0,
        }
    }

    fn hash(&self, p: usize) -> usize {
        let d = |i: usize| usize::from(self.data[p + i]);
        ((d(0) << 10) ^ (d(1) << 5) ^ d(2)) & ((1 << HASH_BITS) - 1)
    }

    /// Insert every hashable position below `p`.
    fn insert_below(&mut self, p: usize) {
        while self.inserted < p {
            let q = self.inserted;
            if q + MIN_MATCH <= self.data.len() {
                let h = self.hash(q);
                self.prev[q] = self.head[h];
                self.head[h] = q;
            }
            self.inserted += 1;
        }
    }

    /// The best match at `p` not extending past `end`, as (length, distance);
    /// length 0 when there is none.
    pub fn longest(&mut self, p: usize, end: usize, max_chain: usize) -> (usize, usize) {
        self.insert_below(p);
        let limit = MAX_MATCH.min(end - p);
        if limit < MIN_MATCH {
            return (0, 0);
        }
        let (mut best_len, mut best_dist) = (0, 0);
        let mut q = self.head[self.hash(p)];
        let mut visited = 0;
        while q != NONE && visited < max_chain && p - q <= WINDOW {
            let len = (0..limit)
                .take_while(|&k| self.data[q + k] == self.data[p + k])
                .count();
            if len > best_len {
                (best_len, best_dist) = (len, p - q);
                if len == limit {
                    break;
                }
            }
            visited += 1;
            q = self.prev[q];
        }
        if best_len < MIN_MATCH {
            return (0, 0);
        }
        (best_len, best_dist)
    }
}

/// Parse `data[start..end]` into tokens (module docs). Calls must cover the
/// input in order, from 0, with the same matcher.
pub fn parse(m: &mut Matcher, start: usize, end: usize, params: Params) -> Vec<Token> {
    let mut tokens = Vec::new();
    let mut p = start;
    while p < end {
        let (len, dist) = m.longest(p, end, params.max_chain);
        let deferred = len >= MIN_MATCH
            && params.lazy
            && len < MAX_MATCH
            && m.longest(p + 1, end, params.max_chain).0 > len;
        if len < MIN_MATCH || deferred {
            tokens.push(Token::Literal(m.data[p]));
            p += 1;
        } else {
            tokens.push(Token::Match {
                len: len as u16,
                dist: dist as u16,
            });
            p += len;
        }
    }
    tokens
}
