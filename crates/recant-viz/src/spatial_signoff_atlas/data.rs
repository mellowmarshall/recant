use super::{MAX_ROWS, SAMPLES, SignoffAtlasError as Error};
use crate::panel::{BADGE, label};
use recant_energy::spatial_reliability::{self as energy, cryo};
use recant_engine::{
    spatial_fabric::SpatialLinkKind,
    spatial_thermal::{self as engine, Depth, Verdict},
};
use recant_sim::spatial_transient::{self as transient, TransientVerdict};
use recant_spice::schedule_signoff::{self as spice, ScheduleKind};
use std::collections::{BTreeMap, BTreeSet};

#[doc = "One nominal forward GALS run at a specific credit depth."]
#[derive(Clone, Debug)]
pub struct Thermal {
    #[doc = "Workload identifier."]
    pub workload: String,
    #[doc = "Timed link technology."]
    pub fabric: SpatialLinkKind,
    #[doc = "FIFO capacity policy."]
    pub depth: Depth,
    #[doc = "Blocked sends."]
    pub send_stalls: u64,
    #[doc = "Blocked receives."]
    pub recv_stalls: u64,
    #[doc = "Aggregate physical traffic rate."]
    pub bit_rate_bps: f64,
    #[doc = "Mean fraction of the makespan spent issuing."]
    pub active: f64,
    #[doc = "Mean fraction of the makespan spent blocked."]
    pub stalled: f64,
    #[doc = "Hottest coupled junction in degrees Celsius."]
    pub peak_c: f64,
    #[doc = "Coupled energy-delay product in joule seconds."]
    pub edp_j_s: f64,
    #[doc = "Primary physical verdict."]
    pub verdict: Verdict,
}

#[doc = "Device and interconnect screening on the same nominal trajectory."]
#[derive(Clone, Debug)]
pub struct Aging {
    #[doc = "Scenario label."]
    pub name: String,
    #[doc = "Maximum combined NBTI and HCI shift in volts."]
    pub shift_v: f64,
    #[doc = "Shortest mean time to failure across channels."]
    pub mttf_years: f64,
    #[doc = "Peak junction temperature including any accepted runaway prefix."]
    pub peak_c: f64,
    #[doc = "Absolute solver cutoff in degrees Celsius."]
    pub cutoff_c: f64,
    #[doc = "Initial nominal transient verdict."]
    pub bol: TransientVerdict,
    #[doc = "Aged replay verdict, absent on initial failure."]
    pub eol: Option<TransientVerdict>,
    #[doc = "Initial paired passes."]
    pub bol_pass: usize,
    #[doc = "Surviving paired passes."]
    pub eol_pass: usize,
}

#[doc = "Isothermal operating point without refrigeration costs."]
#[derive(Clone, Debug)]
pub struct Cryo {
    #[doc = "Ambient temperature in kelvin."]
    pub temperature_k: f64,
    #[doc = "Optimum frequency in hertz."]
    pub f_opt_hz: f64,
    #[doc = "Minimum energy per word in joules."]
    pub min_energy_j: f64,
    #[doc = "Retuned tank quality factor."]
    pub tank_q: f64,
}

#[doc = "Analytical estimates from a validated schedule deck."]
#[derive(Clone, Copy, Debug)]
pub struct Load {
    #[doc = "Supply current peak-to-average ripple ratio."]
    pub papr: f64,
    #[doc = "Population variance of phase loads in squared farads."]
    pub variance_f2: f64,
}

#[doc = "Two candidate schedules for one placed benchmark."]
#[derive(Clone, Debug)]
pub struct Schedule {
    #[doc = "Benchmark identifier."]
    pub name: String,
    #[doc = "Original phase load distribution."]
    pub unbalanced: Load,
    #[doc = "Phase-balanced distribution."]
    pub phase_balanced: Load,
}

#[doc = "Editable inputs. Each domain has its own benchmark identities."]
#[derive(Clone, Debug)]
pub struct Telemetry {
    #[doc = "Nominal depth sweeps."]
    pub thermal: Vec<Thermal>,
    #[doc = "Common exposure duration."]
    pub mission_years: f64,
    #[doc = "Number of paired draws per scenario."]
    pub samples: usize,
    #[doc = "Transient aging projections."]
    pub aging: Vec<Aging>,
    #[doc = "Ambient operating points."]
    pub cryo: Vec<Cryo>,
    #[doc = "Candidate comparisons."]
    pub schedules: Vec<Schedule>,
}

fn thermal() -> Result<Vec<Thermal>, Error> {
    engine::run_suite()
        .map_err(Error::Model)?
        .rows
        .into_iter()
        .map(|r| {
            let a = r.activity;
            let m = r.signoff.metrics.ok_or(Error::Empty("equilibrium"))?;
            let stalled = a.islands.iter().map(|d| d.stalled).sum::<f64>() / a.islands.len() as f64;
            Ok(Thermal {
                workload: r.workload.into(),
                fabric: r.fabric,
                depth: r.depth,
                send_stalls: a.run.total_send_stalls,
                recv_stalls: a.run.total_recv_stalls,
                bit_rate_bps: a.bit_rate_bps(),
                active: a.mean_duty(),
                stalled,
                peak_c: m.peak_temp_c,
                edp_j_s: m.edp_j_s,
                verdict: r.signoff.verdict,
            })
        })
        .collect()
}

fn aging(report: energy::Report) -> Result<Vec<Aging>, Error> {
    let cases = transient::benchmarks::canonical();
    if cases.len() != report.scenarios.len() {
        return Err(Error::Invalid("aging suite"));
    }
    report
        .scenarios
        .into_iter()
        .zip(cases)
        .map(|(s, (name, topology, cfg))| {
            let run = transient::solve(&topology, &cfg).map_err(|e| Error::Model(e.into()))?;
            let p = s.nominal;
            if s.name != name
                || s.samples != SAMPLES
                || p.bol != run.verdict
                || p.steps != run.completed_steps
            {
                return Err(Error::Invalid("aging trajectory"));
            }
            for d in &p.devices {
                finite("device shift", &[d.aging.delta_vth_v()])?;
            }
            for l in &p.links {
                positive("channel lifetime", &[l.mttf_years])?;
            }
            for i in &run.islands {
                positive("junction", &[i.t_max_c])?;
            }
            let shift_v = p
                .devices
                .iter()
                .map(|d| d.aging.delta_vth_v())
                .reduce(f64::max);
            let mttf_years = p.links.iter().map(|l| l.mttf_years).reduce(f64::min);
            let peak_c = run.islands.iter().map(|i| i.t_max_c).reduce(f64::max);
            Ok(Aging {
                name: s.name,
                shift_v: shift_v.ok_or(Error::Empty("devices"))?,
                mttf_years: mttf_years.ok_or(Error::Empty("links"))?,
                peak_c: peak_c.ok_or(Error::Empty("junctions"))?,
                cutoff_c: cfg.t_runaway_c,
                bol: p.bol,
                eol: p.eol,
                bol_pass: s.bol_pass,
                eol_pass: s.eol_pass,
            })
        })
        .collect()
}

fn schedules() -> Result<Vec<Schedule>, Error> {
    let suite = spice::run_suite_analytical(&spice::canonical_benchmarks())
        .map_err(|e| Error::Model(e.to_string()))?;
    if suite.spice_executed || suite.analytical_provenance != BADGE {
        return Err(Error::Invalid("schedule provenance"));
    }
    suite
        .benchmarks
        .into_iter()
        .map(|b| {
            let load = |kind| {
                let candidate = b
                    .candidates
                    .iter()
                    .find(|c| c.kind == kind)
                    .ok_or(Error::Empty("candidate"))?;
                let m = &candidate.analytical;
                if candidate.spice.is_some() || m.provenance != BADGE {
                    return Err(Error::Invalid("candidate provenance"));
                }
                Ok(Load {
                    papr: m.analytical_ripple_papr,
                    variance_f2: m.phase_load_variance_f2,
                })
            };
            Ok(Schedule {
                name: b.benchmark_id,
                unbalanced: load(ScheduleKind::Unbalanced)?,
                phase_balanced: load(ScheduleKind::PhaseBalanced)?,
            })
        })
        .collect()
}

pub(super) fn capture() -> Result<Telemetry, Error> {
    let report = energy::suite(Default::default(), SAMPLES).map_err(Error::Model)?;
    let mut cryo = Vec::new();
    for k in [300.0, 77.0, 4.0] {
        let r = cryo::regime(k).map_err(Error::Model)?;
        cryo.push(Cryo {
            temperature_k: r.temperature_k,
            f_opt_hz: r.f_opt_hz,
            min_energy_j: r.min_energy_j,
            tank_q: r.tank_q,
        });
    }
    let mut data = Telemetry {
        thermal: thermal()?,
        mission_years: report.mission.mission_years,
        samples: SAMPLES,
        aging: aging(report)?,
        cryo,
        schedules: schedules()?,
    };
    data.validate_and_order()?;
    Ok(data)
}

fn finite(field: &'static str, values: &[f64]) -> Result<(), Error> {
    if values.iter().any(|v| !v.is_finite()) {
        return Err(Error::NonFinite(field));
    }
    Ok(())
}

fn positive(field: &'static str, values: &[f64]) -> Result<(), Error> {
    finite(field, values)?;
    if values.iter().any(|&v| v <= 0.0) {
        return Err(Error::Invalid(field));
    }
    Ok(())
}

fn unique<'a>(names: impl Iterator<Item = &'a str>, field: &'static str) -> Result<(), Error> {
    let mut seen = BTreeSet::new();
    for name in names {
        if label(name, field).is_err() || !seen.insert(name) {
            return Err(Error::Invalid(field));
        }
    }
    Ok(())
}

impl Telemetry {
    fn ratios(&self) -> Result<Vec<f64>, Error> {
        let mut full = BTreeMap::new();
        let mut keys = BTreeSet::new();
        for r in &self.thermal {
            let key = (&r.workload, r.fabric);
            if !keys.insert((key, r.depth.key())) {
                return Err(Error::Invalid("FIFO identity"));
            }
            positive("thermal", &[r.peak_c, r.edp_j_s, r.bit_rate_bps])?;
            finite("duty", &[r.active, r.stalled])?;
            if !(0.0..=1.0).contains(&r.active)
                || !(0.0..=1.0).contains(&r.stalled)
                || r.active + r.stalled > 1.0 + 1e-12
                || r.verdict == Verdict::Runaway
            {
                return Err(Error::Invalid("nominal activity"));
            }
            if r.depth == Depth::Full {
                full.insert(key, r.edp_j_s);
            }
        }
        self.thermal
            .iter()
            .map(|r| {
                let baseline = full
                    .get(&(&r.workload, r.fabric))
                    .ok_or(Error::Empty("full depth"))?;
                let ratio = r.edp_j_s / baseline;
                positive("EDP ratio", &[ratio])?;
                Ok(ratio)
            })
            .collect()
    }

    pub(super) fn validate_and_order(&mut self) -> Result<Vec<f64>, Error> {
        let sizes = [
            ("thermal", self.thermal.len()),
            ("aging", self.aging.len()),
            ("cryo", self.cryo.len()),
            ("schedule", self.schedules.len()),
        ];
        let count = sizes.iter().map(|(_, len)| len).sum();
        if count > MAX_ROWS {
            return Err(Error::TooManyRows(count));
        }
        for (field, size) in sizes {
            if size == 0 {
                return Err(Error::Empty(field));
            }
        }
        unique(self.aging.iter().map(|a| a.name.as_str()), "aging name")?;
        unique(
            self.schedules.iter().map(|s| s.name.as_str()),
            "schedule name",
        )?;
        positive("mission", &[self.mission_years])?;
        for a in &self.aging {
            positive("aging", &[a.peak_c, a.cutoff_c, a.mttf_years])?;
            finite("shift", &[a.shift_v])?;
            if a.shift_v < 0.0
                || !(1..=recant_energy::spatial_yield::sobol::MAX_SAMPLES).contains(&self.samples)
                || a.bol_pass > self.samples
                || a.eol_pass > a.bol_pass
                || a.eol.is_some() != (a.bol == TransientVerdict::Pass)
            {
                return Err(Error::Invalid("aging projection"));
            }
            for verdict in [Some(a.bol), a.eol].into_iter().flatten() {
                if let TransientVerdict::ThermalRunaway { onset_ms } = verdict {
                    positive("onset", &[onset_ms])?;
                }
            }
        }
        for c in &self.cryo {
            positive(
                "cryo",
                &[c.temperature_k, c.f_opt_hz, c.min_energy_j, c.tank_q],
            )?;
        }
        for s in &self.schedules {
            for l in [s.unbalanced, s.phase_balanced] {
                positive("PAPR", &[l.papr])?;
                finite("variance", &[l.variance_f2])?;
                if l.variance_f2 < 0.0 {
                    return Err(Error::Invalid("variance"));
                }
            }
        }
        self.aging.sort_by(|a, b| a.name.cmp(&b.name));
        self.schedules.sort_by(|a, b| a.name.cmp(&b.name));
        self.cryo
            .sort_by(|a, b| b.temperature_k.total_cmp(&a.temperature_k));
        if self
            .cryo
            .windows(2)
            .any(|w| w[0].temperature_k == w[1].temperature_k)
        {
            return Err(Error::Invalid("duplicate temperature"));
        }
        for r in &self.thermal {
            label(&r.workload, "workload").map_err(|_| Error::Invalid("workload"))?;
        }
        self.thermal.sort_by(|a, b| {
            (&a.workload, a.fabric, a.depth.key()).cmp(&(&b.workload, b.fabric, b.depth.key()))
        });
        self.ratios()
    }
}
