//! [I] UNCALIBRATED resonant bursts, in SI units. Each bank starts at
//! its own rising midrail, delayed by kT/N. Integrating in that local
//! time coordinate keeps identical banks bit-for-bit symmetric.
//!
//! A fixed drive supplies the nominal resonant ESR drop at `drive_q`
//! (default 120). Each cycle a SplitMix64 timing error shifts the drive
//! and the requested crest handoff together. Tank state is continuous
//! across jitter changes. The synchronous load varies as
//! C₀(1 − m sin(2ωt)) with charge-conserving dV/dt = (I − V·dC/dt)/C
//! and signed load power +V²(dC/dt)/2. Integrate it independently of the
//! stored energy difference so the balance tests the integrator.

mod render;

use std::f64::consts::TAU;
use std::fmt;

use crate::splitmix::SplitMix64;
use crate::tank_sweep::ResonantClockConfig;

/// Fixed report schema for a transient burst.
pub const TANK_TRANSIENT_SCHEMA_VERSION: &str = "1.0.0";
/// Applies to every phase and aggregate figure.
pub const PROVENANCE: &str = "[I] UNCALIBRATED analytical resonant LC transient model";
/// Maximum periods in a burst.
pub const MAX_CYCLES: usize = 4096;
/// Bound work even for extremely small positive time steps.
pub const MAX_STEPS: usize = 16 * 1024 * 1024;

/// Successive phases lag by one Nth of a cycle.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ClockFamily {
    /// Four phases at 90 degree intervals.
    Lal2,
    /// Eight phases at 45 degree intervals.
    S2lal,
}

impl ClockFamily {
    /// Number of staggered resonators.
    pub const fn phases(self) -> usize {
        match self {
            Self::Lal2 => 4,
            Self::S2lal => 8,
        }
    }
}

/// Resonator and perturbation parameters for each bank.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct TankTransientConfig {
    /// Lag schedule.
    pub family: ClockFamily,
    /// Series inductance in henries.
    pub l_h: f64,
    /// Mean capacitance in farads.
    pub c_base_f: f64,
    /// Series resistance in ohms.
    pub r_esr_ohm: f64,
    /// Nominal drive quality factor setting the drive amplitude Vdd/(2·drive_q).
    pub drive_q: f64,
    /// Desired peak voltage.
    pub vdd_v: f64,
    /// Drive frequency in hertz.
    pub freq_hz: f64,
    /// Maximum RK4 step in seconds.
    pub dt_s: f64,
    /// Complete periods per phase.
    pub cycles: usize,
    /// Fractional capacitance modulation amplitude in [0, 0.5].
    pub load_modulation_frac: f64,
    /// Standard deviation of independent centered uniform edge offsets.
    pub jitter_rms_s: f64,
    /// Reproducible SplitMix64 seed.
    pub seed: u64,
}

impl Default for TankTransientConfig {
    fn default() -> Self {
        let nominal = ResonantClockConfig::s2lal_asap7_nominal(10.0e6);
        let freq_hz = nominal.nominal_frequency_hz;
        let c_base_f = nominal.tank_cap_f + nominal.nominal_load_f;
        let l_h = 1.0 / ((TAU * freq_hz).powi(2) * c_base_f);
        Self {
            family: ClockFamily::Lal2,
            l_h,
            c_base_f,
            r_esr_ohm: (l_h / c_base_f).sqrt() / nominal.q_tank,
            drive_q: nominal.q_tank,
            vdd_v: nominal.vdd_v,
            freq_hz,
            dt_s: freq_hz.recip() / 256.0,
            cycles: 8,
            load_modulation_frac: 0.0,
            jitter_rms_s: 0.0,
            seed: 0,
        }
    }
}

/// Errors returned before any partial report can escape.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TankTransientError {
    /// Non-finite or out-of-range physical input.
    InvalidParameter,
    /// Burst length outside 1..=MAX_CYCLES.
    InvalidCycles,
    /// Step exceeds a drive, natural-frequency, resistive or modulation bound.
    UnstableTimeStep,
    /// Total requested phase steps exceed MAX_STEPS.
    TooManySteps,
    /// An intermediate or derived quantity is unrepresentable.
    NumericOverflow,
}

impl fmt::Display for TankTransientError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "invalid tank transient ({self:?})")
    }
}

impl std::error::Error for TankTransientError {}

impl TankTransientConfig {
    fn half_slot(&self) -> f64 {
        self.freq_hz.recip() / (2 * self.family.phases()) as f64
    }

    /// Validate all bounds before integration.
    pub fn validate(&self) -> Result<(), TankTransientError> {
        use TankTransientError::*;
        let period = self.freq_hz.recip();
        let primary = [
            self.l_h,
            self.c_base_f,
            self.r_esr_ohm,
            self.drive_q,
            self.vdd_v,
            self.freq_hz,
            self.dt_s,
        ];
        if !primary.iter().all(|x| x.is_finite() && *x > 0.0)
            || !(0.0..=0.5).contains(&self.load_modulation_frac)
            || !(0.0..self.half_slot()).contains(&self.jitter_rms_s)
        {
            return Err(InvalidParameter);
        }
        if !(1..=MAX_CYCLES).contains(&self.cycles) {
            return Err(InvalidCycles);
        }
        let c_min = self.c_base_f * (1.0 - self.load_modulation_frac);
        let natural = (self.l_h * c_min).sqrt();
        if !(period * (self.cycles + 1) as f64).is_finite()
            || !natural.is_finite()
            || !(2.0 * TAU * self.freq_hz).is_finite()
        {
            return Err(NumericOverflow);
        }
        let mod_step = self.dt_s
            * (2.0 * TAU * self.freq_hz * self.load_modulation_frac
                / (1.0 - self.load_modulation_frac));
        let damp_step = self.dt_s * self.r_esr_ohm / self.l_h + mod_step;
        if self.dt_s > period / 64.0
            || self.dt_s > 0.1 * natural
            || mod_step > 2.0
            || !(0.0..=2.0).contains(&damp_step)
        {
            return Err(UnstableTimeStep);
        }
        if (period / self.dt_s).ceil() > (MAX_STEPS / self.family.phases() / self.cycles) as f64 {
            return Err(TooManySteps);
        }
        Ok(())
    }
}

/// [I] UNCALIBRATED energy ledger and margins for one phase or the burst.
#[derive(Clone, Copy, Debug, PartialEq, Default)]
pub struct TankMetrics {
    /// Initial magnetic and electric energy, joules.
    pub stored_start_j: f64,
    /// Final magnetic and electric energy, joules.
    pub stored_end_j: f64,
    /// Integral of drive voltage times current, joules.
    pub drive_input_j: f64,
    /// Integral of series resistance times current squared, joules.
    pub esr_loss_j: f64,
    /// Net energy delivered to the modulated load, negative for return.
    pub load_dissipation_j: f64,
    /// Absolute balance residual divided by the larger gross energy flow.
    pub energy_balance_rel_err: f64,
    /// Largest positive shortfall from Vdd at a requested crest.
    pub peak_voltage_droop_v: f64,
    /// Recovery relative to cycled C₀(Vmax − Vmin)² swing using nonnegative
    /// load loss; zero on collapsed swing or net parametric gain.
    pub effective_eta: f64,
    /// Series Q at the natural frequency.
    pub unloaded_q: f64,
    /// Passive loaded Q with nonnegative load loss; zero on net parametric gain.
    pub loaded_q: f64,
    /// Largest absolute timing error relative to the preceding phase.
    pub max_phase_skew_s: f64,
    /// Every observed adjacent edge spacing stays within half a slot.
    pub jitter_margin_ok: bool,
}

impl TankMetrics {
    fn finish(
        &mut self,
        cfg: &TankTransientConfig,
        cycled_energy_j: f64,
    ) -> Result<(), TankTransientError> {
        let incoming = self.stored_start_j + self.drive_input_j;
        let net_loss = self.esr_loss_j + self.load_dissipation_j;
        let outgoing = self.stored_end_j + net_loss;
        let gross = (self.stored_start_j + self.drive_input_j.abs())
            .max(self.stored_end_j + self.esr_loss_j + self.load_dissipation_j.abs());
        self.energy_balance_rel_err = (incoming - outgoing).abs() / gross;
        self.unloaded_q = (cfg.l_h / cfg.c_base_f).sqrt() / cfg.r_esr_ohm;
        let dissipative_loss = self.esr_loss_j + self.load_dissipation_j.max(0.0);
        let parametric_runaway = net_loss <= 0.0;
        self.effective_eta = if parametric_runaway || cycled_energy_j <= 0.0 {
            0.0
        } else {
            (1.0 - dissipative_loss / cycled_energy_j).clamp(0.0, 1.0)
        };
        self.loaded_q = if parametric_runaway {
            0.0
        } else {
            self.unloaded_q * (self.esr_loss_j / dissipative_loss)
        };
        self.jitter_margin_ok = self.max_phase_skew_s < cfg.half_slot();
        if ![gross, self.stored_start_j, self.esr_loss_j, self.unloaded_q]
            .iter()
            .all(|x| x.is_finite() && *x > 0.0)
            || ![
                cycled_energy_j,
                self.energy_balance_rel_err,
                self.effective_eta,
                self.loaded_q,
                self.peak_voltage_droop_v,
                self.max_phase_skew_s,
            ]
            .iter()
            .all(|x| x.is_finite() && *x >= 0.0)
            || (!parametric_runaway && self.loaded_q <= 0.0)
        {
            return Err(TankTransientError::NumericOverflow);
        }
        Ok(())
    }
}

/// One delayed phase and its measured handoff margins.
#[derive(Clone, Debug, PartialEq)]
pub struct PhaseTransient {
    /// Nominal delay relative to phase zero, seconds.
    pub lag_s: f64,
    /// Absolute time of the first jittered crest request, seconds.
    pub first_handoff_s: f64,
    /// Full-burst figures for this phase.
    pub metrics: TankMetrics,
}

/// [I] UNCALIBRATED transient figures in lag order.
#[derive(Clone, Debug, PartialEq)]
pub struct TankTransientReport {
    /// Reproducible input parameters.
    pub config: TankTransientConfig,
    /// Uniform whole-period subdivision, rounded up from T/dt.
    pub steps_per_cycle: usize,
    /// Index k corresponds to phase k.
    pub phases: Vec<PhaseTransient>,
    /// Summed joules, recomputed ratios and worst-case margins.
    pub overall: TankMetrics,
}

#[derive(Clone, Copy)]
struct State {
    v: f64,
    i: f64,
    drive: f64,
    esr: f64,
    load: f64,
}

impl State {
    fn advance(self, slope: Self, h: f64) -> Self {
        Self {
            v: self.v + h * slope.v,
            i: self.i + h * slope.i,
            drive: self.drive + h * slope.drive,
            esr: self.esr + h * slope.esr,
            load: self.load + h * slope.load,
        }
    }

    fn stored(self, c: &TankTransientConfig) -> f64 {
        0.5 * (c.l_h * self.i.powi(2) + c.c_base_f * self.v.powi(2))
    }
}

impl TankTransientConfig {
    fn slope(&self, t: f64, x: State, jitter: f64) -> State {
        let w = TAU * self.freq_hz;
        let (s, c) = (2.0 * w * t).sin_cos();
        let cap = self.c_base_f * (1.0 - self.load_modulation_frac * s);
        let dc = -self.c_base_f * self.load_modulation_frac * 2.0 * w * c;
        let drive = 0.5 * self.vdd_v * (1.0 + (w * (t - jitter)).cos() / self.drive_q);
        State {
            v: (x.i - dc * x.v) / cap,
            i: (drive - x.v - self.r_esr_ohm * x.i) / self.l_h,
            drive: drive * x.i,
            esr: self.r_esr_ohm * x.i.powi(2),
            load: 0.5 * dc * x.v.powi(2),
        }
    }

    fn rk4(&self, t: f64, x: State, h: f64, jitter: f64) -> State {
        let mid = t + h / 2.0;
        let a = self.slope(t, x, jitter);
        let b = self.slope(mid, x.advance(a, h / 2.0), jitter);
        let c = self.slope(mid, x.advance(b, h / 2.0), jitter);
        let d = self.slope(t + h, x.advance(c, h), jitter);
        x.advance(a, h / 6.0)
            .advance(b, h / 3.0)
            .advance(c, h / 3.0)
            .advance(d, h / 6.0)
    }
}

/// Integrate one burst, retaining only state and ledgers for the N phases.
pub fn simulate_tank_transient(
    cfg: &TankTransientConfig,
) -> Result<TankTransientReport, TankTransientError> {
    simulate_with_samples(cfg, |_| {})
}

/// [I] UNCALIBRATED state at the beginning of one RK4 step.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct TankSample {
    /// Zero-based phase index.
    pub phase: usize,
    /// Zero-based local period.
    pub cycle: usize,
    /// Absolute physical time, including the phase lag.
    pub time_s: f64,
    /// Perturbation of this cycle's drive and handoff relative to nominal timing.
    pub jitter_s: f64,
    /// Tank voltage in volts.
    pub voltage_v: f64,
    /// Inductor current in amperes.
    pub current_a: f64,
}

/// Stream the waveform without allocating a burst-sized trace. Samples
/// arrive in cycle, phase, then step order. Discard them on numerical failure.
pub fn simulate_with_samples(
    cfg: &TankTransientConfig,
    mut observe: impl FnMut(TankSample),
) -> Result<TankTransientReport, TankTransientError> {
    cfg.validate()?;
    let period = cfg.freq_hz.recip();
    let steps = (period / cfg.dt_s).ceil() as usize;
    let h = period / steps as f64;
    let n = cfg.family.phases();
    let initial = State {
        v: cfg.vdd_v / 2.0,
        i: TAU * cfg.freq_hz * cfg.c_base_f * (cfg.vdd_v / 2.0),
        drive: 0.0,
        esr: 0.0,
        load: 0.0,
    };
    let mut states = vec![initial; n];
    let mut cycled = vec![0.0_f64; n];
    let mut phases: Vec<_> = (0..n)
        .map(|k| PhaseTransient {
            lag_s: k as f64 * (period / n as f64),
            first_handoff_s: 0.0,
            metrics: TankMetrics::default(),
        })
        .collect();
    let mut rng = SplitMix64(cfg.seed);
    let mut previous = None::<f64>;
    for cycle in 0..cfg.cycles {
        for (k, (phase, x)) in phases.iter_mut().zip(&mut states).enumerate() {
            let jitter = rng.offset(cfg.jitter_rms_s);
            let crest = period * 0.25 + jitter;
            if cycle == 0 {
                phase.first_handoff_s = phase.lag_s + crest;
            }
            let m = &mut phase.metrics;
            if let Some(prev) = previous {
                m.max_phase_skew_s = m.max_phase_skew_s.max((jitter - prev).abs());
            }
            previous = Some(jitter);
            let mut v_min = x.v;
            let mut v_max = x.v;
            for step in 0..steps {
                let t = step as f64 * h;
                if !x.v.is_finite() || !x.i.is_finite() {
                    return Err(TankTransientError::NumericOverflow);
                }
                observe(TankSample {
                    phase: k,
                    cycle,
                    time_s: cycle as f64 * period + phase.lag_s + t,
                    jitter_s: jitter,
                    voltage_v: x.v,
                    current_a: x.i,
                });
                if t <= crest && crest < (step + 1) as f64 * h {
                    let sample = cfg.rk4(t, *x, crest - t, jitter);
                    if !sample.v.is_finite() {
                        return Err(TankTransientError::NumericOverflow);
                    }
                    v_min = v_min.min(sample.v);
                    v_max = v_max.max(sample.v);
                    m.peak_voltage_droop_v = m.peak_voltage_droop_v.max(cfg.vdd_v - sample.v);
                }
                *x = cfg.rk4(t, *x, h, jitter);
                if !x.v.is_finite() || !x.i.is_finite() {
                    return Err(TankTransientError::NumericOverflow);
                }
                v_min = v_min.min(x.v);
                v_max = v_max.max(x.v);
            }
            cycled[k] += cfg.c_base_f * (v_max - v_min).powi(2);
        }
    }
    let mut total = TankMetrics::default();
    let mut total_cycled = 0.0;
    for ((phase, x), phase_cycled) in phases.iter_mut().zip(states).zip(cycled) {
        let m = &mut phase.metrics;
        m.stored_start_j = initial.stored(cfg);
        m.stored_end_j = x.stored(cfg);
        m.drive_input_j = x.drive;
        m.esr_loss_j = x.esr;
        m.load_dissipation_j = x.load;
        m.finish(cfg, phase_cycled)?;
        total.stored_start_j += m.stored_start_j;
        total.stored_end_j += m.stored_end_j;
        total.drive_input_j += m.drive_input_j;
        total.esr_loss_j += m.esr_loss_j;
        total.load_dissipation_j += m.load_dissipation_j;
        total.peak_voltage_droop_v = total.peak_voltage_droop_v.max(m.peak_voltage_droop_v);
        total.max_phase_skew_s = total.max_phase_skew_s.max(m.max_phase_skew_s);
        total_cycled += phase_cycled;
    }
    total.finish(cfg, total_cycled)?;
    Ok(TankTransientReport {
        config: *cfg,
        steps_per_cycle: steps,
        phases,
        overall: total,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn collapsed_swing_reports_zero_recovery() {
        let cfg = TankTransientConfig::default();
        let mut m = TankMetrics {
            stored_start_j: 1.0,
            stored_end_j: 0.5,
            drive_input_j: 0.0,
            esr_loss_j: 0.5,
            load_dissipation_j: 0.0,
            ..Default::default()
        };
        m.finish(&cfg, 0.0).unwrap();
        assert_eq!(m.effective_eta, 0.0);
        assert!(m.loaded_q > 0.0);
    }
}
