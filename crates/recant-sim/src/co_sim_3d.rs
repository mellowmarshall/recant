//! [I] UNCALIBRATED analytical estimates for a shared stack junction.
//!
//! A vertical clock network feeds one ring per tier. The fraction surviving
//! both stages is `eta_3d * eta_ohmic`. Reflections redirect power and do not heat the
//! core. The entire electrical budget of one shared WDM link is charged to
//! this junction. All powers are cycle averages in watts.

use crate::delivery::Segment;
use crate::rtwo_ring::{RtwoConfig, RtwoMetrics, solve_rtwo};
use crate::stack_3d::{Stack3dInputs, Stack3dResult, analyze_3d_stack};
use crate::thermal::leakage;
use crate::wdm_link::{WdmConfig, WdmMetrics, evaluate_wdm_link};
use std::fmt;

/// Maximum number of junction power evaluations.
pub const MAX_THERMAL_ITERS: usize = 256;
/// Tolerance for the fixed-point residual and tangent step in kelvin.
pub const THERMAL_TOL_K: f64 = 1e-9;
/// [I] UNCALIBRATED analytical upper operating limit, kelvin.
pub const T_MAX_K: f64 = 450.0;

/// One stack, with identical tiers and a common ambient heat sink.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct CoSimConfig {
    /// Logic tiers sharing the thermal path, 1 to 8.
    pub tiers: u32,
    /// Fraction of tap one's capacitance moved to tap zero, 0 to 1.
    pub rtwo_imbalance: f64,
    /// Heat sink temperature, kelvin.
    pub ambient_k: f64,
    /// Junction-to-ambient thermal resistance, kelvin per watt.
    pub r_th_k_per_w: f64,
    /// Circulating clock power per tier before recovery, watts.
    pub p_reactive_per_tier_w: f64,
    /// Leakage per tier at the reference temperature, watts.
    pub p_leak_ref_per_tier_w: f64,
    /// Leakage reference temperature, kelvin.
    pub t_ref_k: f64,
    /// Temperature increase that doubles leakage, kelvin.
    pub t_double_k: f64,
    /// Shared link. The solver supplies its temperature excursion.
    pub wdm: WdmConfig,
}

impl Default for CoSimConfig {
    /// [I] UNCALIBRATED analytical estimates in SI units for four tiers.
    fn default() -> Self {
        Self {
            tiers: 4,
            rtwo_imbalance: 0.0,
            ambient_k: 298.15,
            r_th_k_per_w: 8.0,
            p_reactive_per_tier_w: 1.0,
            p_leak_ref_per_tier_w: 0.01,
            t_ref_k: 298.15,
            t_double_k: 22.0,
            wdm: WdmConfig::default(),
        }
    }
}

/// Failure to establish a physical, stable equilibrium.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum CoSimError {
    /// Invalid input or a failed electrical or optical model.
    InvalidInput(&'static str),
    /// No stable solution resolved within the temperature and iteration limits.
    ThermalRunaway {
        /// Last evaluated finite junction temperature, kelvin.
        last_temp_k: f64,
        /// Local feedback gain, saturated at the largest finite value on overflow.
        loop_gain: f64,
    },
}

impl fmt::Display for CoSimError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::InvalidInput(reason) => f.write_str(reason),
            Self::ThermalRunaway {
                last_temp_k,
                loop_gain,
            } => {
                write!(
                    f,
                    "thermal runaway at {last_temp_k} K with loop gain {loop_gain}"
                )
            }
        }
    }
}

impl std::error::Error for CoSimError {}

/// A stable equilibrium. All temperature-dependent fields refer to the
/// reported junction temperature, including the fixed-point residual.
#[derive(Debug, Clone, PartialEq)]
pub struct CoSimPoint {
    /// Input with the actual WDM excursion at equilibrium.
    pub config: CoSimConfig,
    /// Vertical delivery at the solved ring frequency.
    pub stack: Stack3dResult,
    /// On-die clock mode.
    pub ring: RtwoMetrics,
    /// Shared link operating at the junction temperature.
    pub wdm: WdmMetrics,
    /// Fraction of circulating energy recovered through both stages.
    pub eta_eff: f64,
    /// Total adiabatic switching dissipation, watts.
    pub p_adiab_w: f64,
    /// Total subthreshold leakage, watts.
    pub p_leak_w: f64,
    /// Electrical pump, heaters, modulators and receivers, watts.
    pub p_wdm_w: f64,
    /// Aggregate electrical power dissipated at the junction, watts.
    pub p_total_w: f64,
    /// Equilibrium junction temperature, kelvin.
    pub junction_k: f64,
    /// Absolute fixed-point residual, kelvin.
    pub residual_k: f64,
    /// Linearized R_th dP/dT at equilibrium, strictly below unity.
    pub loop_gain: f64,
    /// Number of evaluations including the final residual check.
    pub iterations: usize,
}

/// [I] UNCALIBRATED analytical estimates for one power-clock island,
/// with parallel vertical bonds. Capacitances, resistances and inductances
/// are in farads, ohms and henries. The phase budget is in degrees.
fn delivery(tiers: u32, frequency_hz: f64) -> Result<Stack3dResult, CoSimError> {
    analyze_3d_stack(&Stack3dInputs {
        tiers,
        frequency_hz,
        q_tank: 200.0,
        base_eta: 0.9842,
        tier_load_f: 1e-12,
        inter_tier_cap_f: 0.1e-12,
        package_cap_f: 0.1e-12,
        package_path: &[Segment {
            ohm: 0.05,
            henry: 2e-12,
            parallel: 1,
        }],
        vertical_hop: Segment {
            ohm: 0.25,
            henry: 20e-12,
            parallel: 8,
        },
        phase_margin_deg: 2.0,
    })
    .map_err(CoSimError::InvalidInput)
}

impl CoSimConfig {
    fn validate(&self) -> Result<(), CoSimError> {
        if !(1..=8).contains(&self.tiers)
            || !(0.0..=1.0).contains(&self.rtwo_imbalance)
            || ![self.ambient_k, self.t_ref_k, self.t_double_k]
                .iter()
                .all(|&x| x > 0.0 && x.is_normal())
            || ![
                self.r_th_k_per_w,
                self.p_reactive_per_tier_w,
                self.p_leak_ref_per_tier_w,
            ]
            .iter()
            .all(|&x| x >= 0.0 && x.is_finite())
        {
            return Err(CoSimError::InvalidInput("invalid stack or thermal input"));
        }
        self.wdm.validate().map_err(CoSimError::InvalidInput)
    }
}

/// Start at ambient and iterate the heat balance from below. For slow
/// convergence use the tangent step ΔT/(1−gain). The residual function
/// T_amb + R_th P(T) − T is convex, so its tangent cannot step past the
/// first root while the residual is positive and the slope negative.
/// At nonnegative slope the residual can no longer decrease.
pub fn solve_3d_cosim(input: &CoSimConfig) -> Result<CoSimPoint, CoSimError> {
    input.validate()?;
    let mut config = *input;
    let line = RtwoConfig::imbalanced(config.rtwo_imbalance);
    let ring = solve_rtwo(&line).map_err(CoSimError::InvalidInput)?;
    let stack = delivery(config.tiers, ring.f_osc_hz)?;
    let eta_eff = stack.eta_3d * ring.eta_ohmic;
    if !(eta_eff > 0.0 && eta_eff <= stack.eta_3d.min(ring.eta_ohmic)) {
        return Err(CoSimError::InvalidInput("invalid clock recovery"));
    }
    let tiers = f64::from(config.tiers);
    let p_adiab_w = (1.0 - eta_eff) * (tiers * config.p_reactive_per_tier_w);
    let leak_ref = tiers * config.p_leak_ref_per_tier_w;
    let link = &mut config.wdm;
    let throughput = link.num_channels as f64 * link.bit_rate_hz;
    let heater_slope = link.heater_power_w(1.0).1;
    if ![p_adiab_w, leak_ref, heater_slope]
        .iter()
        .all(|x| x.is_finite())
    {
        return Err(CoSimError::InvalidInput("power or tuning slope overflow"));
    }

    let mut junction_k = config.ambient_k;
    let mut iterations = 0;
    loop {
        iterations += 1;
        let (p_leak_w, leak_slope) =
            leakage(leak_ref, junction_k - config.t_ref_k, config.t_double_k);
        let loop_gain = config.r_th_k_per_w * (leak_slope + heater_slope);
        let runaway = CoSimError::ThermalRunaway {
            last_temp_k: junction_k,
            loop_gain: loop_gain.min(f64::MAX),
        };
        if !loop_gain.is_finite() || loop_gain >= 1.0 || junction_k >= T_MAX_K {
            return Err(runaway);
        }
        link.delta_t_k = (junction_k - config.ambient_k).max(0.0);
        let wdm = evaluate_wdm_link(link).map_err(CoSimError::InvalidInput)?;
        let p_wdm_w = wdm.p_pump_elec_w
            + wdm.mrr.p_heater_total_w
            + throughput * (wdm.energy.e_mod_j_per_bit + wdm.energy.e_rx_j_per_bit);
        let p_total_w = p_adiab_w + p_leak_w + p_wdm_w;
        let target = config.ambient_k + config.r_th_k_per_w * p_total_w;
        if !target.is_finite() || target >= T_MAX_K {
            return Err(runaway);
        }
        let residual_k = (target - junction_k).abs();
        let step_k = residual_k / (1.0 - loop_gain);
        if residual_k < THERMAL_TOL_K && step_k < THERMAL_TOL_K {
            return Ok(CoSimPoint {
                config,
                stack,
                ring,
                wdm,
                eta_eff,
                p_adiab_w,
                p_leak_w,
                p_wdm_w,
                p_total_w,
                junction_k,
                residual_k,
                loop_gain,
                iterations,
            });
        }
        if target <= junction_k || iterations >= MAX_THERMAL_ITERS {
            return Err(runaway);
        }
        junction_k = if loop_gain > 0.5 {
            (junction_k + step_k).min(T_MAX_K)
        } else {
            target
        };
    }
}

/// [I] UNCALIBRATED analytical 4 × 3 × 3 grid in tier, imbalance,
/// ambient order. Temperatures of 25, 65 and 85 °C are supplied in kelvin.
pub fn sweep_3d_cosim() -> Result<Vec<CoSimPoint>, CoSimError> {
    let mut points = Vec::with_capacity(36);
    for tiers in [1, 2, 4, 8] {
        for rtwo_imbalance in [0.0, 0.05, 0.35] {
            for ambient_k in [298.15, 338.15, 358.15] {
                points.push(solve_3d_cosim(&CoSimConfig {
                    tiers,
                    rtwo_imbalance,
                    ambient_k,
                    ..Default::default()
                })?);
            }
        }
    }
    Ok(points)
}
