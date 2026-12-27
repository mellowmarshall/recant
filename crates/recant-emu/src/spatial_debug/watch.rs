use crate::machine::Dir;
use crate::spatial_cluster::{ChannelId, IslandId};

/// Numeric predicates use the declared island and channel IDs, independent
/// of their position in the specification. Register numbers start at zero.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Watch {
    /// An instruction lands at this PC.
    IslandPc {
        /// Island ID.
        island: usize,
        /// Destination PC.
        pc: u32,
    },
    /// A register changes to the requested value.
    RegisterValue {
        /// Island ID.
        island: usize,
        /// Register number.
        reg: usize,
        /// New value.
        value: u32,
    },
    /// A register changes, including during a bridge move.
    RegisterChanged {
        /// Island ID.
        island: usize,
        /// Register number.
        reg: usize,
    },
    /// Any reversible transfer, optionally filtered by payload.
    ChannelTransfer {
        /// Channel ID.
        channel: usize,
        /// None includes every word, even zero.
        word: Option<u32>,
    },
    /// A pending action waits on this ring.
    ChannelStall {
        /// Channel ID.
        channel: usize,
    },
    /// A forward commit on one channel or on any channel.
    CommitHorizon {
        /// Optional channel ID.
        channel: Option<usize>,
    },
}

/// Stable session-local key. Toggling a predicate preserves its key and order.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct WatchId(pub usize);

/// Which end of a ring moved and in which direction.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Transfer {
    /// Push at the tail.
    Send,
    /// Pop at the head.
    Recv,
    /// Pop at the tail.
    Unsend,
    /// Push at the head.
    Unrecv,
}

/// Reason an island could not issue a channel action.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Stall {
    /// Send needs a free slot.
    Full,
    /// Receive or commit needs data.
    Empty,
}

/// Evidence for a predicate, in the direction of the command.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Event {
    /// PC reached.
    Pc(u32),
    /// Changed register.
    Register {
        /// Register number.
        reg: usize,
        /// Value before this step.
        before: u32,
        /// Value after this step.
        after: u32,
    },
    /// Reversible operation and actual payload.
    Transfer(Transfer, u32),
    /// Blocked endpoint observed on the forward edge, also reported on undo.
    Stall(Stall),
    /// Word consumed at the horizon.
    Commit(u32),
}

/// An enabled predicate and the endpoint that matched it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct WatchHit {
    /// Key returned by [`super::Session::watch`].
    pub id: WatchId,
    /// Executing or blocked island.
    pub island: IslandId,
    /// Ring involved in this event, if any.
    pub channel: Option<ChannelId>,
    /// Observed change or condition.
    pub event: Event,
}

/// Why a debugger command returned.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum StopReason {
    /// Consumed the requested budget.
    StepLimit,
    /// All action lists finished.
    Halted,
    /// The initial state was reached.
    ReachedStart,
    /// All unfinished islands are blocked.
    Deadlock,
    /// A commit completed, or its inverse was refused before any mutation.
    HorizonFence,
    /// All matching predicates in registration order.
    Hit(Vec<WatchHit>),
}

/// Result of a command. On a hit, the primary endpoint is the first match.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Stop {
    /// Global position after executing the command.
    pub tick: usize,
    /// Requested direction.
    pub direction: Dir,
    /// Primary island, when an event occurred.
    pub island: Option<IslandId>,
    /// Primary channel, when applicable.
    pub channel: Option<ChannelId>,
    /// Termination condition.
    pub reason: StopReason,
}

#[derive(Clone, Copy)]
pub(super) struct Observation {
    pub island: IslandId,
    pub channel: Option<ChannelId>,
    pub event: Event,
}

impl Watch {
    fn matches(self, observed: Observation) -> bool {
        let i = observed.island.0 as usize;
        let c = observed.channel.map(|id| id.0 as usize);
        match (self, observed.event) {
            (Self::IslandPc { island, pc }, Event::Pc(p)) => island == i && pc == p,
            (Self::RegisterChanged { island, reg }, Event::Register { reg: r, .. }) => {
                island == i && reg == r
            }
            (Self::RegisterValue { island, reg, value }, Event::Register { reg: r, after, .. }) => {
                island == i && reg == r && value == after
            }
            (Self::ChannelTransfer { channel, word }, Event::Transfer(_, w)) => {
                Some(channel) == c && word.is_none_or(|v| w == v)
            }
            (Self::ChannelStall { channel }, Event::Stall(_)) => Some(channel) == c,
            (Self::CommitHorizon { channel }, Event::Commit(_)) => {
                channel.is_none() || channel == c
            }
            _ => false,
        }
    }
}

#[derive(Default)]
pub(super) struct Watches(Vec<(Watch, bool)>);

impl Watches {
    pub fn add(&mut self, watch: Watch) -> WatchId {
        let id = WatchId(self.0.len());
        self.0.push((watch, true));
        id
    }

    pub fn set_enabled(&mut self, id: WatchId, enabled: bool) -> bool {
        let Some((_, flag)) = self.0.get_mut(id.0) else {
            return false;
        };
        *flag = enabled;
        true
    }

    pub fn hits(&self, observations: &[Observation]) -> Vec<WatchHit> {
        let mut hits = Vec::new();
        for (index, &(watch, enabled)) in self.0.iter().enumerate() {
            if enabled && let Some(&o) = observations.iter().find(|&&o| watch.matches(o)) {
                hits.push(WatchHit {
                    id: WatchId(index),
                    island: o.island,
                    channel: o.channel,
                    event: o.event,
                });
            }
        }
        hits
    }
}
