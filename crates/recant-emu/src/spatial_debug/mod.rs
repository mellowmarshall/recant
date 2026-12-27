//! Instruction-level time travel for Edition "2028" spatial PISA-T clusters.
//!
//! A tick issues one bridge action or one PISA attempt, including a terminating
//! HALT. An explicitly empty segment takes one control tick. The selected
//! island retains its turn until its segment finishes, preserving the action
//! order of [`crate::spatial_cluster::exec_forward`]. A tick is a debugger
//! position, independent of the profile's per-island logical clock times.
//!
//! [`Session`] reverses the actual issue order. Its history holds scheduler
//! progress and instruction boundaries. Only explicit [`Session::snapshot`]
//! calls copy memory and FIFO contents. A commit always stops forward travel
//! and sets a lower bound on all subsequent reverse commands.
//!
//! Watches observe the destination state of each step. Waiting endpoints
//! are sampled at the start of each forward tick and reported again when
//! that tick is undone. A deadlock has no tick to issue. Its blocked
//! endpoints can still match stall watches, without incrementing counters.
//! A hit takes precedence over any simultaneous halt, start or fence.

mod report;
mod session;
mod snapshot;
mod watch;

pub use report::{DebugReport, TraceLeg};
pub use session::Session;
pub use snapshot::{Change, ChannelSnapshot, ClusterSnapshot, IslandSnapshot, SnapshotDiff};
pub use watch::{Event, Stall, Stop, StopReason, Transfer, Watch, WatchHit, WatchId};
