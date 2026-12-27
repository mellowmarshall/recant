//! Edition 2028 L13-Lower. A bounded refinement of a single SPSC channel.
//!
//! The syntax lowering uses u32 cursors and count, a guarded wrap branch,
//! and MemOp::Exch (here expanded as three XORs). The inverse follows the
//! exit test. The horizon bit summarizes whether the schedule has committed.
//! Output consumes one head, emits it and retains a receipt. Only the horizon
//! transition itself leaves the queue unchanged.
//!
//! The FIFO projection forgets rotation and horizon. Reconstruction therefore
//! keeps head and the horizon alongside the sequence. Transfers are bijections
//! on their enabled, pre-horizon domains including the external register.
//!
//! Run `cargo run -p recant-lawgen --example spatial_l13_lower -- DIR` for
//! the live evidence. This uses the same required solver as L13.

mod bend;
mod oracle;
mod replay;
mod report;
mod ring;
mod sequence;
mod smt;
mod verify;

#[cfg(test)]
mod tests;

pub use crate::spatial_l13_laws::WIDTHS;
use crate::spatial_l13_laws::{Model, pack};
pub use bend::generate_spatial_l13_lower_bend_laws;
pub use report::Report;
use std::collections::BTreeMap;
pub use verify::verify_spatial_l13_lower;

/// The one-slot boundary, the non-power-of-two case, and larger rings.
pub const CAPACITIES: [usize; 5] = [1, 2, 3, 4, 8];

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Law {
    Send,
    Recv,
    Unsend,
    Unrecv,
    SendUndo,
    RecvUndo,
    Space,
    Data,
    Target,
    Commute,
    Single,
    Commit,
    Output,
    Rebuild,
    Project,
}

impl Law {
    fn labels(self, n: usize) -> (&'static str, &'static str) {
        use Law::*;
        match self {
            Send => ("LOWER_SEND", "increment tail without wrapping"),
            Recv => ("LOWER_RECV", "leave the old head dirty"),
            Unsend => (
                "LOWER_UNSEND",
                if n == 1 {
                    "decrement tail without wrapping"
                } else {
                    "retreat from head instead of tail"
                },
            ),
            Unrecv => ("LOWER_UNRECV", "decrement head without wrapping"),
            SendUndo => ("LOWER_SEND_UNSEND", "omit count increment"),
            RecvUndo => ("LOWER_RECV_UNRECV", "omit count decrement"),
            Space => ("LOWER_FULL", "skip full guard"),
            Data => ("LOWER_EMPTY", "skip empty guard"),
            Target => ("LOWER_TARGET", "skip clean destination guard"),
            Commute => ("LOWER_COMMUTE", "send into head"),
            Single => ("LOWER_SINGLE", "allow send on full"),
            Commit => ("LOWER_HORIZON", "allow reversal after commit"),
            Output => ("LOWER_OUTPUT", "lose the receipt word"),
            Project => ("LOWER_PROJECT", "erase the first logical word"),
            Rebuild => ("LOWER_REBUILD", "erase physical slot zero"),
        }
    }
}

/// Independent satisfiability queries for one bound and one law.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Obligation {
    /// Stable law identifier.
    pub id: &'static str,
    /// Semantic change in the counterexample search.
    pub fault: &'static str,
    /// Exact preconditions of the theorem, expected satisfiable.
    pub premises: String,
    /// Stronger, satisfiable boundary case of the same premises.
    pub boundary: String,
    /// Premises and negated conclusion, expected unsatisfiable.
    pub theorem: String,
    /// Faulty transition and the same negated conclusion, requesting a model.
    pub mutant: String,
    law: Law,
    inputs: BTreeMap<String, usize>,
}

fn validate(n: usize, w: usize) -> Result<(), String> {
    if !CAPACITIES.contains(&n) || !WIDTHS.contains(&w) {
        return Err(format!("unsupported L13-Lower bounds N={n} W={w}"));
    }
    Ok(())
}

/// Generate standalone QF_BV scripts. For capacity one, exclusion replaces
/// commutation because no occupancy enables both operations.
pub fn generate_spatial_l13_lower(n: usize, w: usize) -> Result<Vec<Obligation>, String> {
    use Law::*;
    validate(n, w)?;
    Ok([
        Send,
        Recv,
        Unsend,
        Unrecv,
        SendUndo,
        RecvUndo,
        Space,
        Data,
        Target,
        if n == 1 { Single } else { Commute },
        Commit,
        Output,
        Rebuild,
        Project,
    ]
    .into_iter()
    .map(|law| smt::emit(law, n, w))
    .collect())
}
