use super::{ClusterChannelSpec, ClusterError, IslandAction, IslandId};
use crate::machine::{LIVE, Machine};

/// Physical ring and FIFO-ordered receipts. Occupancy is independent of payload.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ChannelState {
    /// All slots, including zeroed free storage.
    pub slots: Vec<u32>,
    /// Index of the next word to read.
    pub head: usize,
    /// Number of occupied slots.
    pub len: usize,
    /// Maximum receipt count, fixed by the consumer's finite action list.
    pub receipt_limit: usize,
    /// Committed words in consumption order.
    pub committed: Vec<u32>,
}

impl ChannelState {
    pub(super) fn new(ch: &ClusterChannelSpec, receipt_limit: usize) -> Result<Self, ClusterError> {
        let mut slots = Vec::new();
        slots
            .try_reserve_exact(ch.capacity)
            .map_err(|_| ClusterError::CapacityExceeded(ch.id))?;
        let mut committed = Vec::new();
        committed
            .try_reserve_exact(receipt_limit)
            .map_err(|_| ClusterError::CapacityExceeded(ch.id))?;
        slots.resize(ch.capacity, 0);
        Ok(Self {
            slots,
            head: 0,
            len: 0,
            receipt_limit,
            committed,
        })
    }

    /// Index of the next write, including the full-ring case.
    pub fn tail(&self) -> usize {
        (self.head + self.len) % self.slots.len()
    }

    /// Payload in receive order, including any zero words.
    pub fn words(&self) -> impl Iterator<Item = u32> + '_ {
        self.slots[self.head..]
            .iter()
            .chain(&self.slots[..self.head])
            .take(self.len)
            .copied()
    }

    pub(crate) fn ready(&self, op: IslandAction, backward: bool) -> bool {
        let push = matches!(op, IslandAction::Send { .. }) != backward;
        if push {
            self.len < self.slots.len()
        } else {
            self.len > 0
        }
    }

    /// Reverse the direction of each move while keeping its original ring end.
    /// The scheduler has established data/credit availability. Return the slot
    /// index for clock synchronization with the next user of that slot.
    pub(crate) fn transfer(
        &mut self,
        ch: &ClusterChannelSpec,
        owner: IslandId,
        m: &mut Machine,
        op: IslandAction,
        backward: bool,
    ) -> Result<usize, ClusterError> {
        use ClusterError::*;
        use IslandAction::*;
        debug_assert!(self.ready(op, backward));
        let n = self.slots.len();
        let tail = self.tail();
        let (slot, push, reg) = match (op, backward) {
            (Send { reg, .. }, false) => (tail, true, Some(reg)),
            (Send { reg, .. }, true) => ((tail + n - 1) % n, false, Some(reg)),
            (Recv { reg, .. }, false) => (self.head, false, Some(reg)),
            (Recv { reg, .. }, true) => ((self.head + n - 1) % n, true, Some(reg)),
            (Commit { .. }, false) => (self.head, false, None),
            (Commit { .. }, true) => return Err(IrreversibleCommit(ch.id)),
            _ => unreachable!("compute action on a ring"),
        };
        if let Some(reg) = reg {
            if m.park[reg] != LIVE {
                return Err(ParkedRegister(owner, reg));
            }
            if push {
                if u32::BITS - m.regs[reg].leading_zeros() > u32::from(ch.word_bits) {
                    return Err(WordTooWide(ch.id, m.regs[reg]));
                }
                if self.slots[slot] != 0 {
                    return Err(DirtySlot(ch.id));
                }
            } else if m.regs[reg] != 0 {
                return Err(NonZeroTarget(owner, reg));
            }
            std::mem::swap(&mut self.slots[slot], &mut m.regs[reg]);
        } else {
            if self.committed.len() >= self.receipt_limit {
                return Err(CapacityExceeded(ch.id));
            }
            self.committed.push(std::mem::take(&mut self.slots[slot]));
        }
        if push {
            self.len += 1;
        } else {
            self.len -= 1;
        }
        if !matches!(op, Send { .. }) {
            self.head = if backward { slot } else { (slot + 1) % n };
        }
        Ok(slot)
    }
}
