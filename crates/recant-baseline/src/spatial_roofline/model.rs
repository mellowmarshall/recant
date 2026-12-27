use super::pareto::{Comparison, Sensitivity};
use super::{RooflineError, Workload, positive};
use crate::codesign::LAL2_AREA_MM2;
use crate::spatial_crossover::{self as spatial, Anchor};
use crate::system_envelope::{DvfsTerms, SystemConfig};
use recant_spice::tank_schema::PHASES;
use std::f64::consts::PI;

pub(super) const WORD_BITS: f64 = 32.0;
pub(super) const SRAM_MM2_PER_BIT: f64 = 1e-7;

#[doc = "Uniform shared bus. Lane rates and FIFO dimensions are [I] UNCALIBRATED."]
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Fabric {
    #[doc = "Parallel on-die metal."]
    Wire,
    #[doc = "Parallel vertical interconnect."]
    HybridBond,
    #[doc = "Electrical serializer and deserializer."]
    SerDes,
    #[doc = "Eight optical carriers with electrical endpoints."]
    Wdm,
}

impl Fabric {
    #[doc = "Canonical report and tie order."]
    pub const ALL: [Self; 4] = [Self::Wire, Self::HybridBond, Self::SerDes, Self::Wdm];

    #[doc = "Edition 2028 identifier."]
    pub fn key(self) -> &'static str {
        match self {
            Self::Wire => "wire",
            Self::HybridBond => "hybrid_bond",
            Self::SerDes => "serdes",
            Self::Wdm => "wdm",
        }
    }

    #[doc = "Payload lanes and Gb/s per lane. Serial lanes issue one bit per 10 ps."]
    pub fn lanes(self) -> (u32, f64) {
        match self {
            Self::Wire => (32, 1.0),
            Self::HybridBond => (32, 10.0),
            Self::SerDes => (1, 100.0),
            Self::Wdm => (8, 100.0),
        }
    }

    fn price(self, route: spatial::Config, sys: SystemConfig) -> f64 {
        match self {
            Self::Wire => spatial::Fabric::Wire.pj_per_bit(route),
            Self::HybridBond => spatial::Fabric::HybridBond.pj_per_bit(route),
            Self::SerDes => sys.serdes_pj_per_bit,
            Self::Wdm => spatial::Fabric::Wdm.pj_per_bit(route),
        }
    }
}

#[doc = "Budgets for a complete spatial design at 298.15 K and 0.70 V."]
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Config {
    #[doc = "Maximum total steady-state power in W."]
    pub tdp_watts: f64,
    #[doc = "Available silicon including island logic and FIFO SRAM in mm²."]
    pub area_budget_mm2: f64,
    #[doc = "Route length in mm for distance-dependent link prices."]
    pub distance_mm: f64,
    #[doc = "Unloaded resonator quality factor."]
    pub tank_q: f64,
}

impl Default for Config {
    fn default() -> Self {
        let route = spatial::Config::default();
        Self {
            tdp_watts: 0.05,
            area_budget_mm2: 0.051,
            distance_mm: route.distance_mm,
            tank_q: route.tank_q,
        }
    }
}

#[doc = "Active throughput constraint. Compute wins ties, then area, then link."]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Bottleneck {
    #[doc = "Requested island clocks."]
    Compute,
    #[doc = "Shared payload bandwidth."]
    LinkBandwidth,
    #[doc = "Only a subset of islands and their burst buffers fit."]
    FifoArea,
    #[doc = "Power left after static dissipation."]
    ThermalTdp,
}

#[doc = "Four throughput ceilings and their continuous intersections."]
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Ceilings {
    #[doc = "All requested islands at requested clock, Gops/s."]
    pub compute_gops: f64,
    #[doc = "Aggregate payload capacity times operational intensity, Gops/s."]
    pub link_gops: f64,
    #[doc = "Maximum complete island and FIFO pairs at requested clock, Gops/s."]
    pub fifo_gops: f64,
    #[doc = "All resident islands at the thermal clock, Gops/s."]
    pub thermal_gops: f64,
    #[doc = "Compute versus bandwidth intersection in operations per word."]
    pub ridge_oi: f64,
    #[doc = "Maximum power-feasible clock for the resident islands, Hz."]
    pub thermal_hz: f64,
    #[doc = "Intersection of the requested compute and thermal ceilings, Hz."]
    pub thermal_compute_hz: f64,
}

#[doc = "One [I] UNCALIBRATED operating point. Frequency scales down on stalls."]
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Point {
    #[doc = "Transport selection."]
    pub fabric: Fabric,
    #[doc = "Requested clock in Hz."]
    pub frequency_hz: f64,
    #[doc = "Delivered clock in Hz."]
    pub sustained_hz: f64,
    #[doc = "Operations per transferred word."]
    pub oi: f64,
    #[doc = "Payload capacity in Gb/s."]
    pub bandwidth_gbps: f64,
    #[doc = "Allocated FIFO slots per resident island."]
    pub fifo_words: u32,
    #[doc = "Islands after area constraints."]
    pub resident_islands: u32,
    #[doc = "Actual occupied silicon in mm²."]
    pub area_mm2: f64,
    #[doc = "Throughput bounds."]
    pub ceilings: Ceilings,
    #[doc = "Limiting resource."]
    pub bottleneck: Bottleneck,
    #[doc = "Sustained throughput in Gops/s."]
    pub throughput_gops: f64,
    #[doc = "Static power in W."]
    pub leakage_w: f64,
    #[doc = "Total steady-state power in W."]
    pub power_w: f64,
    #[doc = "Ramp and clock distribution cost per operation in pJ."]
    pub compute_pj: f64,
    #[doc = "Dual-rail transport cost per operation in pJ."]
    pub link_pj: f64,
    #[doc = "Total J per operation, including leakage."]
    pub energy_j: f64,
    #[doc = "Energy times inverse sustained operation rate in J·s."]
    pub edp_js: f64,
    #[doc = "Baseline A and B comparisons, in order."]
    pub cmos: [Comparison; 2],
    #[doc = "Local dimensionless log derivatives."]
    pub sensitivity: Sensitivity,
}

pub(super) struct Curve {
    fabric: Fabric,
    oi: f64,
    bandwidth_gbps: f64,
    fifo_words: u32,
    resident: u32,
    area_mm2: f64,
    requested_ipc: f64,
    area_ipc: f64,
    pub ipc: f64,
    pub slope: f64,
    pub fixed_j: f64,
    pub link_j: f64,
    pub leakage_w: f64,
    pub thermal_hz: f64,
    pub link_hz: f64,
    anchors: [Anchor; 2],
}

impl Curve {
    #[doc = "An island reserves one burst plus one ns of credit-return traffic.
    At K resident operations/cycle, P(f) = leakage + K f (a f + b + link).
    The positive thermal root uses the conjugate to avoid cancellation."]
    pub fn new(
        w: &Workload,
        fabric: Fabric,
        cfg: Config,
        anchors: [Anchor; 2],
    ) -> Result<Self, RooflineError> {
        let oi = w.intensity()?;
        positive(cfg.tdp_watts, "TDP")?;
        positive(cfg.area_budget_mm2, "area budget")?;
        positive(cfg.distance_mm, "distance")?;
        positive(cfg.tank_q, "tank Q")?;
        let route = spatial::Config {
            tank_q: cfg.tank_q,
            distance_mm: cfg.distance_mm,
            ..spatial::Config::default()
        };
        let sys = SystemConfig::default();
        let terms = DvfsTerms::at(298.15, route.tank_q).map_err(RooflineError::Source)?;
        let (lanes, rate) = fabric.lanes();
        let bandwidth_gbps = f64::from(lanes) * rate;
        let words_per_ns = bandwidth_gbps / WORD_BITS;
        let fifo_words = w
            .burst_words
            .checked_add(words_per_ns.ceil() as u32)
            .ok_or(RooflineError::Limit("FIFO words"))?;
        let bits = f64::from(fifo_words) * WORD_BITS;
        let pair_area = LAL2_AREA_MM2 + bits * SRAM_MM2_PER_BIT;
        let mut fit = (cfg.area_budget_mm2 / pair_area).floor();
        if fit * pair_area > cfg.area_budget_mm2 {
            fit -= 1.0;
        } else if (fit + 1.0) * pair_area <= cfg.area_budget_mm2 {
            fit += 1.0;
        }
        if fit < 1.0 {
            return Err(RooflineError::AreaExhausted);
        }
        let resident = w.islands.min(fit as u32);
        let n = f64::from(resident);
        let ipc = positive(n * w.ipc, "resident IPC")?;
        let leakage_w = positive(
            n * (terms.leak_w * terms.leak_scale + bits * sys.parked_w_per_bit),
            "leakage",
        )?;
        if cfg.tdp_watts <= leakage_w {
            return Err(RooflineError::PowerExhausted);
        }
        let slope = positive(
            terms.d_j * (PI.powi(2) / 8.0 * terms.k + terms.loss_slope),
            "ramp slope",
        )?;
        let clock_j = PHASES as f64 * sys.rtwo_tap_j_per_cycle + bits * sys.hold_j_per_bit_cycle;
        let fixed_j = positive(
            terms.d_j * terms.loss_zero + clock_j / w.ipc,
            "clock energy",
        )?;
        let link_j = positive(
            2.0 * WORD_BITS * fabric.price(route, sys) * 1e-12 / oi,
            "link energy",
        )?;
        let headroom = positive((cfg.tdp_watts - leakage_w) / ipc, "power headroom")?;
        let b = fixed_j + link_j;
        let thermal_hz = positive(
            headroom / (0.5 * b + (0.5 * b).hypot(slope.sqrt() * headroom.sqrt())),
            "thermal clock",
        )?;
        Ok(Self {
            fabric,
            oi,
            bandwidth_gbps,
            fifo_words,
            resident,
            area_mm2: positive(n * pair_area, "occupied area")?,
            requested_ipc: positive(f64::from(w.islands) * w.ipc, "requested IPC")?,
            area_ipc: positive(fit * w.ipc, "area IPC")?,
            ipc,
            slope,
            fixed_j,
            link_j,
            leakage_w,
            thermal_hz,
            link_hz: positive(oi * words_per_ns * 1e9 / ipc, "link clock")?,
            anchors,
        })
    }

    pub fn point(&self, frequency_hz: f64) -> Result<Point, RooflineError> {
        let hz = positive(frequency_hz, "frequency Hz")?;
        let compute_gops = positive(self.requested_ipc * hz / 1e9, "compute ceiling")?;
        let thermal_gops = positive(self.ipc * self.thermal_hz / 1e9, "thermal ceiling")?;
        let ceilings = Ceilings {
            compute_gops,
            link_gops: positive(self.oi * (self.bandwidth_gbps / WORD_BITS), "link ceiling")?,
            fifo_gops: positive(self.area_ipc * hz / 1e9, "FIFO ceiling")?,
            thermal_gops,
            ridge_oi: positive(compute_gops / (self.bandwidth_gbps / WORD_BITS), "OI ridge")?,
            thermal_hz: self.thermal_hz,
            thermal_compute_hz: positive(
                self.thermal_hz * self.ipc / self.requested_ipc,
                "thermal ridge",
            )?,
        };
        let sustained_hz = hz.min(self.link_hz).min(self.thermal_hz);
        let bottleneck = if sustained_hz == hz {
            if self.requested_ipc <= self.area_ipc {
                Bottleneck::Compute
            } else {
                Bottleneck::FifoArea
            }
        } else if sustained_hz == self.link_hz {
            Bottleneck::LinkBandwidth
        } else {
            Bottleneck::ThermalTdp
        };
        let rate = positive(self.ipc * sustained_hz, "operation rate")?;
        let compute_j = self.slope * sustained_hz + self.fixed_j;
        let energy_j = positive(compute_j + self.link_j + self.leakage_w / rate, "energy")?;
        let edp_js = positive(energy_j / rate, "EDP")?;
        let compare = |a| self.compare(a, energy_j, edp_js);
        Ok(Point {
            fabric: self.fabric,
            frequency_hz,
            sustained_hz,
            oi: self.oi,
            bandwidth_gbps: self.bandwidth_gbps,
            fifo_words: self.fifo_words,
            resident_islands: self.resident,
            area_mm2: self.area_mm2,
            ceilings,
            bottleneck,
            throughput_gops: positive(rate / 1e9, "throughput")?,
            leakage_w: self.leakage_w,
            power_w: positive(energy_j * rate, "power")?,
            compute_pj: positive(compute_j * 1e12, "compute pJ")?,
            link_pj: positive(self.link_j * 1e12, "link pJ")?,
            energy_j,
            edp_js,
            cmos: [compare(self.anchors[0])?, compare(self.anchors[1])?],
            sensitivity: self.sensitivity(sustained_hz, energy_j, bottleneck)?,
        })
    }
}
