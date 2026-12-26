//! Process/voltage/temperature corner definitions and log-spaced DVFS sweep configuration.

use recant_sim::presets::ASAP7;

use crate::dvfs::model;
use crate::dvfs::{
    DvfsError, MAX_DVFS_POINTS, MAX_FREQ_HZ, MAX_RC_TIME_CONST_S, MAX_TANK_Q, MAX_TEMP_K,
    MAX_VDD_V, MIN_TEMP_K, MIN_VDD_V, STAGE2_ANCHOR_TANK_Q, STAGE2_ANCHOR_TEMP_K,
};

/// Semiconductor manufacturing process corner.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum ProcessCorner {
    /// Typical-Typical nominal silicon corner.
    Tt,
    /// Slow-Slow corner (higher on-resistance, lower subthreshold leakage).
    Ss,
    /// Fast-Fast corner (lower on-resistance, higher subthreshold leakage).
    Ff,
}

impl ProcessCorner {
    /// Canonical lowercase key used in JSON output.
    pub const fn key(self) -> &'static str {
        match self {
            Self::Tt => "tt",
            Self::Ss => "ss",
            Self::Ff => "ff",
        }
    }

    /// Uppercase corner label used in Markdown tables.
    pub const fn label(self) -> &'static str {
        match self {
            Self::Tt => "TT",
            Self::Ss => "SS",
            Self::Ff => "FF",
        }
    }
}

/// Single PVT + tank operating corner for DVFS energy-envelope sweeps.
#[derive(Debug, Clone, PartialEq)]
pub struct DvfsCorner {
    /// Stable lowercase corner identifier.
    pub id: String,
    /// Human-readable corner title for Markdown tables.
    pub label: String,
    /// Silicon process corner (`Tt`, `Ss`, or `Ff`).
    pub process: ProcessCorner,
    /// Supply / power-clock peak-to-peak voltage swing, volts.
    pub vdd_v: f64,
    /// Junction operating temperature, kelvin.
    pub temperature_k: f64,
    /// Unloaded resonant LC tank quality factor `Q`.
    pub tank_q: f64,
    /// Optional explicit stage RC time constant in seconds; `None` derives from the ASAP7 anchor.
    pub rc_time_const_s: Option<f64>,
}

impl DvfsCorner {
    /// Exact stage-2 gate-closed calibration anchor (`TT`, `0.70 V`, `298.15 K`, `Q = 120`).
    pub fn stage2_anchor() -> Self {
        Self {
            id: "stage2_tt_298k_0p70v".into(),
            label: "Stage-2 Anchor (TT 298.15 K, 0.70 V, Q=120)".into(),
            process: ProcessCorner::Tt,
            vdd_v: ASAP7.vdd_nominal_v,
            temperature_k: STAGE2_ANCHOR_TEMP_K,
            tank_q: STAGE2_ANCHOR_TANK_Q,
            rc_time_const_s: None,
        }
    }

    /// Cryogenic liquid-nitrogen projection (`TT`, `0.55 V`, `77 K`, `Q = 250`, `[I]`).
    pub fn cryo_77k() -> Self {
        Self {
            id: "cryo_77k_tt_0p55v".into(),
            label: "Cryo 77 K (TT, 0.55 V, Q=250) [I]".into(),
            process: ProcessCorner::Tt,
            vdd_v: 0.55,
            temperature_k: 77.0,
            tank_q: 250.0,
            rc_time_const_s: None,
        }
    }

    /// Cold industrial projection (`TT`, `0.70 V`, `240 K`, `Q = 140`, `[I]`).
    pub fn cold_240k() -> Self {
        Self {
            id: "cold_240k_tt_0p70v".into(),
            label: "Cold 240 K (TT, 0.70 V, Q=140) [I]".into(),
            process: ProcessCorner::Tt,
            vdd_v: ASAP7.vdd_nominal_v,
            temperature_k: 240.0,
            tank_q: 140.0,
            rc_time_const_s: None,
        }
    }

    /// Room-temperature `300 K` nominal projection (`TT`, `0.70 V`, `300 K`, `Q = 120`, `[I]`).
    pub fn room_300k_tt() -> Self {
        Self {
            id: "room_300k_tt_0p70v".into(),
            label: "Room 300 K (TT, 0.70 V, Q=120) [I]".into(),
            process: ProcessCorner::Tt,
            vdd_v: ASAP7.vdd_nominal_v,
            temperature_k: 300.0,
            tank_q: STAGE2_ANCHOR_TANK_Q,
            rc_time_const_s: None,
        }
    }

    /// Low-voltage `300 K` projection (`TT`, `0.55 V`, `300 K`, `Q = 120`, `[I]`).
    pub fn low_v_300k_tt() -> Self {
        Self {
            id: "lowv_300k_tt_0p55v".into(),
            label: "Low-V 300 K (TT, 0.55 V, Q=120) [I]".into(),
            process: ProcessCorner::Tt,
            vdd_v: 0.55,
            temperature_k: 300.0,
            tank_q: STAGE2_ANCHOR_TANK_Q,
            rc_time_const_s: None,
        }
    }

    /// Hot fast-corner `358.15 K` (85 C) projection (`FF`, `0.75 V`, `Q = 100`, `[I]`).
    pub fn hot_358k_ff() -> Self {
        Self {
            id: "hot_358k_ff_0p75v".into(),
            label: "Hot 358 K (FF, 0.75 V, Q=100) [I]".into(),
            process: ProcessCorner::Ff,
            vdd_v: 0.75,
            temperature_k: 358.15,
            tank_q: 100.0,
            rc_time_const_s: None,
        }
    }

    /// Extreme-heat slow-corner `398.15 K` (125 C) projection (`SS`, `0.70 V`, `Q = 120`, `[I]`).
    pub fn hot_398k_ss() -> Self {
        Self {
            id: "hot_398k_ss_0p70v".into(),
            label: "Hot 398 K (SS, 0.70 V, Q=120) [I]".into(),
            process: ProcessCorner::Ss,
            vdd_v: ASAP7.vdd_nominal_v,
            temperature_k: 398.15,
            tank_q: STAGE2_ANCHOR_TANK_Q,
            rc_time_const_s: None,
        }
    }

    /// Validate physical bounds and finiteness of every corner parameter.
    pub fn validate(&self) -> Result<(), DvfsError> {
        if !(self.vdd_v.is_finite()
            && self.temperature_k.is_finite()
            && self.tank_q.is_finite()
            && self.rc_time_const_s.is_none_or(f64::is_finite))
        {
            return Err(DvfsError::NonFiniteInput);
        }
        if !(MIN_VDD_V..=MAX_VDD_V).contains(&self.vdd_v) {
            return Err(DvfsError::InvalidVoltage(self.vdd_v));
        }
        if !(MIN_TEMP_K..=MAX_TEMP_K).contains(&self.temperature_k) {
            return Err(DvfsError::InvalidTemperature(self.temperature_k));
        }
        if !(self.tank_q > 0.0 && self.tank_q <= MAX_TANK_Q) {
            return Err(DvfsError::InvalidTankQ(self.tank_q));
        }
        if let Some(rc) = self.rc_time_const_s
            && !(rc > 0.0 && rc <= MAX_RC_TIME_CONST_S)
        {
            return Err(DvfsError::InvalidRcTimeConst(rc));
        }
        Ok(())
    }

    /// Effective stage RC time constant in seconds (explicit override or anchor-derived).
    pub fn effective_rc_time_const_s(&self) -> Result<f64, DvfsError> {
        self.validate()?;
        model::effective_rc_time_const_s(self)
    }

    /// Whether this corner matches the exact stage-2 calibration anchor conditions.
    pub fn is_stage2_anchor(&self) -> bool {
        model::is_stage2_anchor_corner(self)
    }
}

/// Log-spaced DVFS frequency sweep configuration.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct DvfsSweepConfig {
    /// Minimum swept clock frequency, hertz.
    pub f_min_hz: f64,
    /// Maximum swept clock frequency, hertz.
    pub f_max_hz: f64,
    /// Number of log-spaced grid points (inclusive of endpoints; `>= 2`).
    pub num_points: usize,
}

impl DvfsSweepConfig {
    /// Default 10-decade envelope sweep (`1 Hz..=10 GHz`, `101` points hitting `10 MHz` exactly).
    pub const fn default_envelope() -> Self {
        Self {
            f_min_hz: 1.0,
            f_max_hz: 1.0e10,
            num_points: 101,
        }
    }

    /// Validate finiteness, positivity, ordering, and bounded grid cardinality.
    pub fn validate(&self) -> Result<(), DvfsError> {
        if !(self.f_min_hz.is_finite() && self.f_max_hz.is_finite()) {
            return Err(DvfsError::NonFiniteInput);
        }
        if self.f_min_hz <= 0.0 || self.f_max_hz <= 0.0 {
            return Err(DvfsError::InvalidFrequencyRange(format!(
                "frequencies must be > 0 (got f_min={}, f_max={})",
                self.f_min_hz, self.f_max_hz
            )));
        }
        if self.f_min_hz >= self.f_max_hz {
            return Err(DvfsError::InvalidFrequencyRange(format!(
                "f_min_hz ({}) must be strictly less than f_max_hz ({})",
                self.f_min_hz, self.f_max_hz
            )));
        }
        if self.f_max_hz > MAX_FREQ_HZ {
            return Err(DvfsError::InvalidFrequencyRange(format!(
                "f_max_hz ({}) exceeds physical bound ({MAX_FREQ_HZ})",
                self.f_max_hz
            )));
        }
        if self.num_points < 2 || self.num_points > MAX_DVFS_POINTS {
            return Err(DvfsError::InvalidGridSize(format!(
                "num_points ({}) must lie in 2..={MAX_DVFS_POINTS}",
                self.num_points
            )));
        }
        Ok(())
    }

    /// Generate the deterministic log-spaced frequency grid in hertz.
    pub fn frequencies(&self) -> Result<Vec<f64>, DvfsError> {
        self.validate()?;
        let mut grid = Vec::with_capacity(self.num_points);
        let log_lo = self.f_min_hz.log10();
        let log_hi = self.f_max_hz.log10();
        let denom = (self.num_points - 1) as f64;
        for idx in 0..self.num_points {
            let f = if idx == 0 {
                self.f_min_hz
            } else if idx + 1 == self.num_points {
                self.f_max_hz
            } else {
                let frac = (idx as f64) / denom;
                10.0_f64.powf(log_lo + frac * (log_hi - log_lo))
            };
            grid.push(f);
        }
        Ok(grid)
    }
}
