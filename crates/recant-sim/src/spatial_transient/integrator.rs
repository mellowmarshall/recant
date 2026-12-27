use super::trajectory::{ChannelSample, Energy, Trace};
use super::{TransientConfig, TransientResult, TransientStep};
use crate::spatial_cosim::links::{evaluate, tracking, wdm_config};
use crate::spatial_cosim::model::{positive, temperature};
use crate::spatial_cosim::solver::{IslandBudget, RunawayCause, local_power};
use crate::spatial_cosim::thermal::{Cholesky, ThermalNetwork};
use crate::spatial_cosim::{
    IslandNode, LinkKind, SpatialConfig, SpatialLinkChannel, SpatialSimTopology,
};

pub(crate) struct Drive {
    pub frequency: Vec<f64>,
    pub credit: Vec<f64>,
    pub parked: Vec<bool>,
}

struct System<'a> {
    topology: &'a SpatialSimTopology,
    cfg: &'a TransientConfig,
    net: ThermalNetwork,
    drive: Drive,
    nodes: Vec<IslandNode>,
    links: Vec<SpatialLinkChannel>,
    mass: Vec<f64>,
    implicit: Cholesky,
    roundoff: Vec<f64>,
}

struct Evaluation {
    islands: Vec<IslandBudget>,
    links: Vec<ChannelSample>,
    slopes: Vec<f64>,
    imbalance: Vec<f64>,
    norm: f64,
    resolved: bool,
}

impl<'a> System<'a> {
    fn new(
        topology: &'a SpatialSimTopology,
        cfg: &'a TransientConfig,
    ) -> Result<Self, &'static str> {
        let net = cfg.network(topology)?;
        let mass: Vec<_> = cfg.c_th_j_per_k.iter().map(|c| c / cfg.dt_s).collect();
        let mut a = net.matrix().to_vec();
        for (i, row) in a.iter_mut().enumerate() {
            row[i] += mass[i];
        }
        Ok(Self {
            topology,
            cfg,
            net,
            drive: Drive {
                frequency: vec![1.0; topology.islands.len()],
                credit: vec![1.0; topology.links.len()],
                parked: vec![false; topology.links.len()],
            },
            nodes: topology.islands.clone(),
            links: topology.links.clone(),
            mass,
            implicit: Cholesky::new(a)?,
            roundoff: vec![0.0; topology.islands.len()],
        })
    }

    fn supply(&self, i: usize) -> SpatialConfig {
        let mut c = self.topology.config;
        c.vdd_v *= self.drive.frequency[i];
        c
    }

    fn schedule(&mut self, time: f64) -> Result<(), &'static str> {
        for (i, node) in self.nodes.iter_mut().enumerate() {
            let nominal = &self.topology.islands[i];
            let scale = self.drive.frequency[i];
            node.frequency_hz = nominal.frequency_hz * scale;
            node.leak_ref_w = nominal.leak_ref_w * scale;
            let voltage = self.topology.config.vdd_v * scale;
            if !positive(node.frequency_hz * node.capacitance_f * voltage.powi(2)) {
                return Err("invalid scaled clock power");
            }
        }
        for (k, link) in self.links.iter_mut().enumerate() {
            let scale = self.cfg.link_duty[k].scale_at(time);
            link.words_per_sec =
                self.topology.links[k].words_per_sec * scale * self.drive.credit[k];
            if scale > 0.0 && !positive(link.bit_rate()) {
                return Err("invalid scaled payload rate");
            }
            if self.drive.parked[k] {
                link.words_per_sec = 0.0;
            }
            if link.words_per_sec > 0.0 && link.kind == LinkKind::OpticalWdm {
                wdm_config(link).validate()?;
            }
        }
        Ok(())
    }

    fn channels(
        &self,
        temps: &[f64],
        islands: &mut [IslandBudget],
        slopes: &mut [f64],
    ) -> Result<Vec<ChannelSample>, &'static str> {
        let mut samples = Vec::with_capacity(self.links.len());
        let c = &self.topology.config;
        for (k, &(i, j)) in self.net.endpoints.iter().enumerate() {
            let link = &self.links[k];
            let ends = [temps[i], temps[j]];
            let mut sample = ChannelSample {
                signal: None,
                heater_w: 0.0,
                shift_nm: 0.0,
            };
            let active = link.words_per_sec > 0.0;
            if link.kind == LinkKind::OpticalWdm {
                let cfg = wdm_config(link);
                for row in [i, j] {
                    let delta = temps[row] - c.t_ref_c;
                    sample.shift_nm = sample.shift_nm.max(cfg.dlambda_dt_nm_per_k * delta.abs());
                    if !active && !self.drive.parked[k] {
                        let (watts, slope) = tracking(&cfg, delta);
                        islands[row].links_w += watts;
                        slopes[row] += slope;
                        sample.heater_w += watts;
                    }
                }
                if !active && !self.drive.parked[k] {
                    islands[i].links_w += cfg.p_pump_opt_w / cfg.wall_plug_eff;
                }
            }
            if active {
                let nodes = [&self.nodes[i], &self.nodes[j]];
                let (budget, slope) = evaluate(link, nodes, ends, &self.supply(i))?;
                for (end, row) in [i, j].into_iter().enumerate() {
                    islands[row].links_w += budget.endpoint_w[end];
                    slopes[row] += slope[end];
                }
                sample.signal = Some(budget.signal);
                sample.heater_w = budget.heaters_w.iter().sum();
            }
            samples.push(sample);
        }
        Ok(samples)
    }

    /// Form −F directly, keeping C/dt times the local temperature increment
    /// separate from conductance times the rise above ambient.
    fn evaluate(
        &self,
        delta: &[f64],
        temps: &[f64],
        time: f64,
    ) -> Result<Evaluation, &'static str> {
        let c = &self.topology.config;
        let mut islands = Vec::with_capacity(temps.len());
        let mut slopes = Vec::with_capacity(temps.len());
        for (i, &t) in temps.iter().enumerate() {
            if !temperature(t) || !positive(c.copper(t)) {
                return Err("nonphysical Newton iterate");
            }
            let (mut p, slope) = local_power(&self.nodes[i], t, &self.supply(i))?;
            p.active_w *= self.cfg.island_duty[i].scale_at(time);
            islands.push(p);
            slopes.push(slope);
        }
        let links = self.channels(temps, &mut islands, &mut slopes)?;
        let mut imbalance = Vec::with_capacity(temps.len());
        let mut norm = 0.0_f64;
        let mut resolved = true;
        for (i, row) in self.net.matrix().iter().enumerate() {
            let power = islands[i].power_w();
            let storage = self.mass[i] * delta[i];
            let mut scale = power.abs() + storage.abs();
            let mut heat = 0.0;
            for (g, t) in row.iter().zip(temps) {
                let flux = g * (t - c.ambient_c);
                heat += flux;
                scale += flux.abs();
            }
            let residual = power - heat - storage;
            if !residual.is_finite() || !slopes[i].is_finite() {
                return Err("non-finite transient residual");
            }
            imbalance.push(residual);
            norm = norm.max(residual.abs());
            resolved &= residual.abs() <= 4.0 * f64::EPSILON * scale;
        }
        Ok(Evaluation {
            islands,
            links,
            slopes,
            imbalance,
            norm,
            resolved,
        })
    }

    fn energy(&self, delta: &[f64], p: &[IslandBudget]) -> Energy {
        let mut e = Energy::default();
        for (i, a) in p.iter().enumerate() {
            let sink = self.net.sink_w_per_k()[i] * (a.junction_c - self.topology.config.ambient_c);
            e.deposit(
                a.power_w() * self.cfg.dt_s,
                sink * self.cfg.dt_s,
                self.cfg.c_th_j_per_k[i] * delta[i],
            );
        }
        e
    }

    /// Solve for the increment so small stored energies survive rounding
    /// of absolute temperatures. Carry the rounding error to the next step.
    /// An indefinite Jacobian permits a damped Picard trial but never acceptance.
    fn step(&mut self, previous: &[f64], time: f64) -> Result<TransientStep, RunawayCause> {
        use RunawayCause::{Divergence, IterationLimit};
        let mut delta = vec![0.0; previous.len()];
        let mut at = self
            .evaluate(&delta, previous, time)
            .map_err(|_| Divergence)?;
        for iterations in 1..=self.cfg.max_iters {
            let mut j = self.net.matrix().to_vec();
            for (i, row) in j.iter_mut().enumerate() {
                row[i] += self.mass[i] - at.slopes[i];
            }
            let newton = Cholesky::new(j);
            let factor = newton.as_ref().unwrap_or(&self.implicit);
            let correction = factor.solve(&at.imbalance).map_err(|_| Divergence)?;
            if newton.is_ok()
                && (iterations > 1 || at.resolved)
                && correction.iter().all(|x| x.abs() <= self.cfg.tol_k)
            {
                let energy = self.energy(&delta, &at.islands);
                if energy.balanced() {
                    for (i, a) in at.islands.iter().enumerate() {
                        let change = delta[i] - self.roundoff[i];
                        self.roundoff[i] = (a.junction_c - previous[i]) - change;
                    }
                    return Ok(TransientStep {
                        time_s: time,
                        iterations,
                        islands: at.islands,
                        links: at.links,
                        energy,
                    });
                }
            }
            if iterations == self.cfg.max_iters {
                break;
            }
            let mut scale = 1.0;
            let mut trial = vec![0.0; previous.len()];
            let mut temps = vec![0.0; previous.len()];
            loop {
                for (i, t) in temps.iter_mut().enumerate() {
                    trial[i] = delta[i] + scale * correction[i];
                    *t = previous[i] + (trial[i] - self.roundoff[i]);
                }
                if let Ok(next) = self.evaluate(&trial, &temps, time)
                    && next.norm < at.norm
                {
                    delta = trial;
                    at = next;
                    break;
                }
                scale *= 0.5;
                if scale < f64::EPSILON {
                    return Err(if newton.is_err() {
                        Divergence
                    } else {
                        IterationLimit
                    });
                }
            }
        }
        Err(IterationLimit)
    }
}

/// Solve the transient with bounded memory independent of step count.
pub fn solve(
    topology: &SpatialSimTopology,
    cfg: &TransientConfig,
) -> Result<TransientResult, &'static str> {
    solve_with(topology, cfg, |_| {})
}

/// Stream accepted samples, including the first to reach the cutoff.
/// Time zero contributes to extrema and signoff, including active links,
/// but supplies no energy or callback. An initial cutoff skips evaluation.
/// Other initial evaluation failures return an error before stepping.
/// The onset time is exact on the specified backward Euler grid. No Newton
/// trial temperature contributes to signoff. An unresolved step stops the
/// run at its attempted endpoint and contributes no energy. Inspect
/// `runaway_cause` to distinguish this from a converged cutoff crossing.
pub fn solve_with(
    topology: &SpatialSimTopology,
    cfg: &TransientConfig,
    mut observe: impl FnMut(&TransientStep),
) -> Result<TransientResult, &'static str> {
    integrate(
        topology,
        cfg,
        cfg.t_runaway_c,
        |_, _, _| {},
        |_, s, _| {
            if s.time_s > 0.0 {
                observe(s);
            }
        },
    )
}

pub(crate) fn integrate(
    topology: &SpatialSimTopology,
    cfg: &TransientConfig,
    limit_c: f64,
    mut update: impl FnMut(&[f64], &[(usize, usize)], &mut Drive),
    mut observe: impl FnMut(&Drive, &TransientStep, Energy),
) -> Result<TransientResult, &'static str> {
    let mut system = System::new(topology, cfg)?;
    let mut trace = Trace::new(topology, cfg);
    let mut temps = cfg.t0_c.clone();
    let cutoff = |t: &[f64]| t.iter().any(|&x| x >= cfg.t_runaway_c.min(limit_c));
    if cutoff(&temps) {
        return trace.finish(Some((RunawayCause::Cutoff, 0.0)));
    }
    system.schedule(0.0)?;
    let initial = system.evaluate(&vec![0.0; temps.len()], &temps, 0.0)?;
    trace.observe(topology, &initial.islands, &initial.links);
    observe(
        &system.drive,
        &TransientStep {
            time_s: 0.0,
            iterations: 0,
            islands: initial.islands,
            links: initial.links,
            energy: Energy::default(),
        },
        trace.result.energy,
    );
    for k in 1..=cfg.steps {
        let time = k as f64 * cfg.dt_s;
        update(&temps, &system.net.endpoints, &mut system.drive);
        system.schedule(time)?;
        let sample = match system.step(&temps, time) {
            Ok(sample) => sample,
            Err(cause) => return trace.finish(Some((cause, time))),
        };
        for (t, a) in temps.iter_mut().zip(&sample.islands) {
            *t = a.junction_c;
        }
        trace.accept(sample.energy);
        if !trace.result.energy.balanced() {
            return Err("cumulative energy imbalance");
        }
        trace.observe(topology, &sample.islands, &sample.links);
        observe(&system.drive, &sample, trace.result.energy);
        if cutoff(&temps) {
            return trace.finish(Some((RunawayCause::Cutoff, time)));
        }
    }
    trace.finish(None)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::spatial_cosim::benchmarks::stacked_3d_hybrid_4island;
    use crate::spatial_transient::DutySchedule;

    #[test]
    fn exact_local_slopes_include_both_sides_of_trim_and_all_clocks() {
        let topology = stacked_3d_hybrid_4island();
        let mut cfg = TransientConfig::new(&topology, 1e-3, 1);
        for scale in [0.0, 0.75] {
            cfg.link_duty.fill(DutySchedule::Constant(scale));
            cfg.island_duty.fill(DutySchedule::Constant(scale));
            let mut system = System::new(&topology, &cfg).unwrap();
            system.schedule(cfg.dt_s).unwrap();
            let temps = [45.0, 15.0, 60.0, 80.0];
            let at = system.evaluate(&[0.0; 4], &temps, cfg.dt_s).unwrap();
            for i in 0..temps.len() {
                let sample = |delta| {
                    let mut varied = temps;
                    varied[i] += delta;
                    system
                        .evaluate(&[0.0; 4], &varied, cfg.dt_s)
                        .unwrap()
                        .islands
                };
                let plus = sample(0.001);
                let minus = sample(-0.001);
                for j in 0..temps.len() {
                    let centered = (plus[j].power_w() - minus[j].power_w()) / 0.002;
                    let expected = if i == j { at.slopes[i] } else { 0.0 };
                    assert!(
                        (centered - expected).abs() < 2e-12,
                        "{i} {j} {centered} {expected}"
                    );
                }
            }
        }
    }
}
