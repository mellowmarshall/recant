use super::{LoweredSpatialProgram, SpatialAstError as Error};
use crate::spatial::{ChannelId, Execution, RegionId, SpatialError, SpatialState};
use std::collections::BTreeMap;
use std::ops::Range;

/// A region variable in both representations.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct StateSlot {
    /// Owning clock domain.
    pub region: RegionId,
    /// Index in the local register file.
    pub reg: usize,
    /// Absolute word index in the R-MIR store.
    pub flat: usize,
}

/// Metadata and memory in the syntax pass's flat register-then-memory store.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RingLayout {
    /// Index of the head cursor.
    pub head: usize,
    /// Index of the tail cursor.
    pub tail: usize,
    /// Index of the occupancy counter.
    pub count: usize,
    /// Absolute range of FIFO slots.
    pub buffer: Range<usize>,
    /// Index of the written counter and range of committed words, if any.
    pub receipts: Option<(usize, Range<usize>)>,
    /// Maximum additional occupancy in the source-order traversal.
    pub peak: usize,
    /// Number of forward sends, also the number of pops.
    pub words: usize,
}

impl RingLayout {
    fn slots(&self, head: usize) -> impl Iterator<Item = usize> + '_ {
        let first = self.buffer.start + head;
        (first..self.buffer.end).chain(self.buffer.start..first)
    }

    fn validate(&self, flat: &[u32], initial: bool, channel: ChannelId) -> Result<(), Error> {
        let capacity = self.buffer.len();
        let head = flat[self.head] as usize;
        let count = flat[self.count] as usize;
        if head >= capacity
            || count > capacity
            || (head + count) % capacity != flat[self.tail] as usize
            || self.slots(head).skip(count).any(|i| flat[i] != 0)
        {
            return Err(Error::InvalidStore);
        }
        if initial && count > capacity - self.peak {
            return Err(SpatialError::CapacityExceeded(channel).into());
        }
        if let Some((written, range)) = &self.receipts {
            let n = flat[*written] as usize;
            if n > range.len() || (initial && n != 0) || range.clone().skip(n).any(|i| flat[i] != 0)
            {
                return Err(Error::InvalidStore);
            }
        }
        Ok(())
    }
}

impl LoweredSpatialProgram {
    /// Read region registers and logical FIFO contents at either boundary.
    /// Cursors and receipt logs have no physical counterpart in SpatialState.
    pub fn project(&self, flat: &[u32]) -> Result<SpatialState, Error> {
        self.read_store(flat, false)
    }

    /// Project a starting store. Enforce available credits in the order of
    /// main's calls even when another legal Kahn order could pop earlier.
    pub fn initial_state(&self, flat: &[u32]) -> Result<SpatialState, Error> {
        self.read_store(flat, true)
    }

    fn read_store(&self, flat: &[u32], initial: bool) -> Result<SpatialState, Error> {
        if flat.len() != self.flat_words || flat[self.temporaries.clone()].iter().any(|&w| w != 0) {
            return Err(Error::InvalidStore);
        }
        let mut state = SpatialState::zeroed(&self.program.topology)?;
        for slot in self.state_layout.values() {
            state
                .registers
                .get_mut(&slot.region)
                .ok_or(Error::InvalidStore)?[slot.reg] = flat[slot.flat];
        }
        for (&id, ring) in &self.channel_layout {
            ring.validate(flat, initial, id)?;
            let head = flat[ring.head] as usize;
            let count = flat[ring.count] as usize;
            let queue = state.channels.get_mut(&id).ok_or(Error::InvalidStore)?;
            queue.extend(ring.slots(head).take(count).map(|i| flat[i]));
        }
        Ok(state)
    }

    /// Recover the R-MIR output stream from per-channel receipts, even
    /// when independent consumers committed in another Kahn order.
    pub fn output_words(&self, run: &Execution) -> Result<Vec<u32>, Error> {
        let mut offsets = BTreeMap::new();
        let mut words = Vec::with_capacity(self.commit_order.len());
        for id in &self.commit_order {
            let i = offsets.entry(*id).or_insert(0usize);
            let word = run
                .committed
                .get(id)
                .and_then(|log| log.get(*i))
                .ok_or(Error::InvalidStore)?;
            words.push(*word);
            *i += 1;
        }
        if run.committed.values().map(Vec::len).sum::<usize>() != words.len() {
            return Err(Error::InvalidStore);
        }
        Ok(words)
    }

    /// Reconstruct the complete R-MIR result, preserving incoming cursor
    /// offsets. A balanced trace advances both cursors by the same distance.
    /// Check all scratch and queue contents by projecting the result back.
    pub fn final_store(&self, start: &[u32], run: &Execution) -> Result<Vec<u32>, Error> {
        self.initial_state(start)?;
        self.output_words(run)?;
        let mut flat = start.to_vec();
        for slot in self.state_layout.values() {
            flat[slot.flat] = *run
                .state
                .registers
                .get(&slot.region)
                .and_then(|r| r.get(slot.reg))
                .ok_or(Error::InvalidStore)?;
        }
        for (&id, ring) in &self.channel_layout {
            if run.transfers.get(&id).map_or(0, Vec::len) != ring.words {
                return Err(Error::InvalidStore);
            }
            for cursor in [ring.head, ring.tail] {
                flat[cursor] = ((flat[cursor] as usize + ring.words) % ring.buffer.len()) as u32;
            }
            let queue = run.state.channels.get(&id).ok_or(Error::InvalidStore)?;
            flat[ring.buffer.clone()].fill(0);
            for (index, &word) in ring.slots(flat[ring.head] as usize).zip(queue) {
                flat[index] = word;
            }
            let log = run.committed.get(&id).map_or(&[][..], Vec::as_slice);
            if let Some((written, range)) = &ring.receipts {
                if log.len() > range.len() {
                    return Err(Error::InvalidStore);
                }
                flat[*written] = log.len() as u32;
                flat[range.start..range.start + log.len()].copy_from_slice(log);
            } else if !log.is_empty() {
                return Err(Error::InvalidStore);
            }
        }
        if self.project(&flat)? != run.state {
            return Err(Error::InvalidStore);
        }
        Ok(flat)
    }
}
