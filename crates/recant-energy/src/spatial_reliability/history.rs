use super::aging::{Aging, Mission, age, effective_temperature_k, mttf_years};
use crate::adiabatic::Calibration;
use crate::spatial_yield::fabric::Fabric;
use recant_sim::ramp::{XI_LINEAR, resistive_loss_per_cycle_j};
use recant_sim::spatial_cosim::{LinkKind, SpatialLinkChannel, SpatialSimTopology};
use recant_sim::spatial_transient::{TransientConfig, TransientVerdict, solve_with};

/// [I] UNCALIBRATED local degradation. Q minima use accepted steps only.
#[derive(Clone, Debug, PartialEq)]
pub struct Device {
    /// Island ID.
    pub id: u32,
    /// Threshold, resistance and leakage projection.
    pub aging: Aging,
    /// Linear ramp loss per switched rail at BOL in J.
    pub bol_switch_j: f64,
    /// Linear ramp loss per switched rail at EOL in J.
    pub eol_switch_j: f64,
    /// Minimum loaded Q before aging.
    pub bol_q: f64,
    /// Minimum loaded Q on the aged replay, absent after BOL failure.
    pub eol_q: Option<f64>,
}

/// [I] UNCALIBRATED EM screening for an actual channel.
#[derive(Clone, Debug, PartialEq)]
pub struct Interconnect {
    /// Channel ID.
    pub id: u32,
    /// Physical implementation.
    pub fabric: Fabric,
    /// Sustained current density in MA/cm².
    pub j_ma_cm2: f64,
    /// Equivalent metal temperature in K.
    pub em_k: f64,
    /// Peak-to-valley local temperature across accepted steps in K.
    pub swing_k: f64,
    /// Mean time to failure in years.
    pub mttf_years: f64,
}

/// [I] UNCALIBRATED densities in MA/cm². A planar Cu wire carries 1.0,
/// a 2.5D serial interposer trace 0.85, and a WDM heater 0.9. The same
/// vertical current splits across the available Cu-Cu pillars, with 1.1
/// per pillar at 64 contacts.
fn stress(link: &SpatialLinkChannel) -> (Fabric, f64) {
    match link.kind {
        LinkKind::SyncWire => (Fabric::SyncWire, 1.0),
        LinkKind::SerDes => (Fabric::SerDes, 0.85),
        LinkKind::HybridBond => (Fabric::HybridBond, 1.1 * 64.0 / f64::from(link.cu_bumps)),
        LinkKind::OpticalWdm => (Fabric::OpticalWdm, 0.9),
    }
}

/// [I] UNCALIBRATED nominal trace. On runaway, the shifts and lifetimes
/// describe repetition of the accepted prefix only. The run fails signoff.
#[derive(Clone, Debug, PartialEq)]
pub struct Projection {
    /// Accepted steps in the original transient.
    pub steps: usize,
    /// Original transient status.
    pub bol: TransientVerdict,
    /// Aged transient status, absent after BOL failure.
    pub eol: Option<TransientVerdict>,
    /// Per-island results in solver order.
    pub devices: Vec<Device>,
    /// Per-channel results in solver order.
    pub links: Vec<Interconnect>,
}

impl Projection {
    /// [I] UNCALIBRATED RC-equivalent load at fixed clock and workload.
    /// The solver exposes C but no per-island path R. Use C' = C R'/R
    /// to scale the switched loss and the ωRC term of inverse loaded Q.
    /// Scale only reference leakage, retaining thermal feedback in both solves.
    pub(super) fn aged_topology(&self, base: &SpatialSimTopology) -> SpatialSimTopology {
        let mut aged = base.clone();
        for (node, device) in aged.islands.iter_mut().zip(&self.devices) {
            node.capacitance_f *= device.aging.r_on_ratio;
            node.leak_ref_w *= device.aging.leakage_ratio;
        }
        aged
    }
}

/// [I] UNCALIBRATED wire temperature follows the hotter endpoint at each
/// accepted step. Ring metal adds 40 K/W times the instantaneous two-bank
/// heater power above the junction, including tracking at zero payload.
/// Rail loss is 2 RC² V² / T_ramp with T_ramp = 0.1/f, as in adiabatic.
pub(super) fn project(
    base: &SpatialSimTopology,
    cfg: &TransientConfig,
    mission: Mission,
) -> Result<Projection, String> {
    let mut junctions = vec![Vec::new(); base.islands.len()];
    let mut metal = vec![Vec::new(); base.links.len()];
    let mut q = vec![f64::INFINITY; base.islands.len()];
    let index = |id| {
        base.islands
            .iter()
            .position(|node| node.id == id)
            .ok_or("unknown endpoint")
    };
    let endpoints: Vec<_> = base
        .links
        .iter()
        .map(|l| Ok((index(l.src)?, index(l.dst)?)))
        .collect::<Result<_, &str>>()?;
    let bol = solve_with(base, cfg, |step| {
        for (i, p) in step.islands.iter().enumerate() {
            junctions[i].push((cfg.dt_s, p.junction_c + 273.15));
            q[i] = q[i].min(p.q);
        }
        for (i, &(src, dst)) in endpoints.iter().enumerate() {
            let hot = step.islands[src]
                .junction_c
                .max(step.islands[dst].junction_c);
            metal[i].push((cfg.dt_s, hot + 273.15 + 40.0 * step.links[i].heater_w));
        }
    })?;
    let rail = Calibration::asap7();
    let mut devices = Vec::new();
    let c = base.config;
    for (i, node) in base.islands.iter().enumerate() {
        let aging = age(&junctions[i], mission, c.vdd_v, c.t_ref_c + 273.15)?;
        let bol_switch_j = resistive_loss_per_cycle_j(
            XI_LINEAR,
            rail.resistance_ohm,
            rail.capacitance_f,
            0.1 / node.frequency_hz,
            c.vdd_v,
        );
        devices.push(Device {
            id: node.id,
            aging,
            bol_switch_j,
            eol_switch_j: bol_switch_j * aging.r_on_ratio,
            bol_q: q[i],
            eol_q: None,
        });
    }
    let mut links = Vec::new();
    for (link, history) in base.links.iter().zip(metal) {
        let (fabric, j_ma_cm2) = stress(link);
        let em_k = effective_temperature_k(&history, mission.em_ev)?;
        let low = history
            .iter()
            .map(|&(_, t)| t)
            .fold(f64::INFINITY, f64::min);
        let high = history.iter().map(|&(_, t)| t).fold(0.0, f64::max);
        links.push(Interconnect {
            id: link.id,
            fabric,
            j_ma_cm2,
            em_k,
            swing_k: high - low,
            mttf_years: mttf_years(em_k, mission.em_ev, j_ma_cm2)?,
        });
    }
    let mut run = Projection {
        steps: bol.completed_steps,
        bol: bol.verdict,
        eol: None,
        devices,
        links,
    };
    if run.bol == TransientVerdict::Pass {
        let aged = run.aged_topology(base);
        let replay = solve_with(&aged, cfg, |step| {
            for (device, p) in run.devices.iter_mut().zip(&step.islands) {
                device.eol_q = Some(device.eol_q.map_or(p.q, |q| q.min(p.q)));
            }
        })?;
        if replay.completed_steps == 0 {
            return Err("empty aged trajectory".into());
        }
        run.eol = Some(replay.verdict);
    }
    Ok(run)
}
