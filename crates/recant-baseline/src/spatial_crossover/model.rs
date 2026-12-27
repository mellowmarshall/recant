use super::{Workload, positive};
use crate::codesign::CodesignConfig;
use crate::energy::E_FF_CLK;
use crate::system_envelope::{DvfsTerms, SystemConfig};
use recant_spice::tank_schema::{ADDER_SE, PHASES};
use std::f64::consts::PI;
use std::str::FromStr;

/// Uniform medium for all inter-island channels in a comparison.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Fabric {
    /// Synchronous on-die metal.
    Wire,
    /// Two package crossings and redistribution metal.
    Interposer,
    /// Vertical copper bond with local redistribution.
    HybridBond,
    /// Wavelength multiplexing with electrical endpoints.
    Wdm,
}

impl Fabric {
    /// Stable table order.
    pub const ALL: [Self; 4] = [Self::Wire, Self::Interposer, Self::HybridBond, Self::Wdm];

    /// Canonical medium key.
    pub fn key(self) -> &'static str {
        match self {
            Self::Wire => "wire",
            Self::Interposer => "interposer_2_5d",
            Self::HybridBond => "hybrid_bond_3d",
            Self::Wdm => "wdm",
        }
    }

    pub(crate) fn pj_per_bit(self, c: Config) -> f64 {
        self.price(c).pj_per_bit(c.distance_mm)
    }

    pub(super) fn price(self, c: Config) -> Link {
        let wire = c.wire_pj_per_bit_mm;
        let bump = c.bump_pj_per_bit;
        match self {
            Self::Wire => Link::Metal(0.0, wire),
            Self::Interposer => Link::Metal(2.0 * bump, 2.0 * wire),
            Self::HybridBond => Link::Metal(bump, 0.6 * wire),
            Self::Wdm => Link::Optical(c.eoe_pj_per_bit, c.launch_pj_per_bit / c.wall_plug),
        }
    }
}

impl FromStr for Fabric {
    type Err = String;

    fn from_str(key: &str) -> Result<Self, Self::Err> {
        Self::ALL
            .into_iter()
            .find(|f| f.key() == key)
            .ok_or_else(|| format!("unknown fabric {key}"))
    }
}

/// WDM waveguide loss of 2 dB/cm, in decades of power per mm.
const DECADES_PER_MM: f64 = 2.0 / 100.0;

pub(super) enum Link {
    Metal(f64, f64),
    Optical(f64, f64),
}

impl Link {
    fn pj_per_bit(&self, mm: f64) -> f64 {
        match *self {
            Self::Metal(fixed, wire) => fixed + wire * mm,
            Self::Optical(eoe, launch) => eoe + launch * 10_f64.powf(DECADES_PER_MM * mm),
        }
    }

    pub(super) fn distance(&self, budget: f64) -> Result<Option<f64>, String> {
        let mm = match *self {
            Self::Metal(fixed, wire) if budget > fixed => (budget - fixed) / wire,
            Self::Optical(eoe, launch) if budget > eoe + launch => {
                ((budget - eoe) / launch).log10() / DECADES_PER_MM
            }
            _ => return Ok(None),
        };
        positive(mm, "breakeven distance").map(Some)
    }
}

/// Scenario at ASAP7 TT, 0.70 V and 25 degrees Celsius. All prices are [I].
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Config {
    /// Power-clock rate in MHz.
    pub frequency_mhz: f64,
    /// Length of each FIFO route in mm.
    pub distance_mm: f64,
    /// Resonant tank quality factor.
    pub tank_q: f64,
    /// One on-die metal bit-mm in pJ.
    pub wire_pj_per_bit_mm: f64,
    /// One vertical crossing per bit in pJ.
    pub bump_pj_per_bit: f64,
    /// WDM electrical conversion cost for both endpoints in pJ/bit.
    pub eoe_pj_per_bit: f64,
    /// Optical launch energy before propagation and wall-plug losses.
    pub launch_pj_per_bit: f64,
    /// Fraction of wall power delivered as light.
    pub wall_plug: f64,
}

impl Default for Config {
    fn default() -> Self {
        let cfg = SystemConfig::default();
        let electronic = CodesignConfig::default_analytical();
        Self {
            frequency_mhz: electronic.lal2_clock_hz / 1e6,
            distance_mm: 2.0,
            tank_q: electronic.lal2_tank_q,
            wire_pj_per_bit_mm: 0.010,
            bump_pj_per_bit: 0.005,
            eoe_pj_per_bit: cfg.eoe_pj_per_bit,
            launch_pj_per_bit: cfg.wdm_launch_pj_per_bit,
            wall_plug: cfg.eta_wpe,
        }
    }
}

impl Config {
    /// Validate even the prices of media outside the selected row.
    pub fn validate(&self) -> Result<(), String> {
        positive(self.frequency_mhz, "frequency")?;
        positive(self.distance_mm, "distance")?;
        positive(self.tank_q, "tank Q")?;
        positive(self.wire_pj_per_bit_mm, "wire energy")?;
        positive(self.bump_pj_per_bit, "bump energy")?;
        positive(self.eoe_pj_per_bit, "conversion energy")?;
        positive(self.launch_pj_per_bit, "launch energy")?;
        positive(self.wall_plug, "wall-plug efficiency")?;
        if self.wall_plug > 1.0 {
            return Err("wall-plug efficiency exceeds one".into());
        }
        Ok(())
    }
}

/// Whole-batch accounting. The CMOS core price already includes its local
/// clocks and leakage. Its additional clock and leakage terms cover FIFOs.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Energy {
    /// Active core or adiabatic ramp plus irreversible commits.
    pub compute_pj: f64,
    /// Transport including any converters.
    pub link_pj: f64,
    /// Clock distribution, FIFO clocks and resonant sustainer.
    pub clock_pj: f64,
    /// Leakage over the entire makespan.
    pub leakage_pj: f64,
    /// Sum in pJ.
    pub total_pj: f64,
    /// Batch latency in ns.
    pub latency_ns: f64,
}

impl Energy {
    fn new(
        compute: f64,
        link: f64,
        clock: f64,
        leakage: f64,
        latency: f64,
    ) -> Result<Self, String> {
        Ok(Self {
            compute_pj: positive(compute, "compute energy")?,
            link_pj: positive(link, "link energy")?,
            clock_pj: positive(clock, "clock energy")?,
            leakage_pj: positive(leakage, "leakage energy")?,
            total_pj: positive(compute + link + clock + leakage, "total energy")?,
            latency_ns: positive(latency, "latency")?,
        })
    }
}

/// Equal-result comparison at one power clock and route length [I].
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Point {
    /// CMOS ledger.
    pub cmos: Energy,
    /// Multi-island ledger.
    pub adiabatic: Energy,
    /// CMOS energy divided by adiabatic energy.
    pub energy_ratio: f64,
    /// CMOS energy-delay product divided by adiabatic energy-delay product.
    pub edp_ratio: f64,
}

pub(super) struct Model {
    pub link: Link,
    pub bits: f64,
    pub cmos_compute: f64,
    pub cmos_clock: f64,
    pub cmos_leakage: f64,
    pub cmos_ns: f64,
    pub commits: f64,
    pub ramp_per_mhz: f64,
    pub clock_fixed: f64,
    pub clock_per_mhz: f64,
    pub leak_pj_mhz: f64,
    cycles: f64,
}

impl Model {
    /// The TT stage-2 anchor supplies CV² per adder equivalent and k in
    /// seconds. Interpret k times clock frequency as RC/T_ramp. One ramp
    /// spans one power-clock phase. The tank sustainer adds fixed loss
    /// and path resistance loss proportional to frequency.
    pub fn new(w: &Workload, fabric: Fabric, cfg: Config) -> Result<Self, String> {
        w.validate()?;
        cfg.validate()?;
        let sys = SystemConfig::default();
        let t = DvfsTerms::at(298.15, cfg.tank_q)?;
        let bits = w.payload_bits();
        let storage: f64 = w
            .channels
            .iter()
            .map(|c| c.capacity as f64 * c.word_bits as f64)
            .sum();
        let cores = w.islands.len() as f64;
        let cycles = w.makespan_cycles as f64;
        let instructions: f64 = w.islands.iter().map(|i| i.instructions as f64).sum();
        let stages: f64 = w.islands.iter().map(|i| i.stages as f64).sum();
        let commits: f64 = w.islands.iter().map(|i| i.commits as f64).sum();
        let cmos_ns = w.issue_slots as f64 * w.anchor.cpi * 1e3 / w.anchor.clock_mhz;
        let fifo_w = storage * sys.parked_w_per_bit;
        let swing_pj = t.d_j * 1e12 * stages / ADDER_SE as f64;
        let phases = PHASES as f64;
        let rc_s = t.k / phases;
        let ramp_s_at_one_mhz = 1e-6 / phases;
        let ramp_per_mhz = swing_pj * (PI.powi(2) / 8.0) * (rc_s / ramp_s_at_one_mhz);
        let taps = phases * cores * sys.rtwo_tap_j_per_cycle;
        Ok(Self {
            link: fabric.price(cfg),
            bits,
            cmos_compute: instructions * w.anchor.pj_per_instruction,
            cmos_clock: bits * E_FF_CLK * 1e12,
            cmos_leakage: fifo_w * cmos_ns * 1e3,
            cmos_ns,
            commits: commits * w.anchor.pj_per_instruction,
            ramp_per_mhz,
            clock_fixed: swing_pj * t.loss_zero
                + cycles * (taps + storage * sys.hold_j_per_bit_cycle) * 1e12,
            clock_per_mhz: swing_pj * t.loss_slope * 1e6,
            leak_pj_mhz: (cores * t.leak_w * t.leak_scale + fifo_w) * cycles * 1e6,
            cycles,
        })
    }

    pub fn point(&self, mhz: f64, mm: f64) -> Result<Point, String> {
        let link = self.bits * self.link.pj_per_bit(mm);
        let cmos = Energy::new(
            self.cmos_compute,
            link,
            self.cmos_clock,
            self.cmos_leakage,
            self.cmos_ns,
        )?;
        let adiabatic = Energy::new(
            self.commits + self.ramp_per_mhz * mhz,
            2.0 * link,
            self.clock_fixed + self.clock_per_mhz * mhz,
            self.leak_pj_mhz / mhz,
            self.cycles * 1e3 / mhz,
        )?;
        let energy_ratio = positive(cmos.total_pj / adiabatic.total_pj, "energy ratio")?;
        Ok(Point {
            cmos,
            adiabatic,
            energy_ratio,
            edp_ratio: positive(
                energy_ratio * (cmos.latency_ns / adiabatic.latency_ns),
                "EDP ratio",
            )?,
        })
    }
}

/// Price one route choice and clock without running the solver.
pub fn evaluate(w: &Workload, fabric: Fabric, cfg: Config) -> Result<Point, String> {
    Model::new(w, fabric, cfg)?.point(cfg.frequency_mhz, cfg.distance_mm)
}
