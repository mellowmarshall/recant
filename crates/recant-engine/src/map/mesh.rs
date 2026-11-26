//! The ASAP mesh placer (slice 5): one iteration of a cluster of PEs,
//! given as one program-ordered list of events, placed as one slot
//! stream per PE (site) of the cluster.
//!
//! An event is an operation of one site (a local operation, or a port
//! `RECV` or `SEND`), or a move of one word over the mesh link from a
//! site to its neighbour in the cluster (a `SEND` on one, a `RECV` on the
//! other). Each site issues its operations in event order, each at the
//! first slot at or after the site's next free slot where it passes the
//! array's checks (`array.rs`), exactly:
//!
//! - **Hazard.** Every register an operation reads (every write target
//!   is read too) is valid at the slot's first tick. A write is valid
//!   `latency(class)` ticks after issue, plus [`PORT_TICKS`] for a port
//!   `RECV`; a `SEND` writes (zeroes) its source as well.
//! - **Latch.** A link `SEND` fills the sender's outgoing latch toward
//!   the neighbour, valid `latency(Move) + HOP_TICKS` ticks after issue.
//!   The `RECV` that takes it issues in a later slot (a `SEND` and a
//!   `RECV` on one latch in one cycle are a `Conflict`) once the word is
//!   valid; the next `SEND` on that latch issues after that `RECV` (a full
//!   latch is `LatchFull`, and the same cycle is a `Conflict`). So every
//!   latch alternates `SEND`, `RECV` and is empty at the iteration's end.
//!
//! The site streams are then padded with `NOP`s to one length, at least
//! until every register written on any site is valid, so back-to-back
//! iterations (the segment's `repeat`) never fault. A site longer than
//! [`MAX_OPS`] is refused ([`MapError::TooLong`]) as soon as it passes.

use super::MAX_OPS;
use super::error::MapError;
use crate::op::{Dir, NREGS, Op, Reg};
use crate::timing::latency;
use crate::timing::{HOP_TICKS, PORT_TICKS, TICKS_PER_CYCLE};
use std::collections::HashMap;

/// One event of an iteration, in program order.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Ev {
    /// An operation of a site (port moves carry their port direction).
    Op(usize, Op),
    /// A word from register `s` of site `from` to register `d` (which
    /// holds 0) of the neighbouring site `to`.
    Move {
        /// The sending site.
        from: usize,
        /// The receiving site, `from ± 1`.
        to: usize,
        /// The register sent (0 after).
        s: Reg,
        /// The register received into.
        d: Reg,
    },
}

/// The mesh directions of one site: toward the previous site of the
/// cluster and toward the next one.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct Links {
    /// Toward site `i - 1`.
    pub(super) prev: Option<Dir>,
    /// Toward site `i + 1`.
    pub(super) next: Option<Dir>,
}

/// One site's slots so far and the tick each register is valid.
struct Pe {
    code: Vec<Op>,
    ready: [u64; NREGS],
}

impl Pe {
    /// The first slot at or after the next free one and `after` where
    /// every register of `reads` is valid.
    fn slot(&self, reads: &[Reg], after: usize) -> usize {
        let need = reads
            .iter()
            .map(|r| self.ready[r.index()])
            .max()
            .unwrap_or(0);
        self.code
            .len()
            .max(after)
            .max(need.div_ceil(TICKS_PER_CYCLE) as usize)
    }

    /// Issue `op` in `slot`; its writes are valid `extra` ticks after its
    /// latency.
    fn put(&mut self, slot: usize, op: Op, extra: u64) -> Result<(), MapError> {
        if slot >= MAX_OPS {
            return Err(MapError::TooLong { ops: slot + 1 });
        }
        self.code.resize(slot, Op::Nop);
        self.code.push(op);
        let now = slot as u64 * TICKS_PER_CYCLE;
        for r in op.writes() {
            self.ready[r.index()] = now + latency(op.class()) + extra;
        }
        Ok(())
    }
}

/// The direction from site `from` toward its neighbour `to`.
fn toward(links: &[Links], from: usize, to: usize) -> Dir {
    let l = links[from];
    let d = if to == from + 1 { l.next } else { l.prev };
    d.expect("a move between neighbouring sites")
}

/// Place `evs` on the sites of `links` (lane 0's directions): one padded
/// slot stream per site, all of one length.
pub(super) fn place(evs: &[Ev], links: &[Links]) -> Result<Vec<Vec<Op>>, MapError> {
    let mut pes: Vec<Pe> = links
        .iter()
        .map(|_| Pe {
            code: Vec::new(),
            ready: [0; NREGS],
        })
        .collect();
    let mut taken: HashMap<(usize, usize), usize> = HashMap::new();
    for &ev in evs {
        match ev {
            Ev::Op(s, op) => {
                let extra = if matches!(op, Op::Recv { .. }) {
                    PORT_TICKS
                } else {
                    0
                };
                let slot = pes[s].slot(&op.reads(), 0);
                pes[s].put(slot, op, extra)?;
            }
            Ev::Move { from, to, s, d } => {
                let free = taken.get(&(from, to)).map_or(0, |&r| r + 1);
                let send = pes[from].slot(&[s], free);
                let dir = toward(links, from, to);
                pes[from].put(send, Op::Send { dir, s }, 0)?;
                let valid =
                    send as u64 * TICKS_PER_CYCLE + latency(crate::op::Class::Move) + HOP_TICKS;
                let after = (send + 1).max(valid.div_ceil(TICKS_PER_CYCLE) as usize);
                let recv = pes[to].slot(&[d], after);
                let dir = toward(links, to, from);
                pes[to].put(recv, Op::Recv { d, dir }, 0)?;
                taken.insert((from, to), recv);
            }
        }
    }
    let end = pes
        .iter()
        .flat_map(|p| p.ready)
        .max()
        .unwrap_or(0)
        .div_ceil(TICKS_PER_CYCLE) as usize;
    let len = pes.iter().map(|p| p.code.len()).max().unwrap_or(0).max(end);
    if len > MAX_OPS {
        return Err(MapError::TooLong { ops: len });
    }
    Ok(pes
        .into_iter()
        .map(|mut p| {
            p.code.resize(len, Op::Nop);
            p.code
        })
        .collect())
}
