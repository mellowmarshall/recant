use std::collections::VecDeque;

use recant_mir::ir::Dir;

use crate::gals_wdm::LinkStats;

/// One live FIFO word. The remaining flight is relative to the most
/// recently scheduled edge, so snapshots include paused transfers.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct PendingWord {
    /// All 32 bits, including a possible zero payload.
    pub word: u32,
    /// Zero once the receiving end can take this word.
    pub remaining_ps: u128,
}

/// Physical cost of launching one word in a given direction.
#[derive(Clone, Copy)]
pub(crate) struct Transit {
    pub(crate) flight_ps: u64,
    pub(crate) word_pj: f64,
}

struct Token {
    word: u32,
    arrival: u128,
}

/// In forward order the deque always contains exactly the interval
/// [receives, sends). Undoing a receive prepends the reconstructed word,
/// undoing a send removes the newest word. The same capacity bound
/// enforces the inverse credit dependencies without recording any races.
pub(crate) struct Channel {
    depth: usize,
    lanes: usize,
    forward: Transit,
    backward: Transit,
    tokens: VecDeque<Token>,
    received: Option<Vec<u32>>,
    pub(crate) stats: LinkStats,
}

impl Channel {
    pub(crate) fn new(depth: usize, lanes: usize, forward: Transit, backward: Transit) -> Self {
        Self {
            depth,
            lanes,
            forward,
            backward,
            tokens: VecDeque::new(),
            received: None,
            stats: LinkStats::default(),
        }
    }

    /// Checked MIR input tokens are already resident and consume credits.
    /// Only differential runs retain a transcript of successful dequeues.
    pub(crate) fn seed(&mut self, words: &[u32]) {
        self.received = Some(Vec::new());
        self.tokens
            .extend(words.iter().map(|&word| Token { word, arrival: 0 }));
    }

    pub(crate) fn received(&self) -> &[u32] {
        self.received.as_deref().unwrap_or_default()
    }

    pub(crate) fn last_arrival(&self) -> u128 {
        self.tokens
            .front()
            .into_iter()
            .chain(self.tokens.back())
            .map(|t| t.arrival)
            .max()
            .unwrap_or_default()
    }

    pub(crate) fn snapshot(&self, now: u128) -> Vec<PendingWord> {
        self.tokens
            .iter()
            .map(|t| PendingWord {
                word: t.word,
                remaining_ps: t.arrival.saturating_sub(now),
            })
            .collect()
    }

    /// Restart the edge calendar on a direction change. Outstanding
    /// launches keep their remaining delay and their FIFO credits.
    pub(crate) fn turn(&mut self, now: u128) {
        if let Some(log) = &mut self.received {
            log.clear();
        }
        for token in &mut self.tokens {
            token.arrival = token.arrival.saturating_sub(now);
        }
        self.stats = LinkStats {
            max_occupancy: self.tokens.len(),
            ..LinkStats::default()
        };
        self.observe_lanes(0);
    }

    /// Each end has a fixed delay, so deadlines increase toward that end.
    /// Thus even after direction changes, traveling words form a prefix
    /// and a suffix around a contiguous block of arrived words. A deep
    /// backlog of arrived words never needs scanning on a stalled edge.
    pub(crate) fn in_flight(&self, now: u128) -> bool {
        self.tokens.front().is_some_and(|t| t.arrival > now)
            || self.tokens.back().is_some_and(|t| t.arrival > now)
    }

    fn busy(&self, now: u128) -> usize {
        let left = self.tokens.iter().take_while(|t| t.arrival > now).count();
        if left == self.tokens.len() {
            return left;
        }
        left + self
            .tokens
            .iter()
            .rev()
            .take_while(|t| t.arrival > now)
            .count()
    }

    fn observe_lanes(&mut self, now: u128) {
        let lanes = self.lanes;
        if lanes > 0 {
            self.stats.peak_busy_lanes = self.stats.peak_busy_lanes.max(self.busy(now));
            self.stats.peak_lane_utilization = self.stats.peak_busy_lanes as f64 / lanes as f64;
        }
    }

    pub(crate) fn can_send(&self, now: u128) -> bool {
        self.tokens.len() < self.depth && (self.lanes == 0 || self.busy(now) < self.lanes)
    }

    pub(crate) fn send(&mut self, dir: Dir, now: u128, word: u32, receiver_period: u64) {
        let transit = match dir {
            Dir::Forward => self.forward,
            Dir::Backward => self.backward,
        };
        let flight = u128::from(transit.flight_ps);
        let token = Token {
            word,
            arrival: now + flight,
        };
        match dir {
            Dir::Forward => self.tokens.push_back(token),
            Dir::Backward => self.tokens.push_front(token),
        }
        self.stats.words += 1;
        self.stats.max_occupancy = self.stats.max_occupancy.max(self.tokens.len());
        self.stats.energy_pj = self.stats.words as f64 * transit.word_pj;
        self.stats.flight_ps += flight;
        self.stats.flight_cycles += flight.div_ceil(u128::from(receiver_period));
        self.observe_lanes(now);
    }

    pub(crate) fn ready(&self, dir: Dir, now: u128) -> Option<u32> {
        let head = match dir {
            Dir::Forward => self.tokens.front(),
            Dir::Backward => self.tokens.back(),
        }?;
        (head.arrival <= now).then_some(head.word)
    }

    pub(crate) fn recv(&mut self, dir: Dir) {
        let token = match dir {
            Dir::Forward => self.tokens.pop_front(),
            Dir::Backward => self.tokens.pop_back(),
        }
        .expect("receive preflight");
        if let Some(log) = &mut self.received {
            log.push(token.word);
        }
    }
}
