use super::{K_EV, N_ID, VTH_V, positive};
use crate::adiabatic::{Calibration, Clock, Family};
use crate::dvfs::{STAGE2_ANCHOR_FREQ_HZ, STAGE2_ANCHOR_TANK_Q, STAGE2_ANCHOR_TEMP_K};
use crate::{WORD_BITS, default_set, estimate};
use recant_sim::presets_tgate::{K_C_TOTAL_LOW, TG_R_ON_MIN_OHM, WIRE_MEDIAN_OHM};
use recant_sim::tank::tank_loss_per_cycle_j;

/// Ambient temperatures in K, from liquid nitrogen to hot industrial.
pub const REGIMES_K: [f64; 5] = [77.0, 150.0, 220.0, 300.0, 350.0];

/// [I] UNCALIBRATED isothermal 32-bit 2LAL data path with a retuned LC tank.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Regime {
    /// Ambient and junction temperature in K.
    pub temperature_k: f64,
    /// Median copper wire resistance in ohms.
    pub copper_ohm: f64,
    /// Subthreshold swing in V per decade of current.
    pub slope_v_dec: f64,
    /// Leakage per rail in watts.
    pub leakage_w: f64,
    /// Quality factor of the copper-limited resonator.
    pub tank_q: f64,
    /// Continuous optimum frequency in Hz.
    pub f_opt_hz: f64,
    /// Total ramp, leakage and tank loss in J per word.
    pub min_energy_j: f64,
    /// Irreversible switching energy at the same voltage in J per word.
    pub cmos_j: f64,
}

impl Regime {
    /// Values above unity indicate lower energy than CMOS.
    pub fn savings(self) -> f64 {
        self.cmos_j / self.min_energy_j
    }
}

/// [I] UNCALIBRATED linear residual-resistivity model with RRR = 20,
/// r = 1/RRR + (1 - 1/RRR) T/T_ref, R_Cu = r R_ref, Q = Q_ref/r.
/// T_ref = 298.15 K, Q_ref = 120, n_id = 1.4 and Vth = 0.22 V.
/// Only the wire term in the ASAP7 Elmore delay scales with r.
/// S = n_id ln(10) k_B T/q and P_off(T)/P_ref = 10^(Vth(1/S_ref - 1/S)).
/// The two rails leak continuously. One rail per bit switches. For the
/// adiabatic linear ramp E = A f + B/f + π C V²/(4 Q), f_opt = √(B/A).
/// CMOS switches C/K_C at the same supply. Excludes refrigeration, clock
/// retuning overhead, carrier freeze-out and low-temperature slope saturation.
pub fn regime(temperature_k: f64) -> Result<Regime, String> {
    positive(temperature_k, "ambient temperature")?;
    let r = copper_ratio(temperature_k);
    let tank_q = STAGE2_ANCHOR_TANK_Q / r;
    if tank_q <= 0.5 {
        return Err("overdamped LC tank".into());
    }
    let slope_v_dec = positive(slope(temperature_k), "subthreshold swing")?;
    let mut rail = Calibration::asap7();
    rail.leakage_w = positive(
        rail.leakage_w * leakage_ratio(temperature_k),
        "rail leakage",
    )?;
    rail.resistance_ohm = TG_R_ON_MIN_OHM + r * (rail.resistance_ohm - TG_R_ON_MIN_OHM);
    let cap = WORD_BITS as f64 * rail.capacitance_f;
    let cmos_j = cap * rail.vdd_v.powi(2) / K_C_TOTAL_LOW;
    let counts = [
        ("forward", 1),
        ("uncompute", 0),
        ("burn", 0),
        ("park", 0),
        ("memory", 0),
        ("control", 0),
        ("io", 0),
    ];
    let profile = estimate(&default_set(), &counts, "forward", None)?;
    let sample = |hz| rail.sweep(Family::Lal2, &profile, cmos_j, Clock::Hertz(&[hz]));
    let f_opt_hz = sample(STAGE2_ANCHOR_FREQ_HZ)?
        .minimum_hz
        .ok_or("no finite adiabatic optimum")?;
    let tank_j = tank_loss_per_cycle_j(cap, rail.vdd_v, tank_q);
    let energy = sample(f_opt_hz)?.points[0].total_j + tank_j;
    Ok(Regime {
        temperature_k,
        copper_ohm: positive(WIRE_MEDIAN_OHM * r, "copper resistance")?,
        slope_v_dec,
        leakage_w: rail.leakage_w,
        tank_q,
        f_opt_hz,
        min_energy_j: positive(energy, "minimum energy")?,
        cmos_j,
    })
}

pub(crate) fn copper_ratio(temperature_k: f64) -> f64 {
    0.05 + 0.95 * temperature_k / STAGE2_ANCHOR_TEMP_K
}

fn slope(k: f64) -> f64 {
    N_ID * std::f64::consts::LN_10 * K_EV * k
}

pub(crate) fn leakage_ratio(temperature_k: f64) -> f64 {
    let exponent = VTH_V * (slope(STAGE2_ANCHOR_TEMP_K).recip() - slope(temperature_k).recip());
    10.0_f64.powf(exponent)
}
