//! Unified 4-link physical spatial channel fabric with Kahn-reversible
//! execution and explicit irreversible external commit-horizon tracking.
//!
//! All link latency, capacitive, transceiver, and WDM figures are
//! `[I] UNCALIBRATED` analytical parameters applied to exact reversible
//! 32-bit word transfers across GALS islands.

mod channel;
pub mod exec;
pub mod horizon;
pub mod profiles;
pub(crate) mod region;
pub mod report;
pub mod verify;

use std::error::Error;
use std::fmt;

use recant_energy::WORD_BITS;

use crate::gals_exec::{GalsError, IslandClock};
use crate::hetero_bridge::{IslandTech, Transceiver, valid_price};

pub use exec::SpatialFabricExecutor;
pub use horizon::{
    CommitHorizon, HorizonEvent, SpatialIslandRun, SpatialLinkStats, SpatialRunStats,
};
pub use profiles::{TORTURE_CLOCK_PROFILES, TORTURE_DEPTHS, TortureClockProfile};
pub use verify::{
    LinkComparisonRow, SpatialFabricReport, TortureCaseResult, TortureSummary,
    build_spatial_fabric_report, compare_four_links, run_torture_suite,
};

/// Schema version for spatial fabric JSON reports.
pub const SCHEMA_VERSION: &str = "1.0.0";

/// Explicit calibration boundary carried by all JSON and Markdown outputs.
pub const PROVENANCE: &str = "[I] UNCALIBRATED analytical 4-link spatial channel fabric (SyncWire, HybridBond, SerDes, OpticalWdm). Energy covers transmitted bits and idealized compute only. No silicon measurements or optical noise model.";

/// Four swappable physical interconnect descriptors for Edition 2028 spatial channels.
#[derive(Clone, Copy, Debug, Eq, Hash, Ord, PartialEq, PartialOrd)]
pub enum SpatialLinkKind {
    /// On-die synchronous wire (matched/harmonic domain or CDC synchronizer penalty).
    SyncWire,
    /// 3D vertical Cu-Cu/TSV hybrid bond (ultra-low latency and capacitive energy).
    HybridBond,
    /// Electrical inter-island SerDes transceiver for arbitrary asynchronous ratios.
    SerDes,
    /// Kerr microcomb MRR WDM optical lane with exact boundary EOE accounting.
    OpticalWdm,
}

impl SpatialLinkKind {
    /// Canonical deterministic ordering of all four physical link kinds.
    pub const ALL: [Self; 4] = [
        Self::SyncWire,
        Self::HybridBond,
        Self::SerDes,
        Self::OpticalWdm,
    ];

    /// Canonical machine-readable key for JSON schemas and CLI filters.
    pub const fn key(self) -> &'static str {
        match self {
            Self::SyncWire => "wire",
            Self::HybridBond => "hybrid_bond",
            Self::SerDes => "serdes",
            Self::OpticalWdm => "wdm",
        }
    }

    /// Human-readable display label for Markdown comparison tables.
    pub const fn label(self) -> &'static str {
        match self {
            Self::SyncWire => "SyncWire",
            Self::HybridBond => "HybridBond",
            Self::SerDes => "SerDes",
            Self::OpticalWdm => "OpticalWdm",
        }
    }

    /// Parse a canonical link key back into a [`SpatialLinkKind`].
    pub fn parse_key(key: &str) -> Option<Self> {
        match key {
            "wire" => Some(Self::SyncWire),
            "hybrid_bond" => Some(Self::HybridBond),
            "serdes" => Some(Self::SerDes),
            "wdm" => Some(Self::OpticalWdm),
            _ => None,
        }
    }
}

/// `[I] UNCALIBRATED` physical descriptor for a directed spatial channel.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum SpatialLinkSpec {
    /// On-die synchronous wire. Matched or aligned harmonic clocks pay only
    /// `flight_ps` and `wire_pj_per_word`; unaligned domains require a positive
    /// `synchronizer_penalty_ps` and add synchronizer delay and energy.
    SyncWire {
        /// Base wire and latch propagation delay, ps.
        flight_ps: u64,
        /// Capacitive wire energy per 32-bit word, pJ.
        wire_pj_per_word: f64,
        /// Synchronizer penalty when crossing unaligned or non-harmonic clocks, ps.
        synchronizer_penalty_ps: u64,
        /// Extra synchronizer energy per 32-bit word when engaged, pJ.
        synchronizer_pj_per_word: f64,
        /// FIFO capacity in 32-bit words, including in-flight words.
        fifo_depth_words: usize,
    },
    /// 3D vertical Cu-Cu/TSV hybrid bond with high vertical density and zero EOE.
    HybridBond {
        /// Vertical hop propagation delay, ps.
        flight_ps: u64,
        /// Capacitive vertical bond energy per 32-bit word, pJ.
        bond_pj_per_word: f64,
        /// Parallel vertical bond lanes available on the crossing.
        vertical_lanes: usize,
        /// FIFO capacity in 32-bit words, including in-flight words.
        fifo_depth_words: usize,
    },
    /// Electrical inter-island serializer/deserializer with zero optical EOE.
    SerDes {
        /// Serialization, flight, and deserialization latency, ps.
        flight_ps: u64,
        /// Transceiver energy per transmitted bit, pJ/bit.
        serdes_pj_per_bit: f64,
        /// FIFO capacity in 32-bit words, including in-flight words.
        fifo_depth_words: usize,
    },
    /// Kerr microcomb MRR WDM optical lane with exact electrical/optical EOE counting.
    OpticalWdm {
        /// Parallel wavelength lanes on this directed waveguide.
        wavelength_lanes: usize,
        /// Optical flight delay excluding converters, ps.
        flight_ps: u64,
        /// Allocated laser and microcomb energy per transmitted bit, pJ/bit.
        laser_comb_pj_per_bit: f64,
        /// Directional modulator (E->O) and detector (O->E) conversion costs.
        transceiver: Transceiver,
        /// FIFO capacity in 32-bit words, including in-flight words.
        fifo_depth_words: usize,
    },
}

/// True when two clocks have identical phase and an exact integer period ratio.
pub fn clocks_harmonic_aligned(a: IslandClock, b: IslandClock) -> bool {
    a.period_ps > 0
        && b.period_ps > 0
        && a.phase_ps == b.phase_ps
        && (a.period_ps.is_multiple_of(b.period_ps) || b.period_ps.is_multiple_of(a.period_ps))
}

pub(crate) fn valid_non_negative_price(x: f64) -> bool {
    x.is_finite() && x >= 0.0 && (4.0 * x * u128::MAX as f64).is_finite()
}

impl SpatialLinkSpec {
    /// Classify this descriptor into its canonical [`SpatialLinkKind`].
    pub const fn kind(self) -> SpatialLinkKind {
        match self {
            Self::SyncWire { .. } => SpatialLinkKind::SyncWire,
            Self::HybridBond { .. } => SpatialLinkKind::HybridBond,
            Self::SerDes { .. } => SpatialLinkKind::SerDes,
            Self::OpticalWdm { .. } => SpatialLinkKind::OpticalWdm,
        }
    }

    /// FIFO credit capacity in 32-bit words.
    pub const fn depth(self) -> usize {
        match self {
            Self::SyncWire {
                fifo_depth_words, ..
            }
            | Self::HybridBond {
                fifo_depth_words, ..
            }
            | Self::SerDes {
                fifo_depth_words, ..
            }
            | Self::OpticalWdm {
                fifo_depth_words, ..
            } => fifo_depth_words,
        }
    }

    /// Parallel physical lanes tracked by the channel (0 when uncontended).
    pub const fn lanes(self) -> usize {
        match self {
            Self::HybridBond { vertical_lanes, .. } => vertical_lanes,
            Self::OpticalWdm {
                wavelength_lanes, ..
            } => wavelength_lanes,
            Self::SyncWire { .. } | Self::SerDes { .. } => 0,
        }
    }

    /// `[I] UNCALIBRATED` default physical operating point for each link kind.
    pub fn default_for(kind: SpatialLinkKind, fifo_depth_words: usize) -> Self {
        match kind {
            SpatialLinkKind::SyncWire => Self::SyncWire {
                flight_ps: 40,
                wire_pj_per_word: 0.32,
                synchronizer_penalty_ps: 120,
                synchronizer_pj_per_word: 0.08,
                fifo_depth_words,
            },
            SpatialLinkKind::HybridBond => Self::HybridBond {
                flight_ps: 15,
                bond_pj_per_word: 0.064,
                vertical_lanes: 64,
                fifo_depth_words,
            },
            SpatialLinkKind::SerDes => Self::SerDes {
                flight_ps: 360,
                serdes_pj_per_bit: 0.125,
                fifo_depth_words,
            },
            SpatialLinkKind::OpticalWdm => Self::OpticalWdm {
                wavelength_lanes: 8,
                flight_ps: 180,
                laser_comb_pj_per_bit: 0.015_625,
                transceiver: Transceiver::default(),
                fifo_depth_words,
            },
        }
    }

    /// Validate physical parameters, endpoint technologies, and clock compatibility.
    pub fn validate(
        self,
        from_tech: IslandTech,
        to_tech: IslandTech,
        from_clock: IslandClock,
        to_clock: IslandClock,
    ) -> Result<(), SpatialFabricError> {
        from_clock.validate()?;
        to_clock.validate()?;
        if self.depth() == 0 {
            return Err(SpatialFabricError::Invalid("fifo depth must be positive"));
        }
        let photonic_endpoint =
            from_tech == IslandTech::PhotonicMzi || to_tech == IslandTech::PhotonicMzi;
        if photonic_endpoint && self.kind() != SpatialLinkKind::OpticalWdm {
            return Err(SpatialFabricError::Invalid(
                "photonic island requires OpticalWdm link",
            ));
        }
        match self {
            Self::SyncWire {
                flight_ps,
                wire_pj_per_word,
                synchronizer_penalty_ps,
                synchronizer_pj_per_word,
                ..
            } => {
                if flight_ps == 0
                    || !valid_price(wire_pj_per_word)
                    || !valid_non_negative_price(synchronizer_pj_per_word)
                {
                    return Err(SpatialFabricError::Invalid("SyncWire parameters"));
                }
                if !clocks_harmonic_aligned(from_clock, to_clock) {
                    if synchronizer_penalty_ps == 0 {
                        return Err(SpatialFabricError::IncompatibleClockDomain {
                            from: from_clock,
                            to: to_clock,
                        });
                    }
                    flight_ps
                        .checked_add(synchronizer_penalty_ps)
                        .ok_or(SpatialFabricError::Invalid("SyncWire delay overflow"))?;
                    if !valid_price(wire_pj_per_word + synchronizer_pj_per_word) {
                        return Err(SpatialFabricError::Invalid("SyncWire energy overflow"));
                    }
                }
            }
            Self::HybridBond {
                flight_ps,
                bond_pj_per_word,
                vertical_lanes,
                ..
            } => {
                if flight_ps == 0 || vertical_lanes == 0 || !valid_price(bond_pj_per_word) {
                    return Err(SpatialFabricError::Invalid("HybridBond parameters"));
                }
            }
            Self::SerDes {
                flight_ps,
                serdes_pj_per_bit,
                ..
            } => {
                let word_pj = WORD_BITS as f64 * serdes_pj_per_bit;
                if flight_ps == 0 || !valid_price(serdes_pj_per_bit) || !valid_price(word_pj) {
                    return Err(SpatialFabricError::Invalid("SerDes parameters"));
                }
            }
            Self::OpticalWdm {
                wavelength_lanes,
                flight_ps,
                laser_comb_pj_per_bit,
                transceiver,
                ..
            } => {
                transceiver.validate()?;
                let laser_word_pj = WORD_BITS as f64 * laser_comb_pj_per_bit;
                if wavelength_lanes == 0
                    || flight_ps == 0
                    || !valid_price(laser_comb_pj_per_bit)
                    || !valid_price(laser_word_pj)
                {
                    return Err(SpatialFabricError::Invalid("OpticalWdm parameters"));
                }
                let max_conv_ps = transceiver
                    .eo
                    .latency_ps
                    .checked_add(transceiver.oe.latency_ps)
                    .ok_or(SpatialFabricError::Invalid("OpticalWdm delay overflow"))?;
                flight_ps
                    .checked_add(max_conv_ps)
                    .ok_or(SpatialFabricError::Invalid("OpticalWdm delay overflow"))?;
                let max_word_pj =
                    laser_word_pj + transceiver.eo.pj_per_word + transceiver.oe.pj_per_word;
                if !valid_price(max_word_pj) {
                    return Err(SpatialFabricError::Invalid("OpticalWdm energy overflow"));
                }
            }
        }
        Ok(())
    }
}

/// Directed physical spatial channel between two islands.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct SpatialChannel {
    /// Forward `(island_index, output_port)`.
    pub from: (usize, usize),
    /// Forward `(island_index, input_port)`.
    pub to: (usize, usize),
    /// Swappable physical channel descriptor.
    pub spec: SpatialLinkSpec,
}

/// Fail-closed errors for spatial fabric validation, execution, and commit horizons.
#[derive(Clone, Debug, Eq, PartialEq)]
pub enum SpatialFabricError {
    /// Invalid topology, clock, port binding, or physical parameter.
    Invalid(&'static str),
    /// Two islands share the same non-empty identifier.
    DuplicateIslandName(String),
    /// A channel endpoint connects an island to itself.
    SelfLoop {
        /// Offending island index.
        island: usize,
    },
    /// A `SyncWire` crossed unaligned clocks with zero synchronizer penalty.
    IncompatibleClockDomain {
        /// Source island clock.
        from: IslandClock,
        /// Destination island clock.
        to: IslandClock,
    },
    /// Reversal was attempted across a committed irreversible external horizon.
    HorizonNotReversible {
        /// Number of committed horizon events blocking reversal.
        horizon_events: usize,
        /// Total 32-bit words committed across the irreversible boundary.
        committed_words: u64,
    },
    /// Underlying GALS executor fault, deadlock, or step budget exhaustion.
    Gals(GalsError),
}

impl From<GalsError> for SpatialFabricError {
    fn from(err: GalsError) -> Self {
        Self::Gals(err)
    }
}

impl fmt::Display for SpatialFabricError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Invalid(msg) => write!(f, "invalid spatial fabric: {msg}"),
            Self::DuplicateIslandName(name) => write!(f, "duplicate island name: {name}"),
            Self::SelfLoop { island } => write!(f, "self-loop channel on island {island}"),
            Self::IncompatibleClockDomain { from, to } => write!(
                f,
                "SyncWire requires harmonic aligned clocks or non-zero synchronizer penalty ({from:?} -> {to:?})"
            ),
            Self::HorizonNotReversible {
                horizon_events,
                committed_words,
            } => write!(
                f,
                "cannot reverse across committed external horizon ({horizon_events} events, {committed_words} words); restore pre-commit state first"
            ),
            Self::Gals(err) => write!(f, "GALS executor error: {err:?}"),
        }
    }
}

impl Error for SpatialFabricError {}
