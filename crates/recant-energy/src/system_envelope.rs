#![doc = "Full-system energy per logical operation at fixed TT 0.70 V. Each crate supplies
its stage-2 DVFS coefficients. All compositional costs are analytical projections."]

#[path = "system_envelope/breakeven.rs"]
mod breakeven;
#[path = "system_envelope/model.rs"]
mod model;
#[path = "system_envelope/render.rs"]
mod render;

pub use breakeven::{FrequencyEnvelope, FrequencyWindow, Thresholds, TrafficLimit};
pub use model::{SystemEnvelope, SystemPoint};
pub use render::{json_number, json_string, markdown_cell};

/// Stable architecture order, also used to resolve ties.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum SystemArchKind {
    /// One four-phase 2LAL island.
    Monolithic2Lal4Phase,
    /// Eight-phase S2LAL with idle barrel contexts.
    BarrelS2Lal8PhaseParked,
    /// Eight RTWO taps per GALS island and electrical inter-island SerDes.
    MultiIslandRtwoSerDes,
    /// 2LAL with a passive Clements mesh and a Kerr microcomb link.
    Hybrid2LalPhotonicWdm,
    /// Fixed-clock scalar RV32I reference.
    ReferenceRv32Cmos,
}

impl SystemArchKind {
    /// Every regime in canonical order.
    pub const ALL: [Self; 5] = [
        Self::Monolithic2Lal4Phase,
        Self::BarrelS2Lal8PhaseParked,
        Self::MultiIslandRtwoSerDes,
        Self::Hybrid2LalPhotonicWdm,
        Self::ReferenceRv32Cmos,
    ];

    /// Stable report identifier.
    pub const fn key(self) -> &'static str {
        match self {
            Self::Monolithic2Lal4Phase => "monolithic_2lal_4phase",
            Self::BarrelS2Lal8PhaseParked => "barrel_s2lal_8phase_parked",
            Self::MultiIslandRtwoSerDes => "multi_island_rtwo_serdes",
            Self::Hybrid2LalPhotonicWdm => "hybrid_2lal_photonic_wdm",
            Self::ReferenceRv32Cmos => "reference_rv32_cmos",
        }
    }
}

/// Fixed process and voltage isolate the thermal effect.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ThermalCorner {
    /// 25 degrees Celsius.
    Room,
    /// 85 degrees Celsius.
    Hot,
    /// 125 degrees Celsius.
    Extreme,
}

impl ThermalCorner {
    /// Standard comparison order.
    pub const ALL: [Self; 3] = [Self::Room, Self::Hot, Self::Extreme];

    /// Junction temperature in degrees Celsius.
    pub const fn celsius(self) -> u8 {
        match self {
            Self::Room => 25,
            Self::Hot => 85,
            Self::Extreme => 125,
        }
    }
}

#[derive(Clone, Copy, Debug)]
pub(crate) struct DvfsTerms {
    pub d_j: f64,
    pub leak_w: f64,
    pub leak_scale: f64,
    pub k: f64,
    pub loss_zero: f64,
    pub loss_slope: f64,
    pub clamp_hz: f64,
    pub s2lal: f64,
}

fn positive(x: f64) -> bool {
    x.is_finite() && x > 0.0
}

fn frequency(hz: f64) -> Result<(), String> {
    if positive(hz) && hz <= 1.0e13 {
        Ok(())
    } else {
        Err("frequency must be in (0, 10 THz]".into())
    }
}

/// One system scenario. Counts and charges cover the same batch.
/// Defaults approximate one idle register file and the 10 MHz TT per-bit
/// hold, stop and restart costs of lal2_restart.tsv. Transferring those
/// costs to S2LAL and all optical and link assumptions are [I].
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct SystemConfig {
    /// Number of useful logical operations.
    pub batch_ops: u64,
    /// Elapsed power-clock cycles before inter-island stalls.
    pub batch_cycles: u64,
    /// Issued adder-equivalent steps, including cleanup.
    pub batch_steps: f64,
    /// Unloaded resonant tank Q.
    pub tank_q: f64,
    /// Total bits in idle barrel contexts, excluding the active datapath.
    pub idle_bits: u64,
    /// Fraction of the batch spent parked by idle contexts.
    pub park_duty_cycle: f64,
    /// Clocked hold energy per bit and cycle in joules.
    pub hold_j_per_bit_cycle: f64,
    /// Stopped leakage per bit in watts at 25 C.
    pub parked_w_per_bit: f64,
    /// One stop plus restart per bit per nonempty parked interval, joules.
    pub wake_park_j_per_bit: f64,
    /// Number of locally synchronous electrical islands.
    pub islands: u32,
    /// Energy per RTWO tap per cycle in joules.
    pub rtwo_tap_j_per_cycle: f64,
    /// Flight-time stall cycles divided by unstalled cycles.
    pub flight_stall_fraction: f64,
    /// Total inter-island traffic per logical operation.
    pub link_bits_per_op: f64,
    /// Electrical SerDes cost in pJ/bit.
    pub serdes_pj_per_bit: f64,
    /// Fraction of work assigned to the passive optical mesh.
    pub alpha: f64,
    /// Optical launch energy per offloaded operation after allowing for mesh loss.
    pub mzi_launch_j_per_op: f64,
    /// Kerr comb optical launch energy in pJ/bit.
    pub wdm_launch_pj_per_bit: f64,
    /// Electrical-optical-electrical conversion in electrical pJ/bit.
    pub eoe_pj_per_bit: f64,
    /// Laser wall-plug efficiency.
    pub eta_wpe: f64,
    /// Fixed comparator energy in joules per logical operation.
    pub e_cmos_j_per_op: f64,
    /// Fixed comparator clock in hertz.
    pub f_cmos_hz: f64,
    /// Comparator cycles per logical operation, including stalls.
    pub cmos_cycles_per_op: f64,
}

impl Default for SystemConfig {
    fn default() -> Self {
        Self {
            batch_ops: 1024,
            batch_cycles: 1024,
            batch_steps: 1024.0,
            tank_q: 120.0,
            idle_bits: 31 * 32,
            park_duty_cycle: 0.75,
            hold_j_per_bit_cycle: 6.207e-17,
            parked_w_per_bit: 8.674e-12,
            wake_park_j_per_bit: 1.516e-14,
            islands: 2,
            rtwo_tap_j_per_cycle: 2.0e-15,
            flight_stall_fraction: 0.125,
            link_bits_per_op: 1.0,
            serdes_pj_per_bit: 0.5,
            alpha: 0.5,
            mzi_launch_j_per_op: 50.0e-15,
            wdm_launch_pj_per_bit: 0.01,
            eoe_pj_per_bit: 0.08,
            eta_wpe: 0.25,
            e_cmos_j_per_op: 19.22e-12,
            f_cmos_hz: 500.0e6,
            cmos_cycles_per_op: 1.0,
        }
    }
}

impl SystemConfig {
    /// Validate all fields, including costs unused by a particular architecture.
    pub fn validate(&self) -> Result<(), String> {
        frequency(self.f_cmos_hz)?;
        if self.batch_ops == 0 || self.batch_cycles == 0 || !positive(self.batch_steps) {
            return Err("batch ops, cycles and steps must be positive".into());
        }
        if !positive(self.e_cmos_j_per_op) || !positive(self.cmos_cycles_per_op) {
            return Err("CMOS energy and cycles must be finite and positive".into());
        }
        if !positive(self.tank_q) || self.tank_q > 1.0e6 || !self.tank_q.recip().is_finite() {
            return Err("invalid tank Q".into());
        }
        if self.islands < 2 || self.idle_bits == 0 {
            return Err("need at least two islands and a nonempty idle context".into());
        }
        if !(0.0..=1.0).contains(&self.park_duty_cycle)
            || !(0.0..=1.0).contains(&self.alpha)
            || !positive(self.eta_wpe)
            || self.eta_wpe > 1.0
        {
            return Err("invalid park duty, optical fraction or wall-plug efficiency".into());
        }
        let costs = [
            self.hold_j_per_bit_cycle,
            self.parked_w_per_bit,
            self.wake_park_j_per_bit,
            self.rtwo_tap_j_per_cycle,
            self.flight_stall_fraction,
            self.link_bits_per_op,
            self.serdes_pj_per_bit,
            self.mzi_launch_j_per_op,
            self.wdm_launch_pj_per_bit,
            self.eoe_pj_per_bit,
        ];
        if costs.iter().any(|x| !x.is_finite() || *x < 0.0) {
            return Err("costs, stalls and traffic must be finite and nonnegative".into());
        }
        Ok(())
    }
}
