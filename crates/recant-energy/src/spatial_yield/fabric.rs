use super::{
    mix,
    pvt::{Corner, Scales},
    workloads::{Channel, Workload},
};
use crate::dvfs::{
    STAGE2_ANCHOR_FREQ_HZ,
    model::{Stage2Anchor, load_stage2_anchor},
};
use crate::system_envelope::{DvfsTerms, SystemConfig};

/// Local execution technology.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Domain {
    /// Four-phase 2LAL.
    Lal2,
    /// Eight-phase S2LAL.
    S2Lal,
    /// S2LAL with eight travelling-wave oscillator taps.
    Rtwo,
    /// Passive optical mesh.
    Optical,
}

impl Domain {
    /// Stable report key.
    pub const fn key(self) -> &'static str {
        match self {
            Self::Lal2 => "2lal",
            Self::S2Lal => "s2lal",
            Self::Rtwo => "rtwo",
            Self::Optical => "optical",
        }
    }
}

/// Physical channel implementations in spatial MIR order.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Fabric {
    /// Parallel metal.
    SyncWire,
    /// Face-to-face bond with redistribution wiring.
    HybridBond,
    /// One electrical serial lane.
    SerDes,
    /// Eight wavelengths on one waveguide.
    OpticalWdm,
}

impl Fabric {
    /// First entry wins exact ties.
    pub const ALL: [Self; 4] = [
        Self::SyncWire,
        Self::HybridBond,
        Self::SerDes,
        Self::OpticalWdm,
    ];

    /// Stable MIR spelling.
    pub const fn key(self) -> &'static str {
        match self {
            Self::SyncWire => "wire",
            Self::HybridBond => "hybrid_bond",
            Self::SerDes => "serdes",
            Self::OpticalWdm => "wdm",
        }
    }

    /// Each endpoint in a different medium requires one E/O or O/E stage.
    pub fn conversions(self, src: Domain, dst: Domain) -> u8 {
        let optical = self == Self::OpticalWdm;
        let mismatch = |d| u8::from((d == Domain::Optical) != optical);
        mismatch(src) + mismatch(dst)
    }
}

/// [I] UNCALIBRATED reference prices. Launch costs precede laser losses.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Prices {
    /// Parallel wire energy per bit and millimetre.
    pub wire_pj_per_bit_mm: f64,
    /// Bond capacitance energy per bit.
    pub bump_pj_per_bit: f64,
    /// Serializer and deserializer combined, pJ/bit.
    pub serdes_pj_per_bit: f64,
    /// Energy per single E/O or O/E conversion per bit.
    pub conversion_pj_per_bit: f64,
    /// Single boundary latency in ps.
    pub conversion_ps: f64,
    /// WDM optical launch energy per bit.
    pub launch_pj_per_bit: f64,
    /// Mesh launch energy per compute step.
    pub mesh_pj_per_step: f64,
    /// Nominal laser wall-plug efficiency.
    pub wall_plug: f64,
}

impl Default for Prices {
    fn default() -> Self {
        let c = SystemConfig::default();
        Self {
            wire_pj_per_bit_mm: 0.010,
            bump_pj_per_bit: 0.005,
            serdes_pj_per_bit: c.serdes_pj_per_bit,
            conversion_pj_per_bit: c.eoe_pj_per_bit / 2.0,
            conversion_ps: 50.0,
            launch_pj_per_bit: c.wdm_launch_pj_per_bit,
            mesh_pj_per_step: c.mzi_launch_j_per_op * 1e12,
            wall_plug: c.eta_wpe,
        }
    }
}

impl Prices {
    /// Reject nonphysical costs even if a workload has no optical stages.
    pub fn validate(self) -> Result<(), String> {
        let costs = [
            self.wire_pj_per_bit_mm,
            self.bump_pj_per_bit,
            self.serdes_pj_per_bit,
            self.conversion_pj_per_bit,
            self.conversion_ps,
            self.launch_pj_per_bit,
            self.mesh_pj_per_step,
        ];
        if !costs.iter().all(|x| x.is_finite() && *x >= 0.0)
            || !(self.wall_plug > 0.0 && self.wall_plug <= 1.0)
        {
            return Err("invalid prices or laser efficiency".into());
        }
        Ok(())
    }
}

/// Active compute ledger per batch.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct ComputeCost {
    /// Switched, unrecovered clock and RTWO tap energy.
    pub dynamic_pj: f64,
    /// Active electronic leakage.
    pub leakage_pj: f64,
    /// Laser energy supplying optical compute.
    pub optical_pj: f64,
    /// Sum of active stage durations.
    pub delay_ps: f64,
}

impl ComputeCost {
    /// Total island energy.
    pub fn energy_pj(self) -> f64 {
        self.dynamic_pj + self.leakage_pj + self.optical_pj
    }
}

/// Link ledger for one complete traversal of one FIFO.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct LinkCost {
    /// Number of boundaries crossed by one word.
    pub conversions_per_word: u8,
    /// Electrical transport or laser launch after loss.
    pub transport_pj: f64,
    /// OpticalWdm ring tuning covers `flight_ps + serialization_ps` and excludes `conversion_ps`.
    pub heater_pj: f64,
    /// Both endpoints combined.
    pub conversion_pj: f64,
    /// Sum of all E/O and O/E delays.
    pub conversion_ps: f64,
    /// Propagation and fill time across all bursts.
    pub flight_ps: f64,
    /// Serial lane issue time across all words.
    pub serialization_ps: f64,
}

impl LinkCost {
    /// All transport, tuning and conversion energy.
    pub fn energy_pj(self) -> f64 {
        self.transport_pj + self.heater_pj + self.conversion_pj
    }

    /// All propagation, serialization and boundary delay.
    pub fn delay_ps(self) -> f64 {
        self.flight_ps + self.serialization_ps + self.conversion_ps
    }
}

/// Validated network and shared TT anchor, loaded once for the entire sweep.
pub struct Model<'a> {
    workload: &'a Workload,
    prices: Prices,
    anchor: Stage2Anchor,
    rails: f64,
    tap_pj: f64,
}

impl<'a> Model<'a> {
    /// Check inputs and load the existing stage-2 reference tables.
    pub fn new(workload: &'a Workload, prices: Prices) -> Result<Self, String> {
        workload.validate()?;
        prices.validate()?;
        let anchor = load_stage2_anchor().map_err(|e| e.to_string())?;
        let cfg = SystemConfig::default();
        Ok(Self {
            workload,
            prices,
            anchor,
            rails: DvfsTerms::from_anchor(&anchor, 298.15, cfg.tank_q).s2lal,
            tap_pj: 8.0 * cfg.rtwo_tap_j_per_cycle * 1e12,
        })
    }

    /// Active energy at the stage-2 clock. Ramp loss is x/(1+x) with x
    /// proportional to RC. Only the remaining fraction is recoverable.
    fn compute(&self, s: &Scales) -> ComputeCost {
        let mut cost = ComputeCost::default();
        let x = self.anchor.x_ref * s.rc;
        let per_step = self.anchor.d_ref_j * 1e12 * s.switched * (x + 1.0 - s.recovery) / (1.0 + x);
        for i in &self.workload.islands {
            let cycles = i.cycles as f64;
            let duration = cycles * 1e12 / STAGE2_ANCHOR_FREQ_HZ;
            cost.delay_ps += duration;
            if i.domain == Domain::Optical {
                cost.optical_pj += i.steps * self.prices.mesh_pj_per_step * s.laser;
            } else {
                let rails = if i.domain == Domain::Lal2 {
                    1.0
                } else {
                    self.rails
                };
                cost.dynamic_pj += rails * i.steps * per_step;
                cost.leakage_pj += rails * duration * self.anchor.p_leak_2lal_ref_w * s.leakage;
                if i.domain == Domain::Rtwo {
                    cost.dynamic_pj += self.tap_pj * cycles * s.switched;
                }
            }
        }
        cost
    }

    /// [I] UNCALIBRATED. Each capacity-sized burst pays flight once.
    /// Parallel metal has quadratic RC flight. Bond redistribution uses
    /// 60% of the wire capacitance. Only the off-die bump and serial
    /// interface inherit package parasitic drift. SerDes and WDM issue every 10 ps on
    /// one and eight lanes respectively. Each word pays boundary delay.
    fn price(&self, c: Channel, f: Fabric, s: &Scales) -> LinkCost {
        let p = self.prices;
        let words = f64::from(c.words);
        let bits = words * f64::from(c.word_bits);
        let bursts = f64::from(c.words.div_ceil(c.capacity));
        let l = c.length_mm;
        let wire = p.wire_pj_per_bit_mm * l;
        let rc = s.resistance * s.parasitic;
        let electrical = s.switched * s.parasitic;
        let (per_bit, flight, serial) = match f {
            Fabric::SyncWire => (wire * s.switched, 5.0 + 15.0 * l * l * s.resistance, 0.0),
            Fabric::HybridBond => (
                (p.bump_pj_per_bit * s.parasitic + 0.6 * wire) * s.switched,
                10.0 * rc + 5.0 * l * l * s.resistance,
                0.0,
            ),
            Fabric::SerDes => (
                (p.serdes_pj_per_bit + 0.1 * wire) * electrical,
                (200.0 + 6.0 * l) * rc,
                bits * 10.0,
            ),
            Fabric::OpticalWdm => (
                p.launch_pj_per_bit * s.laser,
                100.0 + 5.0 * l,
                words * f64::from(c.word_bits.div_ceil(8)) * 10.0,
            ),
        };
        let n = f.conversions(
            self.workload.islands[c.src].domain,
            self.workload.islands[c.dst].domain,
        );
        let flight_ps = bursts * flight;
        let heater_pj = if f == Fabric::OpticalWdm {
            s.heater_mw * (flight_ps + serial) * 1e-3
        } else {
            0.0
        };
        LinkCost {
            conversions_per_word: n,
            transport_pj: bits * per_bit,
            heater_pj,
            conversion_pj: bits * f64::from(n) * p.conversion_pj_per_bit * s.switched,
            conversion_ps: words * f64::from(n) * p.conversion_ps * s.rc,
            flight_ps,
            serialization_ps: serial,
        }
    }

    /// Replay one channel independently.
    pub fn link(&self, index: usize, f: Fabric, p: Corner) -> Result<LinkCost, String> {
        p.validate()?;
        let c = self.workload.channels.get(index).ok_or("unknown channel")?;
        let cost = self.price(*c, f, &Scales::new(p, self.prices.wall_plug));
        check(cost.energy_pj(), cost.delay_ps())?;
        Ok(cost)
    }

    /// Evaluate all four homogeneous routes and both exact per-link optima.
    pub fn evaluate(&self, p: Corner) -> Result<mix::Evaluation, String> {
        p.validate()?;
        let s = Scales::new(p, self.prices.wall_plug);
        let compute = self.compute(&s);
        let mut links = Vec::with_capacity(self.workload.channels.len());
        for &c in &self.workload.channels {
            let costs = Fabric::ALL.map(|f| self.price(c, f, &s));
            for cost in &costs {
                check(cost.energy_pj(), cost.delay_ps())?;
            }
            links.push(costs);
        }
        mix::optimize(compute, &links)
    }
}

fn check(energy: f64, delay: f64) -> Result<(), String> {
    if energy.is_finite() && delay.is_finite() {
        Ok(())
    } else {
        Err("link energy or delay overflow".into())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::spatial_yield::canonical_workloads;

    #[test]
    fn optical_pair_still_pays_both_boundaries_at_zero_distance() {
        let mut w = canonical_workloads().unwrap().pop().unwrap();
        w.channels[0].length_mm = 0.0;
        let p = Corner::default();
        let m = Model::new(&w, Prices::default()).unwrap();
        let direct = m.link(0, Fabric::OpticalWdm, p).unwrap();
        assert_eq!(direct.conversions_per_word, 0);
        assert_eq!((direct.conversion_pj, direct.conversion_ps), (0.0, 0.0));
        for f in [Fabric::SyncWire, Fabric::HybridBond, Fabric::SerDes] {
            let cost = m.link(0, f, p).unwrap();
            assert_eq!(cost.conversions_per_word, 2);
            assert!(cost.conversion_ps > 0.0 && cost.conversion_pj > direct.energy_pj());
            assert!(cost.energy_pj() > direct.energy_pj());
        }
    }
}
