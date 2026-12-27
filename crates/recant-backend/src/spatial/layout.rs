use super::SpatialBackendError;
use recant_mir::spatial::{
    ChannelId, ChannelOp, RegionId, SpatialError, SpatialProgram, SpatialState,
};
use std::collections::BTreeMap;
use std::ops::Range;

/// Half-open word ranges in EXCH-RAM. Index a region by local
/// register, a channel by physical slot and a receipt by commitment number.
/// Baseline ranges are disjoint and sorted by ID. Optimized images may share
/// one empty slot across queues with disjoint lifetimes.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SpatialMemoryMap {
    /// Local register files, including unused words.
    pub regions: BTreeMap<RegionId, Range<usize>>,
    /// Physical ring per link. An unused, empty queue can have zero slots.
    pub channels: BTreeMap<ChannelId, Range<usize>>,
    /// Append-only storage for channels that cross the horizon.
    pub receipts: BTreeMap<ChannelId, Range<usize>>,
    /// The machine's data memory size, in words.
    pub words: usize,
}

fn allocate<K: Ord>(
    sizes: BTreeMap<K, usize>,
    next: &mut usize,
) -> Result<BTreeMap<K, Range<usize>>, SpatialBackendError> {
    let mut ranges = BTreeMap::new();
    for (key, count) in sizes {
        let start = *next;
        *next = start
            .checked_add(count)
            .filter(|&n| u32::try_from(n).is_ok() && n <= isize::MAX as usize / size_of::<u32>())
            .ok_or(SpatialBackendError::MemoryLimit)?;
        ranges.insert(key, start..*next);
    }
    Ok(ranges)
}

impl SpatialMemoryMap {
    pub(super) fn new(p: &SpatialProgram) -> Result<Self, SpatialBackendError> {
        let regions = p.topology.regions.iter().map(|r| (r.id, r.local_words));
        let channels = p.topology.channels.iter().map(|c| (c.id, c.capacity));
        let mut receipts = BTreeMap::new();
        for op in p.regions.iter().flat_map(|body| &body.ops) {
            if let ChannelOp::Commit { channel } = *op {
                *receipts.entry(channel).or_default() += 1;
            }
        }
        let mut words = 0;
        Ok(Self {
            regions: allocate(regions.collect(), &mut words)?,
            channels: allocate(channels.collect(), &mut words)?,
            receipts: allocate(receipts, &mut words)?,
            words,
        })
    }

    pub(super) fn check_shape(&self, state: &SpatialState) -> Result<(), SpatialError> {
        if self.regions.keys().ne(state.registers.keys())
            || self.channels.keys().ne(state.channels.keys())
        {
            return Err(SpatialError::StateShape);
        }
        for (&id, range) in &self.regions {
            if state.registers[&id].len() != range.len() {
                return Err(SpatialError::RegisterCount(id));
            }
        }
        for (&id, slots) in &self.channels {
            if state.channels[&id].len() > slots.len() {
                return Err(SpatialError::CapacityExceeded(id));
            }
        }
        Ok(())
    }
}

/// Physical head and current token count. A zero word still uses one slot.
#[derive(Clone, Copy, Debug, Default)]
pub(crate) struct Ring {
    pub head: usize,
    pub len: usize,
}

impl Ring {
    /// Offset from the logical head with wraparound, even on 32-bit hosts.
    pub fn slot(&self, slots: &Range<usize>, offset: usize) -> usize {
        slots.start + Self::wrap(self.head + offset, slots.len())
    }

    fn wrap(index: usize, capacity: usize) -> usize {
        if capacity.is_power_of_two() {
            index & (capacity - 1)
        } else {
            index % capacity
        }
    }

    /// Advance one end of a ready queue and return the affected address.
    pub fn issue(&mut self, slots: &Range<usize>, op: ChannelOp) -> usize {
        use ChannelOp::*;
        if slots.len() == 1 {
            self.len = usize::from(matches!(op, Send { .. } | Unrecv { .. }));
            return slots.start;
        }
        match op {
            Send { .. } => {
                let tail = self.slot(slots, self.len);
                self.len += 1;
                tail
            }
            Unrecv { .. } => {
                self.head = Self::wrap(self.head + slots.len() - 1, slots.len());
                self.len += 1;
                slots.start + self.head
            }
            Recv { .. } | Commit { .. } => {
                let front = slots.start + self.head;
                self.head = Self::wrap(self.head + 1, slots.len());
                self.len -= 1;
                front
            }
            Unsend { .. } => {
                self.len -= 1;
                self.slot(slots, self.len)
            }
            _ => unreachable!("a local operation has no FIFO slot"),
        }
    }
}
