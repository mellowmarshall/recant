use super::GovernorPolicy;
use crate::spatial_cosim::SpatialSimTopology;
use crate::spatial_cosim::links::Signal;
use crate::spatial_transient::integrator::{Drive, integrate};
use crate::spatial_transient::trajectory::Energy;
use crate::spatial_transient::{TransientConfig, TransientResult, TransientStep};

/// Accepted interval with controls held constant throughout its Newton solve.
#[derive(Debug)]
pub struct GovernorStep<'a> {
    /// Right endpoint and step energy.
    pub sample: &'a TransientStep,
    /// Compensated integrals through this endpoint.
    pub cumulative: Energy,
    /// Frequency and supply fractions in island order.
    pub frequency: &'a [f64],
    /// FIFO fractions before parking, in channel order.
    pub credit: &'a [f64],
    /// WDM channels with zero payload, pump and heater power.
    pub parked: &'a [bool],
    /// Requested nominal island and link work units for this interval.
    pub requested: f64,
    /// Work units served after frequency, credit and parking limits.
    pub delivered: f64,
}

/// [I] UNCALIBRATED metrics. Each margin retains its own physical unit.
#[derive(Clone, Debug, PartialEq)]
pub struct GovernorResult {
    /// Thermal verdict, extrema and energy ledger.
    pub transient: TransientResult,
    /// Hottest initial or accepted junction in °C.
    pub peak_temp_c: f64,
    /// Lowest loaded Q, absent at an initial cutoff.
    pub min_clock_q: Option<f64>,
    /// Lowest active wire or bond margin in degrees.
    pub min_phase_deg: Option<f64>,
    /// Lowest active SerDes margin in dB.
    pub min_serial_db: Option<f64>,
    /// Lowest active WDM margin in dB.
    pub min_optical_db: Option<f64>,
    /// Served share of scheduled work, weighted by the fraction of time completed.
    pub delivered_work_fraction: f64,
    /// Fraction of accepted intervals with at least one limiting control.
    pub throttle_duty_fraction: f64,
    /// Fraction of accepted intervals with at least one parked WDM channel.
    pub park_duty_fraction: f64,
    /// Largest absolute cumulative energy imbalance in joules.
    pub max_cumulative_error_j: f64,
}

fn minimum(bound: &mut Option<f64>, value: f64) {
    *bound = Some(bound.map_or(value, |old| old.min(value)));
}

fn service(cfg: &TransientConfig, time: f64, drive: &Drive) -> (f64, f64) {
    let mut served = 0.0;
    let mut demand = 0.0;
    let links = drive
        .credit
        .iter()
        .zip(&drive.parked)
        .map(|(&credit, &parked)| if parked { 0.0 } else { credit });
    let rates = drive.frequency.iter().copied().chain(links);
    for (schedule, rate) in cfg.island_duty.iter().chain(&cfg.link_duty).zip(rates) {
        let weight = schedule.scale_at(time);
        served += weight * rate;
        demand += weight;
    }
    (demand, served)
}

fn run(
    topology: &SpatialSimTopology,
    cfg: &TransientConfig,
    policy: Option<&GovernorPolicy>,
    mut observe: impl FnMut(GovernorStep<'_>),
) -> Result<GovernorResult, &'static str> {
    if let Some(p) = policy {
        p.validate()?;
        if p.target_c <= topology.config.ambient_c || p.target_c >= cfg.t_runaway_c {
            return Err("governor target outside attainable temperature range");
        }
    }
    let mut q = None;
    let mut work = 0.0;
    let mut demand = 0.0;
    let mut throttled = 0;
    let mut parked = 0;
    let mut max_error = 0.0_f64;
    let transient = integrate(
        topology,
        cfg,
        policy.map_or(cfg.t_runaway_c, |p| p.cutoff_c),
        |temps, endpoints, drive| {
            if let Some(p) = policy {
                p.update(topology, temps, endpoints, drive);
            }
        },
        |drive, sample, cumulative| {
            for a in &sample.islands {
                minimum(&mut q, a.q);
            }
            if sample.time_s == 0.0 {
                return;
            }
            max_error = max_error.max(cumulative.error_j());
            let gated = drive.parked.contains(&true);
            parked += usize::from(gated);
            throttled += usize::from(
                gated
                    || drive
                        .frequency
                        .iter()
                        .chain(&drive.credit)
                        .any(|&s| s < 1.0),
            );
            let (requested, delivered) = service(cfg, sample.time_s, drive);
            work += delivered;
            demand += requested;
            observe(GovernorStep {
                sample,
                cumulative,
                frequency: &drive.frequency,
                credit: &drive.credit,
                parked: &drive.parked,
                requested,
                delivered,
            });
        },
    )?;
    if !demand.is_finite() {
        return Err("scheduled work overflow");
    }
    let completion = transient.completed_steps as f64 / cfg.steps as f64;
    let delivered_work_fraction = if demand > 0.0 {
        completion * (work / demand)
    } else {
        0.0
    };
    let mut phase = None;
    let mut serial = None;
    let mut optical = None;
    for signal in transient.links.iter().filter_map(|l| l.worst) {
        match signal {
            Signal::Synchronous { margin_deg, .. } => minimum(&mut phase, margin_deg),
            Signal::Serial { margin_db, .. } => minimum(&mut serial, margin_db),
            Signal::Optical { margin_db, .. } => minimum(&mut optical, margin_db),
        }
    }
    let accepted = transient.completed_steps.max(1) as f64;
    let peak_temp_c = transient
        .islands
        .iter()
        .map(|a| a.t_max_c)
        .fold(f64::NEG_INFINITY, f64::max);
    Ok(GovernorResult {
        transient,
        peak_temp_c,
        min_clock_q: q,
        min_phase_deg: phase,
        min_serial_db: serial,
        min_optical_db: optical,
        delivered_work_fraction,
        throttle_duty_fraction: throttled as f64 / accepted,
        park_duty_fraction: parked as f64 / accepted,
        max_cumulative_error_j: max_error,
    })
}

/// Run the original schedules at nominal voltage, frequency and credits.
pub fn open_loop(
    topology: &SpatialSimTopology,
    cfg: &TransientConfig,
) -> Result<GovernorResult, &'static str> {
    run(topology, cfg, None, |_| {})
}

/// Run closed loop with memory independent of the time horizon.
pub fn solve(
    topology: &SpatialSimTopology,
    cfg: &TransientConfig,
    policy: &GovernorPolicy,
) -> Result<GovernorResult, &'static str> {
    solve_with(topology, cfg, policy, |_| {})
}

/// Stream each accepted step. Voltage follows frequency at fixed reference
/// leakage current. The driver supplies the synchronous link voltage.
pub fn solve_with(
    topology: &SpatialSimTopology,
    cfg: &TransientConfig,
    policy: &GovernorPolicy,
    observe: impl FnMut(GovernorStep<'_>),
) -> Result<GovernorResult, &'static str> {
    run(topology, cfg, Some(policy), observe)
}
