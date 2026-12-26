//! [I] UNCALIBRATED directional transport. One FIFO credit covers both
//! propagation and conversion. Optical lanes stay busy until arrival.

use crate::gals_channel::{Channel, Transit};
use crate::gals_exec::{Dir, GalsError, IslandClock};
use crate::gals_wdm::LinkStats;
use crate::hybrid_partition::Domain;

/// Functional placement. All three technologies execute exact word operations.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum IslandTech {
    /// Two-level adiabatic logic.
    Adiabatic2Lal,
    /// Split-level adiabatic logic.
    AdiabaticS2Lal,
    /// Optical Mach-Zehnder mesh.
    PhotonicMzi,
}

impl From<Domain> for IslandTech {
    fn from(domain: Domain) -> Self {
        match domain {
            Domain::Adiabatic2Lal => Self::Adiabatic2Lal,
            Domain::PhotonicSi | Domain::PhotonicLn => Self::PhotonicMzi,
        }
    }
}

/// [I] UNCALIBRATED local clock and cost per issued non-padding operation.
#[derive(Clone, Debug, PartialEq)]
pub struct IslandSpec {
    /// Unique identifier within the machine.
    pub name: String,
    /// Determines the physical interface.
    pub tech: IslandTech,
    /// Integer picosecond period and phase.
    pub clock: IslandClock,
    /// Dynamic energy per issued operation, pJ.
    pub pj_per_op: f64,
}

impl IslandTech {
    /// [I] UNCALIBRATED example clock and pJ per issued operation.
    pub fn operating_point(self) -> (IslandClock, f64) {
        let (period_ps, pj_per_op) = match self {
            Self::Adiabatic2Lal => (200, 0.5),
            Self::AdiabaticS2Lal => (300, 0.375),
            Self::PhotonicMzi => (40, 0.125),
        };
        (
            IslandClock {
                period_ps,
                phase_ps: 0,
            },
            pj_per_op,
        )
    }

    /// Start at the example operating point, adjustable before construction.
    pub fn island(self, name: impl Into<String>) -> IslandSpec {
        let (clock, pj_per_op) = self.operating_point();
        IslandSpec {
            name: name.into(),
            tech: self,
            clock,
            pj_per_op,
        }
    }
}

/// [I] UNCALIBRATED cost of one converter, per 32-bit word.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Conversion {
    /// Added one-way delay, ps.
    pub latency_ps: u64,
    /// Added energy, pJ per word.
    pub pj_per_word: f64,
}

/// [I] UNCALIBRATED transceiver pair. A mixed launch uses just one end.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Transceiver {
    /// Modulator.
    pub eo: Conversion,
    /// Detector.
    pub oe: Conversion,
}

impl Default for Transceiver {
    fn default() -> Self {
        Self {
            eo: Conversion {
                latency_ps: 100,
                pj_per_word: 0.25,
            },
            oe: Conversion {
                latency_ps: 150,
                pj_per_word: 0.75,
            },
        }
    }
}

/// At most u64::MAX edges issue at most usize::MAX operations each.
/// Reserve room for compute, transport and conversion in the same sum.
pub(crate) fn valid_price(x: f64) -> bool {
    x > 0.0 && (4.0 * x * u128::MAX as f64).is_finite()
}

impl Transceiver {
    pub(crate) fn validate(self) -> Result<(), GalsError> {
        if [self.eo, self.oe]
            .iter()
            .any(|c| c.latency_ps == 0 || !valid_price(c.pj_per_word))
        {
            return Err(GalsError::Invalid("transceiver"));
        }
        Ok(())
    }
}

/// Transport selected from the actual source and destination of a launch.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BridgeKind {
    /// Electrical wire without converters.
    Electrical,
    /// Waveguide without converters.
    DirectOptical,
    /// One modulator.
    ElectroOptical,
    /// One detector.
    OptoElectrical,
}

impl BridgeKind {
    /// Both adiabatic families share the electrical interface.
    pub fn between(from: IslandTech, to: IslandTech) -> Self {
        use IslandTech::PhotonicMzi;
        match (from, to) {
            (PhotonicMzi, PhotonicMzi) => Self::DirectOptical,
            (PhotonicMzi, _) => Self::OptoElectrical,
            (_, PhotonicMzi) => Self::ElectroOptical,
            _ => Self::Electrical,
        }
    }

    fn conversion(self, tx: Transceiver) -> Option<Conversion> {
        match self {
            Self::ElectroOptical => Some(tx.eo),
            Self::OptoElectrical => Some(tx.oe),
            _ => None,
        }
    }
}

/// [I] UNCALIBRATED one-way medium, excluding transceiver costs.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Bridge {
    /// Forward (island index, output port).
    pub from: (usize, usize),
    /// Forward (island index, input port).
    pub to: (usize, usize),
    /// Shared capacity for waiting and traveling words.
    pub depth: usize,
    /// Optical lanes, ignored on an electrical link.
    pub wavelength_lanes: usize,
    /// Propagation delay, ps.
    pub flight_ps: u64,
    /// Electrical transport or WDM laser and comb energy, pJ per word.
    pub pj_per_word: f64,
}

/// Actual launches in one traversal, in construction order.
#[derive(Clone, Debug, PartialEq)]
pub struct BridgeStats {
    /// Endpoints in traversal order and [I] UNCALIBRATED medium costs.
    pub bridge: Bridge,
    /// Interface in the direction traveled.
    pub kind: BridgeKind,
    /// GALS traffic including [I] UNCALIBRATED total link energy and delay.
    pub traffic: LinkStats,
    /// Electrical-to-optical launches.
    pub eo_events: u64,
    /// Optical-to-electrical launches.
    pub oe_events: u64,
    /// [I] UNCALIBRATED wire or WDM energy, pJ.
    pub transport_pj: f64,
    /// [I] UNCALIBRATED converter energy, pJ.
    pub conversion_pj: f64,
}

impl Bridge {
    fn oriented(mut self, dir: Dir, islands: &[IslandSpec]) -> (Self, BridgeKind) {
        if dir == Dir::Backward {
            std::mem::swap(&mut self.from, &mut self.to);
        }
        let kind = BridgeKind::between(islands[self.from.0].tech, islands[self.to.0].tech);
        (self, kind)
    }

    pub(crate) fn channel(
        self,
        islands: &[IslandSpec],
        tx: Transceiver,
    ) -> Result<Channel, GalsError> {
        let (_, kind) = self.oriented(Dir::Forward, islands);
        let electrical = kind == BridgeKind::Electrical;
        if self.depth == 0
            || self.flight_ps == 0
            || !valid_price(self.pj_per_word)
            || (!electrical && self.wavelength_lanes == 0)
        {
            return Err(GalsError::Invalid("bridge medium"));
        }
        let transit = |kind: BridgeKind| {
            let conversion = kind.conversion(tx);
            let flight_ps = self
                .flight_ps
                .checked_add(conversion.map_or(0, |c| c.latency_ps))
                .ok_or(GalsError::Invalid("bridge delay overflow"))?;
            let word_pj = self.pj_per_word + conversion.map_or(0.0, |c| c.pj_per_word);
            Ok::<_, GalsError>(Transit { flight_ps, word_pj })
        };
        let lanes = if electrical { 0 } else { self.wavelength_lanes };
        Ok(Channel::new(
            self.depth,
            lanes,
            transit(kind)?,
            transit(self.oriented(Dir::Backward, islands).1)?,
        ))
    }

    pub(crate) fn stats(
        self,
        dir: Dir,
        islands: &[IslandSpec],
        tx: Transceiver,
        traffic: LinkStats,
    ) -> BridgeStats {
        let (bridge, kind) = self.oriented(dir, islands);
        let words = traffic.words;
        BridgeStats {
            bridge,
            kind,
            traffic,
            eo_events: if kind == BridgeKind::ElectroOptical {
                words
            } else {
                0
            },
            oe_events: if kind == BridgeKind::OptoElectrical {
                words
            } else {
                0
            },
            transport_pj: words as f64 * self.pj_per_word,
            conversion_pj: words as f64 * kind.conversion(tx).map_or(0.0, |c| c.pj_per_word),
        }
    }
}
