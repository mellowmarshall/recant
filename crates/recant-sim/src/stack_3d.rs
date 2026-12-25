//! 3D-stack tier-to-tier power-clock delivery (#2 §4.6, #40):
//!
//! Models an `N`-tier vertical power-clock stack ([`analyze_3d_stack`]) using
//! [`crate::delivery::DeliveredTank`] and an exact `N`-tier complex ladder.
//!
//! All quantities use SI base units unless the identifier specifies otherwise.

use std::f64::consts::PI;

use crate::delivery::{
    DeliveredTank, ModeError, Segment, add as c_add, div as c_div, mul as c_mul,
    series_inductance_h, series_resistance_ohm,
};

/// Maximum tier count accepted by [`analyze_3d_stack`] to bound allocation.
pub const MAX_STACK_TIERS: u32 = 256;

/// Inputs for 3D-stack tier-to-tier power-clock delivery (#2 §4.6).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Stack3dInputs<'a> {
    /// Number of stacked logic tiers (`1..=MAX_STACK_TIERS`).
    pub tiers: u32,
    /// Power-clock fundamental frequency, hertz.
    pub frequency_hz: f64,
    /// Unloaded tank inductor quality factor.
    pub q_tank: f64,
    /// Single-tier baseline power-clock recovery efficiency (`0..1`).
    pub base_eta: f64,
    /// Switched/rail capacitance of one logic tier on this phase, farads.
    pub tier_load_f: f64,
    /// Inter-tier parasitic capacitance added to `C_tank` per boundary, farads.
    pub inter_tier_cap_f: f64,
    /// Package capacitance on the tank node, farads.
    pub package_cap_f: f64,
    /// Package and bump series path from tank node to tier 1.
    pub package_path: &'a [Segment],
    /// Vertical interconnect segment (hybrid bonds or TSVs) per tier hop.
    pub vertical_hop: Segment,
    /// Reference harmonic phase margin for tier-to-tier skew, degrees.
    pub phase_margin_deg: f64,
}

/// Voltage gain and phase lag of one tier relative to the tank node.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct TierDelivery {
    /// 1-based tier index (`1` = closest to tank, `N` = top tier).
    pub tier: u32,
    /// Voltage transfer magnitude `|V_tier / V_tank|`.
    pub voltage_gain: f64,
    /// Phase relative to the tank node, degrees.
    pub phase_deg: f64,
}

/// Outputs of [`analyze_3d_stack`].
#[derive(Debug, Clone, PartialEq)]
pub struct Stack3dResult {
    /// Number of stacked tiers.
    pub tiers: u32,
    /// Effective lumped series resistance seen by the stack, ohms.
    pub effective_path_ohm: f64,
    /// Effective lumped series inductance seen by the stack, henries.
    pub effective_path_h: f64,
    /// Tank-node capacitance `C_pkg + (N - 1)·C_inter`, farads.
    pub tank_node_f: f64,
    /// Total die load capacitance `N·C_tier`, farads.
    pub total_load_f: f64,
    /// Single-tier reference loaded `Q`.
    pub single_tier_loaded_q: f64,
    /// `N`-tier loaded `Q` from [`DeliveredTank::modes`] in-phase pole.
    pub stack_loaded_q: f64,
    /// Fractional in-phase resonance shift `f / f₀ − 1`.
    pub resonance_shift: f64,
    /// Added per-cycle tank loss normalized to `C_L`:
    /// `max(0, π/(4·Q_stack)·(C_tank_node + C_L)/C_L − π/(4·Q_1)·(C_pkg + C_tier)/C_tier)`.
    pub added_delivery_loss_frac: f64,
    /// Derated 3D recovery efficiency `clamp(base_eta − added_delivery_loss_frac, 0, base_eta)`.
    pub eta_3d: f64,
    /// Per-tier voltage gain and phase from exact complex-ladder propagation.
    pub per_tier: Vec<TierDelivery>,
    /// Maximum phase skew across tiers, degrees.
    pub max_tier_skew_deg: f64,
    /// Whether `max_tier_skew_deg <= phase_margin_deg`.
    pub skew_within_margin: bool,
}

impl Stack3dResult {
    /// Derated 3D recovery efficiency converted from this solver's `C_L·V²`
    /// delivery-loss basis to a clock-efficiency basis normalized to
    /// `C_T·V² = ct_per_delivered · E_dlv` (with `E_dlv = C_L·V² / 2`, so
    /// `C_L / C_T = 2 / ct_per_delivered`). When `ct_per_delivered == 2.0`
    /// (`C_T == C_L`), this equals [`Self::eta_3d`].
    pub fn eta_3d_for_ct_per_delivered(
        &self,
        base_eta: f64,
        ct_per_delivered: f64,
    ) -> Result<f64, &'static str> {
        if !(base_eta.is_finite() && (0.0..=1.0).contains(&base_eta))
            || !(ct_per_delivered.is_finite() && ct_per_delivered > 0.0)
        {
            return Err("invalid base_eta or ct_per_delivered");
        }
        if self.added_delivery_loss_frac == 0.0 {
            return Ok(base_eta);
        }
        let loss = (self.added_delivery_loss_frac * 2.0) / ct_per_delivered;
        if !loss.is_finite() {
            return Ok(0.0);
        }
        Ok((base_eta - loss).clamp(0.0, base_eta))
    }
}

/// Models tier-to-tier power-clock delivery for an `N`-tier 3D stack (#2 §4.6).
pub fn analyze_3d_stack(inp: &Stack3dInputs<'_>) -> Result<Stack3dResult, &'static str> {
    if inp.tiers == 0
        || inp.tiers > MAX_STACK_TIERS
        || !(inp.frequency_hz.is_finite() && inp.frequency_hz > 0.0)
        || !(inp.q_tank.is_finite() && inp.q_tank > 0.0)
        || !(inp.base_eta.is_finite() && inp.base_eta > 0.0 && inp.base_eta < 1.0)
        || !(inp.tier_load_f.is_finite() && inp.tier_load_f > 0.0)
        || !(inp.inter_tier_cap_f.is_finite() && inp.inter_tier_cap_f >= 0.0)
        || !(inp.package_cap_f.is_finite() && inp.package_cap_f >= 0.0)
        || !(inp.phase_margin_deg.is_finite() && inp.phase_margin_deg > 0.0)
        || inp.vertical_hop.parallel == 0
        || !(inp.vertical_hop.ohm.is_finite() && inp.vertical_hop.ohm >= 0.0)
        || !(inp.vertical_hop.henry.is_finite() && inp.vertical_hop.henry >= 0.0)
        || inp
            .package_path
            .iter()
            .any(|s| !(s.ohm.is_finite() && s.ohm >= 0.0 && s.henry.is_finite() && s.henry >= 0.0))
    {
        return Err("invalid 3D stack input");
    }
    let r_pkg = series_resistance_ohm(inp.package_path).ok_or("zero parallel in package path")?;
    let l_pkg = series_inductance_h(inp.package_path).ok_or("zero parallel in package path")?;
    let r_hop = inp.vertical_hop.ohm / f64::from(inp.vertical_hop.parallel);
    let l_hop = inp.vertical_hop.henry / f64::from(inp.vertical_hop.parallel);

    let n = f64::from(inp.tiers);
    let vert_factor = (n - 1.0) * (2.0 * n - 1.0) / (6.0 * n);
    let effective_path_ohm = r_pkg + r_hop * vert_factor;
    let effective_path_h = l_pkg + l_hop * vert_factor;
    let tank_node_f = inp.package_cap_f + (n - 1.0) * inp.inter_tier_cap_f;
    let total_load_f = n * inp.tier_load_f;
    let w = 2.0 * PI * inp.frequency_hz;

    let solve_mode = |c_t: f64, r: f64, l: f64, c_l: f64| -> Result<(f64, f64), &'static str> {
        let dt = DeliveredTank {
            tank_h: 1.0 / (w * w * (c_t + c_l)),
            tank_f: c_t,
            path_ohm: r,
            path_h: l,
            load_f: c_l,
        };
        let modes = dt.modes(inp.q_tank).map_err(|e| match e {
            ModeError::NoConvergence => "DeliveredTank pole solver did not converge",
            ModeError::Merged => "DeliveredTank poles merged",
        })?;
        let m = modes.in_phase.ok_or("in-phase tank mode is overdamped")?;
        Ok((m.loaded_q, m.shift))
    };

    let (single_tier_loaded_q, single_tier_shift) =
        solve_mode(inp.package_cap_f, r_pkg, l_pkg, inp.tier_load_f)?;
    let (stack_loaded_q, resonance_shift) = if inp.tiers == 1 {
        (single_tier_loaded_q, single_tier_shift)
    } else {
        solve_mode(
            tank_node_f,
            effective_path_ohm,
            effective_path_h,
            total_load_f,
        )?
    };

    let loss_1 = (PI / (4.0 * single_tier_loaded_q))
        * ((inp.package_cap_f + inp.tier_load_f) / inp.tier_load_f);
    let loss_n = (PI / (4.0 * stack_loaded_q)) * ((tank_node_f + total_load_f) / total_load_f);
    let added_delivery_loss_frac = (loss_n - loss_1).max(0.0);
    let eta_3d = (inp.base_eta - added_delivery_loss_frac).clamp(0.0, inp.base_eta);

    let z_hop = (r_hop, w * l_hop);
    let z_pkg = (r_pkg, w * l_pkg);
    let y_tier = (0.0, w * inp.tier_load_f);
    let mut v_tiers_buf = [(0.0, 0.0); MAX_STACK_TIERS as usize];
    let v_tiers = &mut v_tiers_buf[..inp.tiers as usize];
    let last = (inp.tiers - 1) as usize;
    v_tiers[last] = (1.0, 0.0);
    let mut i_branch = c_mul(y_tier, v_tiers[last]);
    for k in (0..last).rev() {
        v_tiers[k] = c_add(v_tiers[k + 1], c_mul(i_branch, z_hop));
        i_branch = c_add(i_branch, c_mul(y_tier, v_tiers[k]));
    }
    let v_tank = c_add(v_tiers[0], c_mul(i_branch, z_pkg));
    if !(v_tank.0.is_finite() && v_tank.1.is_finite()) || v_tank.0.hypot(v_tank.1) == 0.0 {
        return Err("non-finite or zero tank voltage in 3D ladder");
    }
    let mut per_tier: Vec<TierDelivery> = Vec::with_capacity(v_tiers.len());
    let mut unwrapped_prev: Option<f64> = None;
    let mut min_phase = f64::INFINITY;
    let mut max_phase = f64::NEG_INFINITY;
    for (idx, &vk) in v_tiers.iter().enumerate() {
        if !(vk.0.is_finite() && vk.1.is_finite()) {
            return Err("non-finite tier voltage in 3D ladder");
        }
        let ratio = c_div(vk, v_tank);
        let voltage_gain = ratio.0.hypot(ratio.1);
        let phase_deg = ratio.1.atan2(ratio.0).to_degrees();
        if !(ratio.0.is_finite()
            && ratio.1.is_finite()
            && voltage_gain.is_finite()
            && voltage_gain > 0.0
            && phase_deg.is_finite())
        {
            return Err("non-finite or zero tier delivery ratio or phase");
        }
        let unwrapped = match unwrapped_prev {
            None => phase_deg,
            Some(prev) => {
                let mut delta = (phase_deg - prev) % 360.0;
                if delta > 180.0 {
                    delta -= 360.0;
                } else if delta <= -180.0 {
                    delta += 360.0;
                }
                prev + delta
            }
        };
        if !unwrapped.is_finite() {
            return Err("non-finite unwrapped tier phase");
        }
        unwrapped_prev = Some(unwrapped);
        min_phase = min_phase.min(unwrapped);
        max_phase = max_phase.max(unwrapped);
        per_tier.push(TierDelivery {
            tier: (idx + 1) as u32,
            voltage_gain,
            phase_deg,
        });
    }
    let max_tier_skew_deg = max_phase - min_phase;
    if !max_tier_skew_deg.is_finite() {
        return Err("non-finite tier phase skew");
    }

    Ok(Stack3dResult {
        tiers: inp.tiers,
        effective_path_ohm,
        effective_path_h,
        tank_node_f,
        total_load_f,
        single_tier_loaded_q,
        stack_loaded_q,
        resonance_shift,
        added_delivery_loss_frac,
        eta_3d,
        per_tier,
        max_tier_skew_deg,
        skew_within_margin: max_tier_skew_deg <= inp.phase_margin_deg,
    })
}
