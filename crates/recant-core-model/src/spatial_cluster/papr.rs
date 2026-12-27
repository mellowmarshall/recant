use recant_energy::calibrate::Pair;
use recant_spice::tank_schema::PHASES;

use super::{ArchDomain, BridgeLinkKind, BridgeSpec, Execution, SpatialError};
use crate::energy::{Hold, Prices, Tables};
use crate::front_measured::FrontPrices;
use crate::tank::{core_bits, cycle_op_stages, reference_prices, stage_data, whole_stages};
use crate::tank_stream::TankPeak;
use crate::workload_suite::EnergyPoint;

/// Eight samples per clock cycle. Capacitance is a current proxy at fixed
/// ramp slope. The dummy ballast and its switches are outside this envelope.
#[derive(Clone, Debug, PartialEq)]
pub struct Envelope {
    /// Whole carrying stages per tick, including the held-bit floor.
    pub stages: Vec<u64>,
    /// Maximum data load in farads.
    pub peak_f: f64,
    /// Mean data load over the full wall-clock interval in farads.
    pub mean_f: f64,
    /// Peak over arithmetic mean. A flat or empty trace has ratio one.
    pub papr: f64,
}

impl Envelope {
    fn of(stages: Vec<u64>, c: f64) -> Self {
        let peak = stages.iter().copied().max().unwrap_or_default() as f64;
        let sum = stages.iter().map(|&x| u128::from(x)).sum::<u128>();
        let mean = sum as f64 / stages.len().max(1) as f64;
        Self {
            stages,
            peak_f: peak * c,
            mean_f: mean * c,
            papr: if mean == 0.0 { 1.0 } else { peak / mean },
        }
    }
}

/// [I] UNCALIBRATED superposition of the same pipeline activity twice.
#[derive(Clone, Debug, PartialEq)]
pub struct PhaseComparison {
    /// Every phase offset forced to zero.
    pub synchronous: Envelope,
    /// Offsets as declared by each island.
    pub staggered: Envelope,
    /// Signed peak reduction relative to synchronous operation.
    pub reduction_pct: f64,
    /// Constant carrying stages on each tick.
    pub hold_stages: u64,
}

/// [I] UNCALIBRATED integer accounting for actual launches.
/// The L13 link assumptions are in fJ/bit. SerDes includes two electrical
/// transceivers. Each mismatch between the link and an endpoint adds a
/// separate 100 fJ/bit conversion in the physical direction of travel.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct BridgeEnergy {
    /// Bridge identifier.
    pub id: u32,
    /// Number of words sent.
    pub words: usize,
    /// Transmission and any electrical transceivers, fJ.
    pub transport_fj: u128,
    /// Electrical-to-optical conversions, fJ.
    pub eo_fj: u128,
    /// Optical-to-electrical conversions, fJ.
    pub oe_fj: u128,
}

impl BridgeEnergy {
    /// Charge each physical bit exactly once for transport, plus its boundaries.
    pub fn of(b: &BridgeSpec, from: ArchDomain, to: ArchDomain, words: usize) -> Self {
        use BridgeLinkKind::*;
        let bits = u128::from(b.word_bits) * words as u128;
        let optical = b.link == OpticalWdm;
        let src = from == ArchDomain::Optical;
        let dst = to == ArchDomain::Optical;
        let rate = match b.link {
            SyncWire => 10,
            HybridBond => 5,
            SerDes => 125 + 2 * 250,
            OpticalWdm => 25,
        };
        Self {
            id: b.id,
            words,
            transport_fj: bits * rate,
            eo_fj: bits * 100 * u128::from((!src && optical) || (!optical && dst)),
            oe_fj: bits * 100 * u128::from((src && !optical) || (optical && !dst)),
        }
    }

    /// Complete bridge charge, fJ.
    pub fn total_fj(&self) -> u128 {
        self.transport_fj + self.eo_fj + self.oe_fj
    }
}

/// A single traversal at the first committed 10 MHz recovery point.
/// The two values in each pair use median and p90 wire, respectively.
#[derive(Clone, Debug, PartialEq)]
pub struct ClusterEnergy {
    /// Stage-2 input breakdown per island in declaration order.
    pub islands: Vec<EnergyPoint>,
    /// [I] UNCALIBRATED bridge rows in declaration order.
    pub bridges: Vec<BridgeEnergy>,
    /// Sum of measured-front core, data hold, EXCH and IMEM read costs.
    pub compute_j: Pair,
    /// [I] UNCALIBRATED interconnect energy, including endpoint conversions.
    pub interconnect_fj: u128,
    /// [I] UNCALIBRATED cluster energy in joules.
    pub total_j: Pair,
}

impl Execution<'_> {
    /// Shift the continuous tick train, carrying late phases into the next
    /// cycle. The window is periodic over the complete trace so the mean
    /// includes exactly the same pulses in either alignment.
    pub fn phases(&self) -> Result<PhaseComparison, SpatialError> {
        let c = stage_data()?.c;
        let ticks = self.islands[0].samples().len() * PHASES;
        let hold_stages = self.islands.iter().map(|x| core_bits(&x.core).core()).sum();
        let mut sync = vec![hold_stages; ticks];
        let mut shifted = sync.clone();
        for (island, spec) in self.islands.iter().zip(&self.topology.islands) {
            let offset = spec.phase_offset_ticks as usize;
            for (tick, load) in island
                .samples()
                .iter()
                .flat_map(cycle_op_stages)
                .enumerate()
            {
                let count = whole_stages(load) as u64;
                sync[tick] += count;
                shifted[(tick + offset) % ticks] += count;
            }
        }
        let synchronous = Envelope::of(sync, c);
        let staggered = Envelope::of(shifted, c);
        let reduction_pct = if synchronous.peak_f == 0.0 {
            0.0
        } else {
            100.0 * (synchronous.peak_f - staggered.peak_f) / synchronous.peak_f
        };
        Ok(PhaseComparison {
            synchronous,
            staggered,
            reduction_pct,
            hold_stages,
        })
    }

    pub(crate) fn energy_prices() -> Result<&'static (Prices, FrontPrices), SpatialError> {
        static INPUTS: recant_meter::Once<Result<(Prices, FrontPrices), SpatialError>> =
            recant_meter::Once::new();
        INPUTS
            .get_or_init(|| {
                let p = reference_prices()?;
                if p.hz != 10e6
                    || !p.params.calibration.calibrated
                    || !p.params.calibration.gate_closed
                {
                    return Err(SpatialError::Model(
                        "expected calibrated 10 MHz stage-2 inputs".into(),
                    ));
                }
                Ok((p.clone(), FrontPrices::at(&Tables::committed()?, p)?))
            })
            .as_ref()
            .map_err(Clone::clone)
    }

    /// Price the same samples as the workload suite, with every context held.
    pub fn energy(&self) -> Result<ClusterEnergy, SpatialError> {
        let prices = Self::energy_prices()?;
        let mut compute_j = (0.0, 0.0);
        let mut islands = Vec::new();
        for island in &self.islands {
            let bits = core_bits(&island.core);
            let mut peak = TankPeak::new(bits.core())?;
            for snap in island.samples() {
                peak.push(snap);
            }
            let mut stream = peak.stream();
            for snap in island.samples() {
                stream.push(snap);
            }
            let point = EnergyPoint::price(
                island.events(),
                &bits,
                prices,
                prices.0.etas()[0],
                Hold::All,
                None,
                &[(0, stream.finish()?)],
            )?;
            compute_j.0 += point.measured.total_j.0;
            compute_j.1 += point.measured.total_j.1;
            islands.push(point);
        }
        let domains: std::collections::BTreeMap<_, _> = self
            .topology
            .islands
            .iter()
            .map(|i| (i.id, i.arch_domain))
            .collect();
        let bridges: Vec<_> = self
            .topology
            .bridges
            .iter()
            .map(|b| {
                let (src, dst) = if self.back {
                    (b.dst, b.src)
                } else {
                    (b.src, b.dst)
                };
                BridgeEnergy::of(
                    b,
                    domains[&src],
                    domains[&dst],
                    self.bridges[&b.id].launches.len(),
                )
            })
            .collect();
        let interconnect_fj = bridges.iter().map(BridgeEnergy::total_fj).sum();
        let links = interconnect_fj as f64 * 1e-15;
        Ok(ClusterEnergy {
            islands,
            bridges,
            compute_j,
            interconnect_fj,
            total_j: (compute_j.0 + links, compute_j.1 + links),
        })
    }
}
