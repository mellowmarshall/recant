use crate::smtlib::{and, eq, extract, lit};
use recant_mir::spatial::{ChannelSpec, SpatialError};
use std::collections::BTreeMap;

/// Physical cursors are static because no operation branches on a word.
/// Untouched slots are identically zero, even for very large capacities.
#[derive(Debug)]
pub(super) struct Ring {
    spec: ChannelSpec,
    head: usize,
    tail: usize,
    count: usize,
    slots: BTreeMap<usize, String>,
}

impl Ring {
    pub(super) fn new(spec: &ChannelSpec) -> Self {
        Self {
            spec: spec.clone(),
            head: 0,
            tail: 0,
            count: 0,
            slots: BTreeMap::new(),
        }
    }

    fn next(&self, pos: usize) -> usize {
        (pos + 1) % self.spec.capacity
    }

    fn prev(&self, pos: usize) -> usize {
        if pos == 0 {
            self.spec.capacity - 1
        } else {
            pos - 1
        }
    }

    pub(super) fn push(
        &mut self,
        front: bool,
        word: String,
        guards: &mut Vec<String>,
    ) -> Result<(), SpatialError> {
        if self.count >= self.spec.capacity {
            return Err(SpatialError::CapacityExceeded(self.spec.id));
        }
        let width = u32::from(self.spec.word_bits);
        if width < 32 {
            guards.push(eq(&extract(31, width, &word), &lit(32 - width, 0)));
        }
        let pos = if front {
            self.head = self.prev(self.head);
            self.head
        } else {
            let pos = self.tail;
            self.tail = self.next(self.tail);
            pos
        };
        let old = self.slots.insert(pos, word).unwrap_or_else(|| lit(32, 0));
        guards.push(eq(&old, &lit(32, 0)));
        self.count += 1;
        Ok(())
    }

    pub(super) fn pop(&mut self, back: bool) -> Result<String, SpatialError> {
        if self.count == 0 {
            return Err(SpatialError::EmptyChannel(self.spec.id));
        }
        let pos = if back {
            self.tail = self.prev(self.tail);
            self.tail
        } else {
            let pos = self.head;
            self.head = self.next(self.head);
            pos
        };
        self.count -= 1;
        self.slots
            .insert(pos, lit(32, 0))
            .ok_or(SpatialError::EmptyChannel(self.spec.id))
    }

    pub(super) fn resident(&self) -> Vec<String> {
        let mut pos = self.head;
        (0..self.count)
            .map(|_| {
                let word = self.slots[&pos].clone();
                pos = self.next(pos);
                word
            })
            .collect()
    }

    pub(super) fn restored(&self) -> String {
        if self.count != 0 || self.head != 0 || self.tail != 0 {
            return "false".into();
        }
        and(&self
            .slots
            .values()
            .map(|word| eq(word, &lit(32, 0)))
            .collect::<Vec<_>>())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use recant_mir::spatial::{ChannelId, LinkKind, RegionId};

    #[test]
    fn partial_ring_exposes_logical_order_and_clears_physical_slots() {
        let mut ring = Ring::new(&ChannelSpec {
            id: ChannelId(10),
            name: "queue".into(),
            capacity: 3,
            word_bits: 32,
            src: RegionId(1),
            dst: RegionId(2),
            link: LinkKind::SerDes,
        });
        let mut guards = Vec::new();
        ring.push(false, "a".into(), &mut guards).unwrap();
        ring.push(false, "b".into(), &mut guards).unwrap();
        ring.push(true, "c".into(), &mut guards).unwrap();
        assert_eq!(ring.resident(), ["c", "a", "b"]);
        assert!(matches!(
            ring.push(false, "d".into(), &mut guards),
            Err(SpatialError::CapacityExceeded(_))
        ));
        assert_eq!(ring.pop(true).unwrap(), "b");
        assert_eq!(ring.resident(), ["c", "a"]);
        assert_eq!(ring.pop(false).unwrap(), "c");
        assert_eq!(ring.pop(true).unwrap(), "a");
        assert!(matches!(
            ring.pop(false),
            Err(SpatialError::EmptyChannel(_))
        ));
        assert!(ring.slots.values().all(|slot| *slot == lit(32, 0)));
        assert_eq!(guards, vec![eq(&lit(32, 0), &lit(32, 0)); 3]);
    }
}
