use crate::dvfs::model::{
    Stage2Anchor, derived_rc_scale, leakage_multiplier, load_stage2_anchor, process_leak_scale,
    process_rc_scale,
};
use crate::dvfs::{MAX_FREQ_HZ, STAGE2_ANCHOR_TEMP_K, STAGE2_ANCHOR_VDD_V};
use crate::system_envelope::{
    DvfsTerms, SystemArchKind, SystemConfig, SystemEnvelope, SystemPoint, ThermalCorner,
};

use super::{FACTORS, PROJECTION, ProcessCorner};

/// A simultaneous realization of the five physical inputs.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct PvtCorner {
    /// One common process coordinate from SS (-3) through TT (0) to FF (+3).
    pub process_sigma: f64,
    /// Supply voltage in volts.
    pub vdd_v: f64,
    /// Junction temperature in Celsius.
    pub temp_c: f64,
    /// Multiplier on unloaded tank Q.
    pub tank_q_scale: f64,
    /// Multiplier on required laser energy for the mesh and WDM link.
    pub optical_loss_scale: f64,
}

impl PvtCorner {
    /// Named process corner with nominal supply, resonator and optical loss.
    pub fn new(process: ProcessCorner, thermal: ThermalCorner) -> Self {
        Self {
            process_sigma: match process {
                ProcessCorner::Ss => -3.0,
                ProcessCorner::Tt => 0.0,
                ProcessCorner::Ff => 3.0,
            },
            vdd_v: STAGE2_ANCHOR_VDD_V,
            temp_c: f64::from(thermal.celsius()),
            tank_q_scale: 1.0,
            optical_loss_scale: 1.0,
        }
    }

    /// Provenance of the input coordinates alone. The ledger remains a projection.
    pub fn provenance_tag(self) -> &'static str {
        if ThermalCorner::ALL
            .into_iter()
            .any(|t| self == Self::new(ProcessCorner::Tt, t))
        {
            "[A]"
        } else {
            PROJECTION
        }
    }

    /// Coordinates in the order of [`FACTORS`].
    pub const fn values(self) -> [f64; 5] {
        [
            self.process_sigma,
            self.vdd_v,
            self.temp_c,
            self.tank_q_scale,
            self.optical_loss_scale,
        ]
    }

    const fn from_values(values: [f64; 5]) -> Self {
        let [
            process_sigma,
            vdd_v,
            temp_c,
            tank_q_scale,
            optical_loss_scale,
        ] = values;
        Self {
            process_sigma,
            vdd_v,
            temp_c,
            tank_q_scale,
            optical_loss_scale,
        }
    }

    /// Reject non-finite or out-of-domain coordinates before computing any scales.
    pub fn validate(self) -> Result<(), String> {
        let limits = PvtSpace::default();
        let (lo, hi) = (limits.lo.values(), limits.hi.values());
        for (i, value) in self.values().into_iter().enumerate() {
            if !(lo[i]..=hi[i]).contains(&value) {
                return Err(format!("{} outside [{}, {}]", FACTORS[i], lo[i], hi[i]));
            }
        }
        Ok(())
    }
}

/// Inclusive physical bounds. Either endpoint may be fixed to the other.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct PvtSpace {
    /// Lower bounds.
    pub lo: PvtCorner,
    /// Upper bounds.
    pub hi: PvtCorner,
}

impl Default for PvtSpace {
    fn default() -> Self {
        Self {
            lo: PvtCorner::from_values([-3.0, 0.63, 25.0, 0.75, 0.75]),
            hi: PvtCorner::from_values([3.0, 0.77, 125.0, 1.25, 1.25]),
        }
    }
}

impl PvtSpace {
    /// Reject even a single reversed or nonphysical interval.
    pub fn validate(self) -> Result<(), String> {
        self.lo.validate()?;
        self.hi.validate()?;
        for (i, (lo, hi)) in self
            .lo
            .values()
            .into_iter()
            .zip(self.hi.values())
            .enumerate()
        {
            if lo > hi {
                return Err(format!("inverted {} bounds", FACTORS[i]));
            }
        }
        Ok(())
    }

    pub(super) fn map(self, unit: [f64; 5]) -> PvtCorner {
        let (lo, hi) = (self.lo.values(), self.hi.values());
        PvtCorner::from_values(std::array::from_fn(|i| {
            if unit[i] == 1.0 {
                hi[i]
            } else {
                lo[i] + unit[i] * (hi[i] - lo[i])
            }
        }))
    }
}

/// Batch and stage-2 anchor shared by all draws. The nominal clock is the
/// reversible clock. The comparator starts at the configured CMOS clock.
///
/// `[I] UNCALIBRATED` assumptions
///
/// The DVFS alpha-power and DIBL laws apply at the drawn voltage. The
/// log leakage ratio is the normalized threshold shift −ΔVth/(n Vt).
/// Interpolate this shift and the RC ratio from TT to the DVFS endpoints.
/// Switched capacitance rises 2% per sigma. The implied on-resistance
/// ratio is the RC ratio divided by the capacitance ratio.
///
/// Half of the resonant period tracks device delay. CMOS tracks the full
/// delay and its aggregate price scales as switched energy. Temperature
/// enters through the original continuous DVFS mobility and leakage laws,
/// preserving the TT clock convention. Optical loss scales the launch
/// energy required for the mesh and link at fixed wall-plug efficiency.
#[derive(Clone, Copy, Debug)]
pub struct PvtModel {
    cfg: SystemConfig,
    nominal_hz: f64,
    anchor: Stage2Anchor,
}

impl PvtModel {
    /// Validate the entire system, then read the measured tables just once.
    pub fn new(cfg: SystemConfig, nominal_hz: f64) -> Result<Self, String> {
        cfg.validate()?;
        if !(nominal_hz > 0.0 && nominal_hz <= MAX_FREQ_HZ) {
            return Err("invalid nominal clock".into());
        }
        Ok(Self {
            cfg,
            nominal_hz,
            anchor: load_stage2_anchor().map_err(|e| e.to_string())?,
        })
    }

    pub(super) fn system(&self, p: PvtCorner) -> Result<(SystemEnvelope, f64), String> {
        p.validate()?;
        let z = p.process_sigma;
        let end = if z < 0.0 {
            ProcessCorner::Ss
        } else {
            ProcessCorner::Ff
        };
        let fraction = z.abs() / 3.0;
        let cap = 1.0 + 0.02 * z;
        let switched = cap * (p.vdd_v / STAGE2_ANCHOR_VDD_V).powi(2);
        let tt = ProcessCorner::Tt;
        let rc = (1.0 + fraction * (process_rc_scale(end) - 1.0))
            * derived_rc_scale(tt, p.vdd_v, STAGE2_ANCHOR_TEMP_K);
        let log_leak = fraction * process_leak_scale(end).ln();
        let leakage = log_leak.exp() * leakage_multiplier(tt, p.vdd_v, STAGE2_ANCHOR_TEMP_K);

        let mut cfg = self.cfg;
        cfg.tank_q *= p.tank_q_scale;
        cfg.hold_j_per_bit_cycle *= switched;
        cfg.wake_park_j_per_bit *= switched;
        cfg.rtwo_tap_j_per_cycle *= switched;
        cfg.serdes_pj_per_bit *= switched;
        cfg.eoe_pj_per_bit *= switched;
        cfg.mzi_launch_j_per_op *= p.optical_loss_scale;
        cfg.wdm_launch_pj_per_bit *= p.optical_loss_scale;
        cfg.e_cmos_j_per_op *= switched;
        cfg.f_cmos_hz /= rc;
        cfg.validate()?;

        let mut t = DvfsTerms::from_anchor(&self.anchor, 273.15 + p.temp_c, cfg.tank_q);
        t.d_j *= switched;
        t.k *= rc;
        t.leak_scale *= leakage;
        Ok((
            SystemEnvelope::from_terms(cfg, t)?,
            self.nominal_hz / (0.5 + 0.5 * rc),
        ))
    }

    /// Project a complete energy ledger at a single physical corner.
    pub fn evaluate(&self, arch: SystemArchKind, corner: PvtCorner) -> Result<SystemPoint, String> {
        let (env, hz) = self.system(corner)?;
        env.evaluate(arch, hz)
    }
}
