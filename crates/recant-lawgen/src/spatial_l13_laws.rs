#![doc = "Edition 2028 Law L13. Bounded spatial obligations, executable Bend equations and a Z3 checker."]
#![doc = "Each proof asks for a violation, checks its premises separately and has a falsifiable twin."]
#![doc = "A single-slot FIFO has no interior occupancy. Its separate exclusion law checks readiness."]
#![doc = ""]
#![doc = "Use `generate_spatial_l13_laws(n, w)` to inspect standalone SMT-LIB2 scripts."]
#![doc = "Run `cargo run --locked -p recant-lawgen --example spatial_l13_laws -- DIR`"]
#![doc = "to check all bounds and write both catalogs. The checker and live tests require Z3."]
#![doc = "They look for `z3-<version>/bin/z3` under `RECANT_TOOLS` (default in `config/tools-dir`)."]
#![doc = "The version comes from `scripts/smt/z3.pin`. If the file is absent, they use `z3` on `PATH`."]
#![doc = "Replay with the same Z3 build for byte-identical files."]
#![doc = "Kahn laws compare ready steps on bounded states. They make no liveness claim."]

mod bend;
mod fifo;
mod obligations;
mod replay;
mod report;
mod verify;

use std::collections::BTreeMap;

pub use bend::generate_spatial_l13_bend_laws;
pub(crate) use fifo::pack;
pub use report::Report;
pub use verify::verify_spatial_l13_laws;
pub(crate) use verify::{Model, parse_model, solve};

/// Widths of the physical FIFO cells.
pub const WIDTHS: [usize; 3] = [8, 16, 32];

const COST: &str = concat!(
    "[I] UNCALIBRATED. Unsigned transport costs per transfer. OpticalWdm has zero ",
    "conversions and transport no higher than SyncWire, HybridBond or SerDes. ",
    "Each electrical path pays one positive c_eoe. Sums use W+1 bits."
);

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Law {
    Send,
    Recv,
    Unsend,
    Unrecv,
    EmptySlots,
    Disjoint,
    Concurrent,
    Single,
    Narrow,
    Isolation,
    Commit,
    Optical,
}

impl Law {
    fn labels(self) -> (&'static str, &'static str) {
        match self {
            Self::Send => ("L13_SEND_UNSEND_INV", "retain sender word"),
            Self::Recv => ("L13_RECV_UNRECV_INV", "overwrite a nonzero target"),
            Self::Unsend => ("L13_UNSEND_SEND_INV", "lose the removed tail word"),
            Self::Unrecv => ("L13_UNRECV_RECV_INV", "decrement head without wrap"),
            Self::EmptySlots => (
                "L13_ZERO_SLOT_PRESERVATION",
                "leave the received head dirty",
            ),
            Self::Disjoint => ("L13_KAHN_DISJOINT_COMMUTE", "allow channel aliasing"),
            Self::Concurrent => ("L13_KAHN_SAME_CHAN_CONFLUENCE", "send into a full FIFO"),
            Self::Single => ("L13_KAHN_SINGLE_SLOT_EXCLUSION", "grant credit on full"),
            Self::Narrow => ("L13_NARROW_WIDTH_BOUNDS", "omit incoming width guard"),
            Self::Isolation => ("L13_REGION_ISOLATION", "broadcast a local write"),
            Self::Commit => ("L13_COMMIT_IRREVERSIBLE", "discard the receipt word"),
            Self::Optical => ("L13_OPTICAL_EOE_MONOTONICITY", "omit SerDes conversion"),
        }
    }
}

/// Three independent SMT-LIB2 queries for one law and one bound.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Obligation {
    /// Stable law name within the chosen bounds.
    pub id: &'static str,
    /// Fault injected into the paired query.
    pub fault: &'static str,
    /// Preconditions only. Expect sat.
    pub premises: String,
    /// Counterexample search for the intact law. Expect unsat.
    pub theorem: String,
    /// Faulty version with a model request. Expect sat.
    pub mutant: String,
    law: Law,
    inputs: BTreeMap<String, usize>,
}

fn check_capacity(cap: usize) -> Result<(), String> {
    if (1..=4).contains(&cap) {
        Ok(())
    } else {
        Err(format!("FIFO capacity {cap} outside 1..=4"))
    }
}

/// Generate all applicable script triples for N = 1..=4 and W = 8, 16 or 32.
/// At N = 1 exclusion replaces the infeasible concurrent send and receive.
pub fn generate_spatial_l13_laws(cap: usize, width: usize) -> Result<Vec<Obligation>, String> {
    use Law::*;
    check_capacity(cap)?;
    if !WIDTHS.contains(&width) {
        return Err(format!("unsupported FIFO word width {width}"));
    }
    Ok([
        Send,
        Recv,
        Unsend,
        Unrecv,
        EmptySlots,
        Disjoint,
        if cap == 1 { Single } else { Concurrent },
        Narrow,
        Isolation,
        Commit,
        Optical,
    ]
    .into_iter()
    .map(|law| obligations::emit(law, cap, width))
    .collect())
}
