//! Recover static FIFO cursors in issue order. Head and tail move
//! independently. The backward pass consumes the observed EXCH addresses
//! in reverse issue order, including the full and empty head == tail cases.

use super::Translation;
use recant_mir::spatial::{ChannelId, ChannelOp};
use std::collections::BTreeMap;
use std::ops::Range;

#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct Ring {
    pub slots: Range<usize>,
    head: usize,
    tail: usize,
    pub len: usize,
}

impl Ring {
    pub fn slot(&self, offset: usize) -> usize {
        self.slots.start + (self.head + offset) % self.slots.len()
    }

    fn issue(&mut self, op: ChannelOp) -> Option<usize> {
        use ChannelOp::*;
        let n = self.slots.len();
        let index = match op {
            Send { .. } if self.len < n => {
                let old = self.tail;
                self.tail = (self.tail + 1) % n;
                self.len += 1;
                old
            }
            Recv { .. } | Commit { .. } if self.len > 0 => {
                let old = self.head;
                self.head = (self.head + 1) % n;
                self.len -= 1;
                old
            }
            Unsend { .. } if self.len > 0 => {
                self.tail = (self.tail + n - 1) % n;
                self.len -= 1;
                self.tail
            }
            Unrecv { .. } if self.len < n => {
                self.head = (self.head + n - 1) % n;
                self.len += 1;
                self.head
            }
            _ => return None,
        };
        (self.slot(self.len) == self.slots.start + self.tail).then_some(self.slots.start + index)
    }
}

pub(super) struct Rings {
    entry: BTreeMap<ChannelId, Ring>,
    pub end: BTreeMap<ChannelId, Ring>,
    events: Vec<(ChannelId, ChannelOp, usize)>,
}

impl Rings {
    pub fn new(t: &Translation<'_>) -> Result<Self, String> {
        use ChannelOp::*;
        let mut traces: BTreeMap<_, _> = t
            .target
            .regions
            .iter()
            .map(|r| (r.region, r.ops.iter().copied()))
            .collect();
        let mut end = BTreeMap::new();
        for (&id, slots) in &t.image.memory().channels {
            let len = t.initial.channels[&id].len();
            end.insert(
                id,
                Ring {
                    slots: slots.clone(),
                    head: 0,
                    tail: len % slots.len(),
                    len,
                },
            );
        }
        let entry = end.clone();
        let mut events = Vec::new();
        for region in &t.image.schedule {
            let op = traces
                .get_mut(region)
                .and_then(Iterator::next)
                .ok_or("invalid spatial issue")?;
            let channel = match op {
                Send { channel, .. }
                | Recv { channel, .. }
                | Unsend { channel, .. }
                | Unrecv { channel, .. }
                | Commit { channel } => channel,
                _ => continue,
            };
            let address = end
                .get_mut(&channel)
                .and_then(|ring| ring.issue(op))
                .ok_or("issue violates FIFO capacity or token dependency")?;
            events.push((channel, op, address));
        }
        if traces.values().any(|ops| ops.len() != 0) {
            return Err("incomplete spatial schedule".into());
        }
        Ok(Self { entry, end, events })
    }

    pub fn restored(&self, forward: &[usize], backward: &[usize]) -> bool {
        if forward.iter().copied().ne(self.events.iter().map(|e| e.2))
            || backward.iter().ne(forward.iter().rev())
        {
            return false;
        }
        let mut rings = self.end.clone();
        for (&address, &(id, op, _)) in backward.iter().zip(self.events.iter().rev()) {
            let Ok(inverse) = op.invert() else {
                return false;
            };
            if rings.get_mut(&id).and_then(|r| r.issue(inverse)) != Some(address) {
                return false;
            }
        }
        rings == self.entry
    }
}
