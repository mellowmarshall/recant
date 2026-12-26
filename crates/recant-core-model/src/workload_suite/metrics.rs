//! Core-only comparisons on the two wire ends of #410 and #419.

use recant_energy::calibrate::Pair;

use crate::energy::{Gating, Hold, Ledger, Prices};
use crate::events::{Bits, Events};
use crate::front_measured::{FrontPrices, MeasuredLedger};
use crate::stop::Stops;
use crate::tank_stream::TankSummary;

/// All pairs are in wire order, even when the reciprocal decreases.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct CoreEnergy {
    /// Energy of this core including its front end, J.
    pub core_j: Pair,
    /// Core with data-bank hold, memory accesses and IMEM reads [I].
    /// The unclocked IMEM hold sensitivity is excluded.
    pub total_j: Pair,
    /// Core joules divided by Baseline A joules.
    pub ratio_vs_baseline_a: Option<Pair>,
    /// Baseline A joules divided by core joules.
    pub advantage_vs_baseline_a: Option<Pair>,
}

impl CoreEnergy {
    fn new(core_j: Pair, ledger: &Ledger, baseline: Option<f64>) -> Result<Self, String> {
        let cost = Self {
            core_j,
            total_j: [
                ledger.hold_mem,
                ledger.memory,
                ledger.rom_reads,
                ledger.imem_reads,
            ]
            .into_iter()
            .fold(core_j, |(a, b), (x, y)| (a + x, b + y)),
            ratio_vs_baseline_a: baseline.map(|b| (core_j.0 / b, core_j.1 / b)),
            advantage_vs_baseline_a: baseline.map(|b| (b / core_j.0, b / core_j.1)),
        };
        for (lo, hi) in [
            Some(core_j),
            Some(cost.total_j),
            cost.ratio_vs_baseline_a,
            cost.advantage_vs_baseline_a,
        ]
        .into_iter()
        .flatten()
        {
            if !lo.is_finite() || lo <= 0.0 || !hi.is_finite() || hi <= 0.0 {
                return Err("non-finite or non-positive energy or Baseline A comparison".into());
            }
        }
        Ok(cost)
    }
}

/// Idle charges are already part of the ledger's held core energy.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct WireEnd {
    /// Eligible intervals and the context-cycles they cover.
    pub parked: Stops,
    /// Ring loss during stopped cycles.
    pub stopped_j: f64,
    /// Restart and enable switches.
    pub restart_j: f64,
    /// Uncalibrated load at this end's actual parked-context count.
    pub tank: TankSummary,
}

impl WireEnd {
    /// Peak / mean data capacitance, a current proxy at fixed ramp slope [I].
    pub fn papr(&self) -> f64 {
        self.tank.peak_to_mean()
    }
}

/// The two core totals and their unmodified component ledgers.
/// Data and instruction memories stay outside both CMOS comparisons.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct EnergyPoint {
    /// Stage-2 clock in Hz.
    pub clock_hz: f64,
    /// Assumed recovery efficiency.
    pub eta: f64,
    /// The calibration gate of the stage-2 price set only.
    pub provenance: &'static str,
    /// Stage-equivalent front end (#410).
    pub restated: CoreEnergy,
    /// Front end using committed SPICE rows (#419).
    pub measured: CoreEnergy,
    /// Clocked read rings within #410 held bits. Add the #419 ring
    /// delta for the corresponding measured rings.
    pub restated_ring_j: Pair,
    /// The #419 lines and the complete #410 base ledger.
    pub ledger: MeasuredLedger,
    /// Low and high wire ends respectively.
    pub ends: [WireEnd; 2],
}

impl EnergyPoint {
    pub(super) fn price(
        events: &Events,
        bits: &Bits,
        (p, fp): &(Prices, FrontPrices),
        eta: f64,
        hold: Hold,
        baseline: Option<f64>,
        tanks: &[(u64, TankSummary)],
    ) -> Result<Self, String> {
        let ledger = MeasuredLedger::of(events, bits, (p, fp), eta, Gating::Clocked, hold)?;
        let end = |parked: Stops| {
            let &(_, tank) = tanks
                .iter()
                .find(|(n, s)| {
                    *n == parked.stops
                        && s.cycles == events.cycles
                        && *n * s.cycles == parked.cycles
                })
                .ok_or("parking intervals differ from the tank floor")?;
            Ok::<_, String>(WireEnd {
                parked,
                stopped_j: bits.context as f64 * parked.cycles as f64 * p.restart.stopped,
                restart_j: bits.context as f64 * parked.stops as f64 * p.restart.charge(),
                tank,
            })
        };
        let (lo, hi) = ledger.base.stopped.unwrap_or_default();
        let hold_price = p.hold_at(eta);
        let ring = |s: Stops, h: f64| {
            let held = events.cycles * bits.contexts - s.cycles;
            held as f64 * bits.front.read_bits as f64 * h
        };
        Ok(Self {
            restated_ring_j: (ring(lo.stops, hold_price.0), ring(hi.stops, hold_price.1)),
            clock_hz: p.hz,
            eta,
            provenance: if p.params.calibration.calibrated {
                recant_energy::CALIBRATED
            } else {
                "[I] UNCALIBRATED"
            },
            restated: CoreEnergy::new(ledger.base.core_restated(), &ledger.base, baseline)?,
            measured: CoreEnergy::new(ledger.core(), &ledger.base, baseline)?,
            ledger,
            ends: [end(lo.stops)?, end(hi.stops)?],
        })
    }
}
