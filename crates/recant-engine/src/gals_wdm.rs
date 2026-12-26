use recant_energy::WORD_BITS;

use crate::gals_exec::{GalsError, IslandClock};

/// Scope of the link figures in both portability reports.
pub const PROVENANCE: &str = "[I] UNCALIBRATED analytical link model. Energy covers transmitted bits only. No silicon measurements.";

/// A directed physical link. A word occupies a FIFO credit from launch
/// through consumption. Each optical wavelength carries one word at a
/// time and becomes available at arrival, even if the FIFO stays full.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum InterconnectSpec {
    /// One latch, readable at the next shared edge, no conversion charge.
    SynchronousWire,
    /// Pipelined electrical crossing between independently clocked arrays.
    RtwoGalsSerDes {
        /// Delay from launch to visibility at the receiver.
        flight_time_ps: u64,
        /// Serializer and deserializer together, pJ per transmitted bit.
        serdes_pj_per_bit: f64,
        /// Capacity including words in flight.
        fifo_depth_words: usize,
    },
    /// Optical bus priced under [I] UNCALIBRATED assumptions.
    WdmMicrocombLink {
        /// Parallel wavelengths on this directed bus.
        wavelength_lanes: usize,
        /// Delay from launch to visibility at the receiver.
        flight_time_ps: u64,
        /// Allocated laser and comb energy per transmitted bit.
        laser_comb_pj_per_bit: f64,
        /// Electrical to optical and back, both ends combined.
        eoe_tx_rx_pj_per_bit: f64,
        /// Capacity including words in flight.
        fifo_depth_words: usize,
    },
}

impl InterconnectSpec {
    /// FIFO capacity in 32-bit engine words.
    pub fn depth(self) -> usize {
        match self {
            Self::SynchronousWire => 1,
            Self::RtwoGalsSerDes {
                fifo_depth_words, ..
            }
            | Self::WdmMicrocombLink {
                fifo_depth_words, ..
            } => fifo_depth_words,
        }
    }

    /// Number of optical lanes, zero for electrical connections.
    pub fn lanes(self) -> usize {
        match self {
            Self::WdmMicrocombLink {
                wavelength_lanes, ..
            } => wavelength_lanes,
            _ => 0,
        }
    }

    /// One-way delay including the holding cycle of a synchronous latch.
    pub fn flight_ps(self, sender: IslandClock) -> u64 {
        match self {
            Self::SynchronousWire => sender.period_ps,
            Self::RtwoGalsSerDes { flight_time_ps, .. }
            | Self::WdmMicrocombLink { flight_time_ps, .. } => flight_time_ps,
        }
    }

    /// Communication energy for one engine word, pJ.
    pub fn word_pj(self) -> f64 {
        let bit = match self {
            Self::SynchronousWire => 0.0,
            Self::RtwoGalsSerDes {
                serdes_pj_per_bit, ..
            } => serdes_pj_per_bit,
            Self::WdmMicrocombLink {
                laser_comb_pj_per_bit,
                eoe_tx_rx_pj_per_bit,
                ..
            } => laser_comb_pj_per_bit + eoe_tx_rx_pj_per_bit,
        };
        WORD_BITS as f64 * bit
    }

    /// Refuse invalid physical assumptions or an unrepresentable ledger.
    pub fn validate(self, a: IslandClock, b: IslandClock) -> Result<(), GalsError> {
        a.validate()?;
        b.validate()?;
        let positive = |x: f64| x.is_finite() && x > 0.0;
        let valid = match self {
            Self::SynchronousWire => a == b,
            Self::RtwoGalsSerDes {
                serdes_pj_per_bit, ..
            } => positive(serdes_pj_per_bit),
            Self::WdmMicrocombLink {
                wavelength_lanes,
                laser_comb_pj_per_bit,
                eoe_tx_rx_pj_per_bit,
                ..
            } => {
                wavelength_lanes > 0
                    && positive(laser_comb_pj_per_bit)
                    && positive(eoe_tx_rx_pj_per_bit)
            }
        };
        if !valid
            || self.flight_ps(a) == 0
            || self.depth() == 0
            || !(self.word_pj() * u64::MAX as f64).is_finite()
        {
            return Err(GalsError::Invalid("interconnect"));
        }
        Ok(())
    }
}

/// Per directed crossing in one traversal. Flight costs add across
/// launches, including overlapping flights. Wall time is reported apart.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct LinkStats {
    /// Words launched, including those still in flight.
    pub words: u64,
    /// High water mark over both waiting and traveling words.
    pub max_occupancy: usize,
    /// Maximum number of wavelengths simultaneously in use.
    pub peak_busy_lanes: usize,
    /// Peak fraction of wavelengths in use, zero for electrical links.
    pub peak_lane_utilization: f64,
    /// Aggregate one-way flight time, ps.
    pub flight_ps: u128,
    /// Aggregate flight duration rounded up to receiver cycles per word.
    pub flight_cycles: u128,
    /// Dynamic link energy including any converters used by this traversal.
    pub energy_pj: f64,
}
