use super::{DvfsTerms, SystemArchKind, SystemConfig, ThermalCorner, frequency, positive};

/// Energy ledger for one logical operation. Every field ending in _j is in joules.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct SystemPoint {
    /// Architecture evaluated.
    pub arch: SystemArchKind,
    /// Actual clock, including the fixed CMOS clock.
    pub freq_hz: f64,
    /// Total elapsed cycles per operation, including flight stalls.
    pub cycles_per_op: f64,
    /// Datapath, resonant clock and active leakage, or fixed CMOS energy.
    pub compute_j: f64,
    /// Clocked and stopped idle contexts.
    pub retention_j: f64,
    /// Amortized domain switching.
    pub wake_park_j: f64,
    /// Local oscillator taps.
    pub rtwo_j: f64,
    /// Link energy including both conversion and laser for WDM.
    pub link_j: f64,
    /// Electrical energy supplying the Clements mesh.
    pub optical_compute_j: f64,
    /// Sum of all components per logical operation.
    pub energy_per_op_j: f64,
    /// Energy times elapsed seconds per logical operation.
    pub edp_per_op_js: f64,
}

impl SystemPoint {
    /// Configured CMOS figures are projections too. Only measured source rows carry calibration.
    pub const fn provenance_tag(&self) -> &'static str {
        "[I] UNCALIBRATED"
    }
}

/// Validated batch and stage-2 terms at a single temperature.
#[derive(Clone, Copy, Debug)]
pub struct SystemEnvelope {
    pub(super) cfg: SystemConfig,
    pub(super) terms: DvfsTerms,
}

#[derive(Clone, Copy)]
pub(super) struct Curve {
    pub swing_j: f64,
    pub leak_w: f64,
    pub cycles: f64,
    pub retention_j: f64,
    pub parked_w: f64,
    pub wake_j: f64,
    pub rtwo_j: f64,
    pub link_j: f64,
    pub optical_j: f64,
}

impl SystemEnvelope {
    /// Load the local DVFS model once per scenario.
    pub fn new(cfg: SystemConfig, corner: ThermalCorner) -> Result<Self, String> {
        cfg.validate()?;
        let terms = DvfsTerms::at(273.15 + f64::from(corner.celsius()), cfg.tank_q)?;
        Self::from_terms(cfg, terms)
    }

    pub(crate) fn from_terms(cfg: SystemConfig, terms: DvfsTerms) -> Result<Self, String> {
        if !terms.clamp_hz.is_finite() || !terms.loss_zero.is_finite() {
            return Err("tank loss overflow".into());
        }
        Ok(Self { cfg, terms })
    }

    pub(super) fn curve(&self, arch: SystemArchKind) -> Curve {
        use SystemArchKind::*;
        let c = self.cfg;
        let t = self.terms;
        let ops = c.batch_ops as f64;
        let cycles = c.batch_cycles as f64 / ops;
        let mut curve = Curve {
            swing_j: t.d_j * (c.batch_steps / ops),
            leak_w: t.leak_w * t.leak_scale * cycles,
            cycles,
            retention_j: 0.0,
            parked_w: 0.0,
            wake_j: 0.0,
            rtwo_j: 0.0,
            link_j: 0.0,
            optical_j: 0.0,
        };
        match arch {
            Monolithic2Lal4Phase => {}
            BarrelS2Lal8PhaseParked => {
                curve.swing_j *= t.s2lal;
                curve.leak_w *= t.s2lal;
                let bits = c.idle_bits as f64;
                let duty = c.park_duty_cycle;
                curve.retention_j = bits * cycles * (1.0 - duty) * c.hold_j_per_bit_cycle;
                curve.parked_w = bits * cycles * duty * c.parked_w_per_bit * t.leak_scale;
                if duty > 0.0 {
                    curve.wake_j = bits * c.wake_park_j_per_bit / ops;
                }
            }
            MultiIslandRtwoSerDes => {
                let islands = f64::from(c.islands);
                let stall = 1.0 + c.flight_stall_fraction;
                curve.cycles *= stall;
                curve.swing_j *= t.s2lal;
                curve.leak_w *= t.s2lal * islands * stall;
                curve.rtwo_j = 8.0 * islands * curve.cycles * c.rtwo_tap_j_per_cycle;
                curve.link_j = c.link_bits_per_op * (c.serdes_pj_per_bit * 1e-12);
            }
            Hybrid2LalPhotonicWdm => {
                curve.swing_j *= 1.0 - c.alpha;
                curve.leak_w *= 1.0 - c.alpha;
                curve.optical_j = c.alpha * c.mzi_launch_j_per_op / c.eta_wpe;
                curve.link_j = c.link_bits_per_op
                    * ((c.eoe_pj_per_bit + c.wdm_launch_pj_per_bit / c.eta_wpe) * 1e-12);
            }
            ReferenceRv32Cmos => {
                curve.cycles = c.cmos_cycles_per_op;
            }
        }
        curve
    }

    /// Evaluate an adiabatic clock or the fixed CMOS comparator. Offload is
    /// synchronous with the same schedule and gates the displaced electronic work.
    pub fn evaluate(&self, arch: SystemArchKind, freq_hz: f64) -> Result<SystemPoint, String> {
        frequency(freq_hz)?;
        let t = self.terms;
        let curve = self.curve(arch);
        let (freq_hz, compute_j) = if arch == SystemArchKind::ReferenceRv32Cmos {
            (self.cfg.f_cmos_hz, self.cfg.e_cmos_j_per_op)
        } else {
            let x = t.k * freq_hz;
            let loss = (t.loss_zero + t.loss_slope * freq_hz).min(1.0);
            let dynamic = curve.swing_j * ((x + loss) / (1.0 + x));
            (freq_hz, dynamic + curve.leak_w / freq_hz)
        };
        let cycles_per_op = curve.cycles;
        let retention_j = curve.retention_j + curve.parked_w / freq_hz;
        let energy_per_op_j =
            compute_j + retention_j + curve.wake_j + curve.rtwo_j + curve.link_j + curve.optical_j;
        let edp_per_op_js = energy_per_op_j * (cycles_per_op / freq_hz);
        if !positive(energy_per_op_j) || !positive(edp_per_op_js) {
            return Err(format!("invalid energy or delay for {}", arch.key()));
        }
        Ok(SystemPoint {
            arch,
            freq_hz,
            cycles_per_op,
            compute_j,
            retention_j,
            wake_park_j: curve.wake_j,
            rtwo_j: curve.rtwo_j,
            link_j: curve.link_j,
            optical_compute_j: curve.optical_j,
            energy_per_op_j,
            edp_per_op_js,
        })
    }
}
