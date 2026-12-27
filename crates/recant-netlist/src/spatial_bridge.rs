#![doc = "Bounded reversible SPSC channels. The caller owns the inverse trace,
including each received word. A commit consumes one word at the external
horizon and has no inverse.

The RTL operates on one arbitration clock. Synchronize endpoint requests and
payloads before presenting them to the bridge. A collision stalls every
request. The differential bench models distinct endpoint rates at this
interface. The SPICE and resource models are [I] UNCALIBRATED."]

mod report;
mod sim;
mod spec;
mod spice;
mod tb;
mod verilog;

pub use report::{BridgeReport, bridges_json, bridges_markdown};
pub use sim::BridgeSim;
pub use spec::{BridgeDomain, BridgeLinkKind, BridgeSpec};
pub use spice::{BridgePhysical, emit_bridge_spice};
pub use tb::emit_bridge_testbench;
pub use verilog::emit_bridge_verilog;
