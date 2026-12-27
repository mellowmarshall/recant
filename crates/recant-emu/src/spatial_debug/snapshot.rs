use crate::machine::Machine;
use crate::spatial_cluster::{ChannelId, ChannelState, ClusterState, IslandId};
use std::collections::BTreeMap;

/// Complete machine image at a debugger tick.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct IslandSnapshot {
    /// Includes PC, BR, every register, park flag and EXCH-RAM word.
    pub machine: Machine,
    /// The island exhausted its action list, including any moves after HALT.
    pub halted: bool,
}

/// Complete physical ring at a debugger tick.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ChannelSnapshot {
    /// Slots, head, occupancy and receipts. See [`ChannelState::tail`] and
    /// [`ChannelState::words`] for the write position and logical FIFO.
    pub fifo: ChannelState,
    /// Pending full or empty endpoint waits over the executed prefix.
    pub stalls: usize,
}

impl ChannelSnapshot {
    /// Whether any receipt crossed this ring's commit horizon.
    pub fn committed(&self) -> bool {
        !self.fifo.committed.is_empty()
    }
}

/// Immutable checkpoint in stable ID order.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ClusterSnapshot {
    /// Number of ticks in the executed prefix.
    pub tick: usize,
    /// Local machine states.
    pub islands: BTreeMap<IslandId, IslandSnapshot>,
    /// Physical rings and wait counts.
    pub channels: BTreeMap<ChannelId, ChannelSnapshot>,
}

/// A change to one location, ordered from the first checkpoint to the second.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Change<K, V> {
    /// Island ID, island and word index, or channel ID.
    pub key: K,
    /// Value in the first checkpoint.
    pub before: V,
    /// Value in the second checkpoint.
    pub after: V,
}

/// Sparse differences in ID and word index order. Either tick may come first.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct SnapshotDiff {
    /// Source tick.
    pub from: usize,
    /// Destination tick.
    pub to: usize,
    /// Changed program counters.
    pub pcs: Vec<Change<IslandId, u32>>,
    /// Changed branch registers.
    pub branches: Vec<Change<IslandId, u32>>,
    /// Changed action completion flags.
    pub halted: Vec<Change<IslandId, bool>>,
    /// Register file edits, keyed by island and register number.
    pub registers: Vec<Change<(IslandId, usize), u32>>,
    /// Park flag edits, keyed by island and register number.
    pub parks: Vec<Change<(IslandId, usize), u32>>,
    /// EXCH-RAM edits, keyed by island and word address.
    pub memory: Vec<Change<(IslandId, usize), u32>>,
    /// Changed channels, including index-only moves, stalls and receipts.
    pub channels: Vec<Change<ChannelId, ChannelSnapshot>>,
}

fn changed<K, V: Eq + Clone>(out: &mut Vec<Change<K, V>>, key: K, before: &V, after: &V) {
    if before != after {
        out.push(Change {
            key,
            before: before.clone(),
            after: after.clone(),
        });
    }
}

impl ClusterSnapshot {
    pub(super) fn capture(
        tick: usize,
        state: &ClusterState,
        halted: impl Iterator<Item = IslandId>,
        stalls: &BTreeMap<ChannelId, usize>,
    ) -> Self {
        let mut islands: BTreeMap<_, _> = state
            .machines
            .iter()
            .map(|(&id, machine)| {
                (
                    id,
                    IslandSnapshot {
                        machine: machine.clone(),
                        halted: false,
                    },
                )
            })
            .collect();
        for id in halted {
            islands.get_mut(&id).unwrap().halted = true;
        }
        let channels = state
            .channels
            .iter()
            .map(|(&id, fifo)| {
                (
                    id,
                    ChannelSnapshot {
                        fifo: fifo.clone(),
                        stalls: stalls[&id],
                    },
                )
            })
            .collect();
        Self {
            tick,
            islands,
            channels,
        }
    }

    /// Compare any two checkpoints from the same cluster, including across a
    /// fence. This reads saved values without moving either live endpoint.
    ///
    /// # Panics
    /// If the checkpoints have different island, channel or word layouts.
    pub fn diff(&self, other: &Self) -> SnapshotDiff {
        assert!(self.islands.keys().eq(other.islands.keys()));
        assert!(self.channels.keys().eq(other.channels.keys()));
        let mut diff = SnapshotDiff {
            from: self.tick,
            to: other.tick,
            ..SnapshotDiff::default()
        };
        for (&id, start) in &self.islands {
            let end = &other.islands[&id];
            let (a, b) = (&start.machine, &end.machine);
            changed(&mut diff.pcs, id, &a.pc, &b.pc);
            changed(&mut diff.branches, id, &a.br, &b.br);
            changed(&mut diff.halted, id, &start.halted, &end.halted);
            for (changes, before, after) in [
                (&mut diff.registers, &a.regs, &b.regs),
                (&mut diff.parks, &a.park, &b.park),
                (&mut diff.memory, &a.mem, &b.mem),
            ] {
                assert_eq!(before.len(), after.len());
                for (index, (x, y)) in before.iter().zip(after).enumerate() {
                    changed(changes, (id, index), x, y);
                }
            }
        }
        for (&id, start) in &self.channels {
            changed(&mut diff.channels, id, start, &other.channels[&id]);
        }
        diff
    }
}
