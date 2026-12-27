use crate::verilog::is_verilog_ident;

/// Transport between the two endpoints.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BridgeLinkKind {
    /// Synchronous electrical interconnect.
    SyncWire,
    /// Vertical electrical interconnect.
    HybridBond,
    /// Serializer and deserializer.
    SerDes,
    /// Wavelength-division multiplexed optical lanes.
    OpticalWdm,
}

impl BridgeLinkKind {
    /// Channel descriptor in source and reports.
    pub fn as_str(self) -> &'static str {
        match self {
            Self::SyncWire => "wire",
            Self::HybridBond => "hybrid_bond",
            Self::SerDes => "serdes",
            Self::OpticalWdm => "wdm",
        }
    }
}

/// Physical domain of one endpoint.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BridgeDomain {
    /// Four-phase 2LAL.
    Lal2,
    /// Eight-phase S2LAL.
    S2Lal,
    /// Resonant travelling wave.
    Rtwo,
    /// Optical endpoint.
    Optical,
}

impl BridgeDomain {
    /// Stable physical domain label.
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Lal2 => "2lal",
            Self::S2Lal => "s2lal",
            Self::Rtwo => "rtwo",
            Self::Optical => "optical",
        }
    }
}

/// Shared logical and physical configuration.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct BridgeSpec {
    /// Simple identifier shared by both circuit formats.
    pub name: String,
    /// Payload width, 1 through 32.
    pub word_bits: usize,
    /// Number of outstanding words, 1 through 16.
    pub capacity: usize,
    /// Transport medium.
    pub link: BridgeLinkKind,
    /// Producer.
    pub src_domain: BridgeDomain,
    /// Consumer.
    pub dst_domain: BridgeDomain,
    /// Expose an irreversible dequeue separate from reversible receives.
    pub allow_commit_horizon: bool,
}

impl BridgeSpec {
    /// Reject invalid names and sizes before calculating masks or allocating slots.
    pub fn validate(&self) -> Result<(), &'static str> {
        if !is_verilog_ident(&self.name) {
            return Err("invalid bridge identifier");
        }
        if !(1..=32).contains(&self.word_bits) {
            return Err("bridge word width outside 1..=32");
        }
        if !(1..=16).contains(&self.capacity) {
            return Err("bridge capacity outside 1..=16");
        }
        Ok(())
    }

    pub(super) fn mask(&self) -> u32 {
        u32::MAX >> (32 - self.word_bits)
    }

    pub(super) fn pointer_bits(&self) -> usize {
        (self.capacity.next_power_of_two().ilog2() as usize).max(1)
    }

    pub(super) fn count_bits(&self) -> usize {
        self.capacity.ilog2() as usize + 1
    }
}
