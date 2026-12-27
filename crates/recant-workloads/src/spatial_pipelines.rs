#![doc = "Bounded, word-at-a-time spatial reference pipelines."]
#![doc = "Each island owns one frame of local storage. Only SPSC words cross an"]
#![doc = "island boundary. The scheduler interleaves successful local operations"]
#![doc = "and transfers on one thread. Counters measure this model, not cycles."]

mod ai;
mod crypto;
mod dsp;
mod pipeline;
mod report;
pub mod stream;

pub use ai::{rev_transformer, rev_transformer_inverse};
pub use crypto::{chacha20_arx, chacha20_arx_inverse};
pub use dsp::{HaarBands, fft8_q15, fir_q15, haar_lift, haar_lift_inverse};
pub use report::{Report, verify};
pub use stream::{ChannelStats, Policy};

use alloc::vec::Vec;

/// Failure of a stream operation, a pipeline or a golden comparison.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SpatialPipelineError {
    /// Every stream must hold at least one word.
    ZeroCapacity,
    /// Storage or the number of operations exceeds representable limits.
    Size,
    /// An enqueue would overwrite a live word.
    Full,
    /// A dequeue would read an absent word.
    Empty,
    /// A move requires an all-zero destination.
    NonZeroTarget,
    /// At least one island has work and all unfinished islands are blocked.
    Deadlock,
    /// A pipeline terminated with live words or an inconsistent boundary.
    Residual,
    /// Input dimensions or values violate the kernel's contract.
    InvalidInput,
    /// The spatial result differs from the sequential reference.
    Parity(&'static str),
    /// Inverse execution did not recover the initial values.
    Restoration(&'static str),
}

use SpatialPipelineError as Error;

/// One policy and the capacity in words of each inter-island channel.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Schedule {
    /// Island selection rule.
    pub policy: Policy,
    /// Number of slots in each FIFO.
    pub capacity: usize,
}

/// One completed execution with all inter-island storage checked empty.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Run<T> {
    /// Spatial result in the golden kernel's layout.
    pub output: T,
    /// Successful island operations and channel traffic.
    pub stats: Stats,
}

/// Measurements for one direction, including every pass through the islands.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Stats {
    /// Each step does one local frame operation or moves one word at one endpoint.
    pub island_steps: usize,
    /// Links in forward topology order, also for an inverse run.
    pub channels: Vec<ChannelStats>,
}
