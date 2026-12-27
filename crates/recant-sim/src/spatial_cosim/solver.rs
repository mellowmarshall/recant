use super::links::{self, LinkBudget, Signal};
use super::model::{
    ClockArch, IslandNode, SpatialConfig, SpatialSimTopology, positive, temperature,
};
use super::thermal::{Cholesky, ThermalNetwork};
use crate::delivery::loaded_q;
use crate::rtwo_ring::{RtwoConfig, inverse_q_slope, solve_rtwo};
use crate::thermal::leakage;
use std::f64::consts::TAU;

mod sweep;
pub use sweep::{Headroom, SweepAxis, sweep_headroom};

/// Distinguish safety limits, diverging power and unresolved iterations.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RunawayCause {
    /// At least one junction reached the absolute cutoff.
    Cutoff,
    /// Non-finite feedback or loss of local thermal stability.
    Divergence,
    /// Residual remained unresolved at the iteration limit.
    IterationLimit,
}

/// IDs refer to islands for clock and temperature limits and channels for signals.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Violation {
    /// Stable temperatures were unavailable.
    ThermalRunaway(RunawayCause),
    /// Junction above its local limit.
    Junction(u32),
    /// Loaded Q below the specified minimum or overdamped.
    ClockQ(u32),
    /// Wire or bond phase outside the allowable window.
    Phase(u32),
    /// Insufficient SerDes SNR for the BER target.
    SerDesBer(u32),
    /// Worst carrier below the receiver sensitivity.
    OpticalBudget(u32),
}

/// Signoff at the supplied workload.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum SignoffVerdict {
    /// Stable and all margins met.
    Pass,
    /// One or more physical limits were violated.
    Fail(Vec<Violation>),
}

/// [I] UNCALIBRATED local heat ledger at the reported temperature.
#[derive(Clone, Debug, PartialEq)]
pub struct IslandBudget {
    /// Island identifier.
    pub id: u32,
    /// Local junction temperature in degrees Celsius.
    pub junction_c: f64,
    /// Effective loaded quality factor.
    pub q: f64,
    /// Fraction of circulating energy recovered per cycle.
    pub eta: f64,
    /// Clock loss in watts.
    pub clock_w: f64,
    /// Irreversible switching power in watts.
    pub active_w: f64,
    /// Leakage power in watts.
    pub leakage_w: f64,
    /// Incident channel dissipation in watts.
    pub links_w: f64,
}

impl IslandBudget {
    /// Net heat source at this node in watts.
    pub fn power_w(&self) -> f64 {
        self.clock_w + self.active_w + self.leakage_w + self.links_w
    }
}

/// A converged point retains all signal budgets even if signoff failed.
#[derive(Clone, Debug, PartialEq)]
pub struct OperatingPoint {
    /// Thermal rows in topology order.
    pub islands: Vec<IslandBudget>,
    /// Signal budgets in topology order.
    pub links: Vec<LinkBudget>,
    /// Maximum absolute fixed-point residual in kelvin.
    pub residual_k: f64,
    /// Heat rejected into the sink in watts.
    pub rejected_w: f64,
}

impl OperatingPoint {
    /// Sum of all local heat sources, watts.
    pub fn power_w(&self) -> f64 {
        self.islands.iter().map(IslandBudget::power_w).sum()
    }
}

/// [I] UNCALIBRATED signoff for a steady state or one implicit time step.
#[derive(Clone, Debug, PartialEq)]
pub struct Simulation {
    /// Physical signoff decision.
    pub verdict: SignoffVerdict,
    /// Absent on thermal runaway.
    pub point: Option<OperatingPoint>,
    /// Nonlinear evaluations.
    pub iterations: usize,
}

fn runaway(cause: RunawayCause, iterations: usize) -> Simulation {
    Simulation {
        verdict: SignoffVerdict::Fail(vec![Violation::ThermalRunaway(cause)]),
        point: None,
        iterations,
    }
}

/// [I] UNCALIBRATED loaded delivery tank with 0.25 mΩ per parallel rail
/// bundle plus 0.05 mΩ per vertical hop. RTWO operation uses the local
/// temperature-dependent Ohmic mode. Workload clocks are ideal divisions
/// of the carrier. Multiply the two surviving energy fractions as in co_sim_3d.
fn clock(a: &IslandNode, copper: f64) -> Result<(f64, f64, f64), &'static str> {
    let tank = match a.arch {
        ClockArch::TwoLal => 150.0,
        ClockArch::S2Lal => 200.0,
        ClockArch::Rtwo => 200.0,
        ClockArch::OpticalMzi => 100.0,
    };
    let path = (0.00025 + 0.00005 * f64::from(a.tier)) * copper;
    let q = loaded_q(tank / copper, a.frequency_hz, path, a.capacitance_f);
    let eta = (-TAU / q).exp();
    let inverse_slope = SpatialConfig::COPPER_PER_K / (q * copper);
    if a.arch == ClockArch::Rtwo {
        let mut line = RtwoConfig::default();
        let dr_dt = line.r_per_m * SpatialConfig::COPPER_PER_K;
        line.r_per_m *= copper;
        let ring = solve_rtwo(&line)?;
        let ohmic = ring.q_ohmic.ok_or("missing RTWO Ohmic Q")?;
        let slope = inverse_slope + inverse_q_slope(&line, &ring, dr_dt)?;
        return Ok((
            1.0 / (q.recip() + ohmic.recip()),
            eta * ring.eta_ohmic,
            slope,
        ));
    }
    Ok((q, eta, inverse_slope))
}

pub(crate) fn workload(a: &IslandNode, c: &SpatialConfig) -> (f64, f64) {
    let circulating = a.frequency_hz * a.capacitance_f * c.vdd_v.powi(2);
    (circulating, circulating * a.activity + a.fixed_w)
}

pub(crate) fn local_power(
    a: &IslandNode,
    t: f64,
    c: &SpatialConfig,
) -> Result<(IslandBudget, f64), &'static str> {
    let (circulating, active_w) = workload(a, c);
    let (q, eta, inverse_slope) = clock(a, c.copper(t))?;
    let (leakage_w, leak_slope) = leakage(a.leak_ref_w, t - c.t_ref_c, c.doubling_k);
    let slope = TAU * eta * inverse_slope;
    Ok((
        IslandBudget {
            id: a.id,
            junction_c: t,
            q,
            eta,
            clock_w: circulating * (1.0 - eta),
            active_w,
            leakage_w,
            links_w: 0.0,
        },
        leak_slope + circulating * slope,
    ))
}

fn signoff(point: OperatingPoint, topology: &SpatialSimTopology, iterations: usize) -> Simulation {
    let mut issues = Vec::new();
    for (p, a) in point.islands.iter().zip(&topology.islands) {
        if a.t_max_c.is_some_and(|max| p.junction_c > max) {
            issues.push(Violation::Junction(a.id));
        }
        if p.q < topology.config.min_q || p.q <= 0.5 {
            issues.push(Violation::ClockQ(a.id));
        }
    }
    for p in &point.links {
        match p.signal {
            Signal::Synchronous { margin_deg, .. } if margin_deg < 0.0 => {
                issues.push(Violation::Phase(p.id))
            }
            Signal::Serial { margin_db, .. } if margin_db < 0.0 => {
                issues.push(Violation::SerDesBer(p.id))
            }
            Signal::Optical { margin_db, .. } if margin_db < 0.0 => {
                issues.push(Violation::OpticalBudget(p.id))
            }
            _ => {}
        }
    }
    let verdict = if issues.is_empty() {
        SignoffVerdict::Pass
    } else {
        SignoffVerdict::Fail(issues)
    };
    Simulation {
        verdict,
        point: Some(point),
        iterations,
    }
}

/// Solve from the sink temperature on the low-temperature branch.
pub fn solve(topology: &SpatialSimTopology) -> Result<Simulation, &'static str> {
    iterate(
        topology,
        &vec![topology.config.ambient_c; topology.islands.len()],
        None,
    )
}

/// One fully coupled backward Euler step of duration dt_s from the previous
/// junction temperatures in topology order. Call again with the returned
/// temperatures for a trace or change the workload between steps.
pub fn transient_step(
    topology: &SpatialSimTopology,
    previous_c: &[f64],
    dt_s: f64,
) -> Result<Simulation, &'static str> {
    if !positive(dt_s)
        || previous_c.len() != topology.islands.len()
        || previous_c
            .iter()
            .any(|&t| !temperature(t) || !positive(topology.config.copper(t)))
    {
        return Err("invalid thermal time step or initial state");
    }
    iterate(topology, previous_c, Some(dt_s))
}

/// For steady state A = G. A time step adds C/dt to A and (C/dt) ΔT_old
/// to the source. The fixed-point residual is A⁻¹ RHS − ΔT. All feedback
/// power is local, so Newton's correction uses A − diag(dP/dT). Require
/// positive definiteness of that matrix for local stability at acceptance.
/// Near a fold the inverse Jacobian amplifies roundoff. Accept a resolved
/// heat balance at machine precision even if the Newton step jitters.
fn iterate(
    topology: &SpatialSimTopology,
    initial: &[f64],
    dt: Option<f64>,
) -> Result<Simulation, &'static str> {
    use RunawayCause::*;
    let net = ThermalNetwork::new(topology)?;
    let c = topology.config;
    let mut a = net.matrix().to_vec();
    let mut history = vec![0.0; initial.len()];
    if let Some(dt_s) = dt {
        for (i, node) in topology.islands.iter().enumerate() {
            let mass = c.heat_capacity_j_per_k_mm2 * node.area_mm2 / dt_s;
            history[i] = mass * (initial[i] - c.ambient_c);
            if !positive(mass) || !history[i].is_finite() {
                return Err("invalid thermal inertia");
            }
            a[i][i] += mass;
        }
    }
    let implicit = dt.map(|_| Cholesky::new(a.clone())).transpose()?;
    let mut temps = initial.to_vec();
    for iteration in 1..=c.max_iters {
        if temps.iter().any(|&t| t >= c.t_runaway_c) {
            return Ok(runaway(Cutoff, iteration));
        }
        let (mut islands, mut slopes): (Vec<_>, Vec<_>) = topology
            .islands
            .iter()
            .zip(&temps)
            .map(|(node, &t)| local_power(node, t, &c))
            .collect::<Result<_, _>>()?;
        let mut links = Vec::with_capacity(topology.links.len());
        for (link, &(i, j)) in topology.links.iter().zip(&net.endpoints) {
            let nodes = [&topology.islands[i], &topology.islands[j]];
            let (budget, slope) = links::evaluate(link, nodes, [temps[i], temps[j]], &c)?;
            for (end, row) in [i, j].into_iter().enumerate() {
                islands[row].links_w += budget.endpoint_w[end];
                slopes[row] += slope[end];
            }
            links.push(budget);
        }
        let rhs: Vec<_> = islands
            .iter()
            .zip(&history)
            .map(|(p, h)| p.power_w() + h)
            .collect();
        let target = match &implicit {
            Some(factor) => factor.solve(&rhs),
            None => net.rises(&rhs),
        };
        let Ok(rise) = target else {
            return Ok(runaway(Divergence, iteration));
        };
        let mut residual_k = 0.0_f64;
        let mut jacobian = a.clone();
        let mut imbalance = rhs;
        let mut resolved = true;
        for (i, row) in a.iter().enumerate() {
            let residual = rise[i] - (temps[i] - c.ambient_c);
            residual_k = residual_k.max(residual.abs());
            jacobian[i][i] -= slopes[i];
            let mut scale = imbalance[i].abs();
            for (g, t) in row.iter().zip(&temps) {
                let heat = g * (t - c.ambient_c);
                scale += heat.abs();
                imbalance[i] -= heat;
            }
            resolved &= imbalance[i].abs() <= 4.0 * f64::EPSILON * scale;
        }
        let correction = Cholesky::new(jacobian).and_then(|j| j.solve(&imbalance));
        if residual_k < c.tol_k {
            let Ok(step) = &correction else {
                return Ok(runaway(Divergence, iteration));
            };
            if (resolved || step.iter().all(|x| x.abs() < c.tol_k))
                && step.iter().zip(&temps).all(|(x, t)| t + x < c.t_runaway_c)
            {
                let rejected_w = temps
                    .iter()
                    .zip(net.sink_w_per_k())
                    .map(|(t, g)| g * (t - c.ambient_c))
                    .sum();
                let point = OperatingPoint {
                    islands,
                    links,
                    residual_k,
                    rejected_w,
                };
                if !point.rejected_w.is_finite() || !point.power_w().is_finite() {
                    return Ok(runaway(Divergence, iteration));
                }
                return Ok(signoff(point, topology, iteration));
            }
        }
        let next = correction.map(|step| {
            step.iter()
                .zip(&temps)
                .map(|(x, t)| t + x)
                .collect::<Vec<_>>()
        });
        let lower = initial.iter().copied().fold(c.ambient_c, f64::min);
        temps = match next {
            Ok(v) if v.iter().all(|&t| t >= lower && t < c.t_runaway_c) => v,
            _ => rise.iter().map(|r| c.ambient_c + r).collect(),
        };
        if temps.iter().any(|t| !t.is_finite()) {
            return Ok(runaway(Divergence, iteration));
        }
    }
    Ok(runaway(IterationLimit, c.max_iters))
}
