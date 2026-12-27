use crate::spatial_cosim::model::temperature;
use crate::spatial_cosim::{LinkKind, SpatialSimTopology};
use crate::spatial_transient::integrator::Drive;

/// [I] UNCALIBRATED proportional control with a dead band on recovery.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct GovernorPolicy {
    /// Start reducing clocks and credits above this temperature in °C.
    pub warn_c: f64,
    /// At unit gain the requested scale reaches its floor here, in °C.
    pub target_c: f64,
    /// Hard stop in °C. A lower transient cutoff still applies.
    pub cutoff_c: f64,
    /// Minimum fraction of nominal clock frequency and voltage.
    pub min_freq_scale: f64,
    /// Minimum FIFO injection fraction on a live channel.
    pub min_credit_scale: f64,
    /// Fraction of available reduction per warning-to-target span.
    pub gain: f64,
    /// Maximum decrease in scale per interval.
    pub ramp_down: f64,
    /// Maximum increase in scale per interval.
    pub ramp_up: f64,
    /// Cooling required to release a throttle or restart a parked bank, K.
    pub hysteresis_k: f64,
    /// Gate the pump, heaters and payload at this endpoint temperature in °C.
    pub wdm_park_c: f64,
}

impl Default for GovernorPolicy {
    fn default() -> Self {
        Self {
            warn_c: 45.0,
            target_c: 55.0,
            cutoff_c: 125.0,
            min_freq_scale: 0.2,
            min_credit_scale: 0.25,
            gain: 1.0,
            ramp_down: 0.1,
            ramp_up: 0.02,
            hysteresis_k: 0.5,
            wdm_park_c: 55.0,
        }
    }
}

impl GovernorPolicy {
    /// Check the control envelope before the first observation.
    pub fn validate(&self) -> Result<(), &'static str> {
        if ![self.warn_c, self.target_c, self.cutoff_c, self.wdm_park_c]
            .into_iter()
            .all(temperature)
            || self.warn_c >= self.target_c
            || self.target_c >= self.cutoff_c
            || self.wdm_park_c < self.warn_c
            || self.wdm_park_c >= self.cutoff_c
        {
            return Err("invalid governor temperature thresholds");
        }
        if ![self.min_freq_scale, self.min_credit_scale]
            .into_iter()
            .all(|x| x > 0.0 && x <= 1.0)
        {
            return Err("invalid governor scale floor");
        }
        if ![self.gain, self.ramp_down, self.ramp_up, self.hysteresis_k]
            .into_iter()
            .all(|x| x.is_finite() && x >= 0.0)
            || self.hysteresis_k >= self.target_c - self.warn_c
        {
            return Err("invalid governor gain, ramp or hysteresis");
        }
        Ok(())
    }

    fn scale(&self, old: f64, t: f64, floor: f64) -> f64 {
        let requested = |temp: f64| {
            let rise = (temp - self.warn_c).max(0.0) / (self.target_c - self.warn_c);
            let reduction = (self.gain * rise).min(1.0);
            (1.0 - (1.0 - floor) * reduction).max(floor)
        };
        if old > requested(t) {
            (old - self.ramp_down).max(requested(t))
        } else {
            (old + self.ramp_up)
                .min(requested(t + self.hysteresis_k))
                .max(old)
        }
    }

    pub(super) fn update(
        &self,
        topology: &SpatialSimTopology,
        temps: &[f64],
        endpoints: &[(usize, usize)],
        drive: &mut Drive,
    ) {
        for (scale, &t) in drive.frequency.iter_mut().zip(temps) {
            *scale = self.scale(*scale, t, self.min_freq_scale);
        }
        for (k, &(i, j)) in endpoints.iter().enumerate() {
            let t = temps[i].max(temps[j]);
            drive.credit[k] = self.scale(drive.credit[k], t, self.min_credit_scale);
            if topology.links[k].kind == LinkKind::OpticalWdm {
                let release = if drive.parked[k] {
                    self.hysteresis_k
                } else {
                    0.0
                };
                drive.parked[k] = t >= self.wdm_park_c - release;
            }
        }
    }
}
