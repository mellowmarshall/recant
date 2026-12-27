#![doc = "Reversible SPSC moves and a finite Kahn process scheduler."]

use super::Error;
use alloc::{vec, vec::Vec};
use core::mem;

/// Measurements are cumulative across both forward and inverse operations.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct ChannelStats {
    /// Words delivered by recv or unsend. A word counts once.
    pub transfers: usize,
    /// Occupied slots at the time of measurement, including zero payloads.
    pub occupancy: usize,
    /// Largest number of simultaneously occupied slots.
    pub peak_occupancy: usize,
    /// Longest run of enqueues between dequeues on this link.
    pub max_burst: usize,
    /// Attempts blocked on an empty or full channel.
    pub stalls: usize,
}

/// A bounded ring. The default value of T denotes a cleared register.
/// Occupancy is separate, so a zero payload still takes one slot.
/// Each successful move clears the source. A failed move changes only stall counts.
#[derive(Clone, Debug)]
pub struct BoundedStream<T> {
    slots: Vec<T>,
    head: usize,
    burst: usize,
    stats: ChannelStats,
}

impl<T: Default + Eq> BoundedStream<T> {
    /// Allocate the fixed number of slots once.
    pub fn new(capacity: usize) -> Result<Self, Error> {
        if capacity == 0 {
            return Err(Error::ZeroCapacity);
        }
        if mem::size_of::<T>() == 0 {
            return Err(Error::Size);
        }
        let mut slots = Vec::new();
        slots.try_reserve_exact(capacity).map_err(|_| Error::Size)?;
        slots.resize_with(capacity, T::default);
        Ok(Self {
            slots,
            head: 0,
            burst: 0,
            stats: ChannelStats::default(),
        })
    }

    /// Resume at the empty physical ring left after the forward transfers.
    pub(super) fn resume_inverse(&mut self, transfers: usize) {
        self.head = transfers % self.slots.len();
    }

    pub(super) fn at_origin(&self) -> bool {
        self.head == 0
    }

    /// Number of occupied slots.
    pub fn len(&self) -> usize {
        self.stats.occupancy
    }

    /// True when no words remain to be delivered.
    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }

    /// Current traffic counters.
    pub fn stats(&self) -> ChannelStats {
        self.stats
    }

    /// Check both the occupancy and the contents of every physical slot.
    pub fn verify_zero(&self) -> Result<(), Error> {
        if self.is_empty() && self.slots.iter().all(|x| *x == T::default()) {
            Ok(())
        } else {
            Err(Error::Residual)
        }
    }

    /// Move a source register to the tail.
    pub fn send(&mut self, src: &mut T) -> Result<(), Error> {
        self.push(src, false)
    }

    /// Move the oldest word into a cleared destination.
    pub fn recv(&mut self, dst: &mut T) -> Result<(), Error> {
        self.pop(dst, false)
    }

    /// Undo a send by taking the newest word from the tail.
    pub fn unsend(&mut self, dst: &mut T) -> Result<(), Error> {
        self.pop(dst, true)
    }

    /// Undo a receive by restoring the word before the head.
    pub fn unrecv(&mut self, src: &mut T) -> Result<(), Error> {
        self.push(src, true)
    }

    fn push(&mut self, src: &mut T, front: bool) -> Result<(), Error> {
        let n = self.slots.len();
        if self.len() == n {
            self.stats.stalls += 1;
            return Err(Error::Full);
        }
        let i = if front {
            self.head.checked_sub(1).unwrap_or(n - 1)
        } else {
            (self.head + self.len()) % n
        };
        if self.slots[i] != T::default() {
            return Err(Error::NonZeroTarget);
        }
        self.slots[i] = mem::take(src);
        if front {
            self.head = i;
        }
        self.stats.occupancy += 1;
        self.burst += 1;
        self.stats.peak_occupancy = self.stats.peak_occupancy.max(self.len());
        self.stats.max_burst = self.stats.max_burst.max(self.burst);
        Ok(())
    }

    fn pop(&mut self, dst: &mut T, back: bool) -> Result<(), Error> {
        if *dst != T::default() {
            return Err(Error::NonZeroTarget);
        }
        if self.is_empty() {
            self.stats.stalls += 1;
            return Err(Error::Empty);
        }
        self.stats.occupancy -= 1;
        let n = self.slots.len();
        let i = if back {
            (self.head + self.len()) % n
        } else {
            let i = self.head;
            self.head = (self.head + 1) % n;
            i
        };
        *dst = mem::take(&mut self.slots[i]);
        self.burst = 0;
        self.stats.transfers += 1;
        Ok(())
    }
}

/// The logical order runs from the current source to the current sink.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Policy {
    /// Continue after the last successful island.
    RoundRobin,
    /// Continue before the last successful island.
    ReverseRoundRobin,
    /// Prefer the furthest downstream enabled island.
    DrainConsumer,
    /// Prefer the furthest upstream enabled island.
    ProducerFirst,
}

impl Policy {
    /// Stable iteration order for parity and reversal sweeps.
    pub const ALL: [Self; 4] = [
        Self::RoundRobin,
        Self::ReverseRoundRobin,
        Self::DrainConsumer,
        Self::ProducerFirst,
    ];
}

/// Execute each island's finite program. The callback receives the island and
/// its zero-based local instruction number. Empty and full leave the instruction
/// pending. A complete scan without progress is a deadlock.
pub fn run_kahn(
    policy: Policy,
    lengths: &[usize],
    mut step: impl FnMut(usize, usize) -> Result<(), Error>,
) -> Result<usize, Error> {
    let n = lengths.len();
    let total = lengths
        .iter()
        .try_fold(0usize, |a, b| a.checked_add(*b))
        .ok_or(Error::Size)?;
    let mut pc = vec![0; n];
    let reverse = matches!(policy, Policy::ReverseRoundRobin | Policy::DrainConsumer);
    let mut cursor = 0;
    for _ in 0..total {
        let mut progress = false;
        for offset in 0..n {
            let rank = (cursor + offset) % n;
            let i = if reverse { n - 1 - rank } else { rank };
            if pc[i] == lengths[i] {
                continue;
            }
            if let Err(e) = step(i, pc[i]) {
                if matches!(e, Error::Full | Error::Empty) {
                    continue;
                }
                return Err(e);
            }
            pc[i] += 1;
            if matches!(policy, Policy::RoundRobin | Policy::ReverseRoundRobin) {
                cursor = (rank + 1) % n;
            }
            progress = true;
            break;
        }
        if !progress {
            return Err(Error::Deadlock);
        }
    }
    Ok(total)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn zero_sized_words_are_rejected_before_slot_initialization() {
        assert_eq!(
            BoundedStream::<()>::new(0).unwrap_err(),
            Error::ZeroCapacity
        );
        assert_eq!(BoundedStream::<()>::new(1).unwrap_err(), Error::Size);
        assert_eq!(
            BoundedStream::<()>::new(usize::MAX).unwrap_err(),
            Error::Size
        );
    }

    #[test]
    fn dirty_empty_slot_is_detected_before_either_write() {
        let mut fifo = BoundedStream::new(2).unwrap();
        fifo.slots = vec![3, 4];
        assert!(fifo.is_empty());
        assert_eq!(fifo.verify_zero(), Err(Error::Residual));
        let mut value = 42;
        assert_eq!(fifo.send(&mut value), Err(Error::NonZeroTarget));
        assert_eq!(fifo.unrecv(&mut value), Err(Error::NonZeroTarget));
        assert_eq!(value, 42);
        assert_eq!(fifo.slots, [3, 4]);
        assert_eq!(fifo.stats(), ChannelStats::default());
        assert!(fifo.at_origin());
    }
}
