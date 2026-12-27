#![doc = "Live QF_BV certificates for finite Law L13 MIR networks."]
#![doc = ""]
#![doc = "Every register is a free BV32 input. Channels start empty. The zero mask"]
#![doc = "lists additional (region, register) pairs to constrain at entry. A pop"]
#![doc = "tests its destination at the point of use, so a register cleared by an"]
#![doc = "earlier send can start with an arbitrary payload. The same rule applies"]
#![doc = "to width checks on computed payloads. Receipts retain per-channel order"]
#![doc = "as in MIR's Execution. Each proof checks satisfiability before it can"]
#![doc = "succeed and verifies any counterexample with the concrete MIR executor."]
#![doc = ""]
#![doc = "MIR requires balanced token counts, so a complete traversal from empty"]
#![doc = "queues leaves them empty. The ring state is retained across inversion."]
#![doc = "The public MIR policies omit channel-ID priority. For HighestChannelFirst,"]
#![doc = "a model must also exhibit divergence under MIR round robin."]
#![doc = "Run the report with `cargo run --locked -p recant-smt --example spatial_prog_certs -- OUTPUT_DIR`."]

pub mod certs;
pub mod encode;
pub mod replay;
mod ring;
mod schedule;

pub use certs::{
    prove_rewrite_equivalence, prove_rewrite_equivalence_in, prove_roundtrip_identity,
    prove_roundtrip_identity_in, prove_schedule_invariance, prove_schedule_invariance_in,
};
pub use encode::encode;
pub use schedule::{SchedulePolicy, schedule};
