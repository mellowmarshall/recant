use super::{
    CornerSweep, Fabric, Margins, ProcessCorner, PvtConfig, PvtCornerResult, PvtError, PvtPoint,
    PvtSignoffVerdict,
};
use crate::WORD_BITS;
use crate::adiabatic::Calibration;
use crate::dvfs::{
    STAGE2_ANCHOR_FREQ_HZ, STAGE2_ANCHOR_TANK_Q, STAGE2_ANCHOR_TEMP_K,
    model::{derived_rc_scale, leakage_multiplier, process_leak_scale, process_rc_scale},
};
use crate::spatial_reliability::cryo::{copper_ratio, leakage_ratio};
use crate::spatial_yield::{
    fabric::{Domain, LinkCost, Model, Prices},
    pvt::Corner,
    workloads::{Channel, Island, Workload},
};
use recant_sim::tank::tank_loss_per_cycle_j;

pub(super) struct Link {
    fabric: Fabric,
    margins: Margins,
    reference: LinkCost,
}

impl Link {
    #[doc = "Price one full word on a 1 mm route between two 2LAL endpoints, once per sweep."]
    pub(super) fn new(config: &PvtConfig) -> Result<Self, PvtError> {
        let path = Workload {
            name: config.fabric.key().into(),
            islands: ["tx", "rx"]
                .map(|stage| Island {
                    stage: stage.into(),
                    domain: Domain::Lal2,
                    steps: 1.0,
                    cycles: 1,
                })
                .into(),
            channels: vec![Channel {
                src: 0,
                dst: 1,
                length_mm: 1.0,
                words: 1,
                word_bits: WORD_BITS as u16,
                capacity: 1,
            }],
        };
        let reference = Model::new(&path, Prices::default())
            .and_then(|model| model.link(0, config.fabric.spatial(), Corner::default()))
            .map_err(PvtError::Reference)?;
        Ok(Self {
            fabric: config.fabric,
            margins: config.margins,
            reference,
        })
    }

    #[doc = "Interpolate the DVFS RC multipliers and log leakage between -3, 0 and +3 sigma.
The threshold shift implied by the reference leakage ratio scales its log by T_ref/T.
Copper uses the reliability RRR of 20. Per sigma, C rises 2% and metal R falls 5%.
The residual RC perturbation applies to electrical paths, including WDM converters."]
    pub(super) fn evaluate(&self, point: PvtPoint, z: f64, rc: f64) -> PvtCornerResult {
        let t = point.temp_k;
        let rail = Calibration::asap7();
        let v = rail.vdd_v * point.vdd_scale;
        let end = if z < 0.0 {
            ProcessCorner::Ss
        } else {
            ProcessCorner::Ff
        };
        let fraction = z.abs() / 3.0;
        let cap_scale = 1.0 + 0.02 * z;
        let metal_r_scale = copper_ratio(t) * (1.0 - 0.05 * z) * rc;
        let metal_rc = metal_r_scale * cap_scale;
        let device_rc = (1.0 + fraction * (process_rc_scale(end) - 1.0))
            * derived_rc_scale(ProcessCorner::Tt, v, t)
            * rc;
        let leakage_mw = 2e3
            * rail.leakage_w
            * leakage_ratio(t)
            * process_leak_scale(end).powf(fraction * STAGE2_ANCHOR_TEMP_K / t)
            * leakage_multiplier(ProcessCorner::Tt, v, STAGE2_ANCHOR_TEMP_K);

        let link = self.reference;
        let bits = WORD_BITS as f64;
        let flight = link.flight_ps;
        let serial = link.serialization_ps;
        let (electrical_pj, optical_fj_per_bit, delay_ps, eta_recovery) = match self.fabric {
            Fabric::Wire | Fabric::HybridBond => {
                let driver_ps = 5.0;
                let delay = driver_ps * device_rc + (flight - driver_ps) * metal_rc;
                let ramp_s = 0.1 / STAGE2_ANCHOR_FREQ_HZ;
                let ramp_loss = 2.0 * delay * 1e-12 / ramp_s;
                let q = STAGE2_ANCHOR_TANK_Q / metal_r_scale;
                let tank_loss = tank_loss_per_cycle_j(1.0, 1.0, q);
                (link.transport_pj, 0.0, delay, 1.0 - ramp_loss - tank_loss)
            }
            Fabric::SerDes => {
                let codec_ps = 200.0;
                let delay = serial + codec_ps * device_rc + (flight - codec_ps) * metal_rc;
                (link.transport_pj, 0.0, delay, 0.0)
            }
            Fabric::Wdm => {
                let heater_mw = 0.002 * (t - STAGE2_ANCHOR_TEMP_K).abs();
                let optical = (1e3 * link.transport_pj + heater_mw * (flight + serial)) / bits;
                let delay = flight + serial + link.conversion_ps * device_rc;
                (link.conversion_pj, optical, delay, 0.0)
            }
        };
        let switching_fj_per_bit = 1e3 * electrical_pj / bits * cap_scale * point.vdd_scale.powi(2);
        let energy_fj_per_bit = switching_fj_per_bit * (1.0 - eta_recovery)
            + optical_fj_per_bit
            + leakage_mw * delay_ps;
        let limits = self.margins;
        let mut result = PvtCornerResult {
            point,
            switching_fj_per_bit,
            eta_recovery,
            optical_fj_per_bit,
            energy_fj_per_bit,
            delay_ps,
            leakage_mw,
            metal_r_scale,
            thermal_margin_k: limits.temp_k - t,
            verdict: PvtSignoffVerdict::Pass,
        };
        result.verdict = if result.exceeds(limits, 1.0) {
            PvtSignoffVerdict::Fail
        } else if result.exceeds(limits, 0.95) {
            PvtSignoffVerdict::Warn
        } else {
            PvtSignoffVerdict::Pass
        };
        result
    }
}

impl PvtCornerResult {
    fn exceeds(self, limits: Margins, fraction: f64) -> bool {
        self.energy_fj_per_bit > fraction * limits.energy_fj_per_bit
            || self.delay_ps > fraction * limits.delay_ps
            || self.leakage_mw > fraction * limits.leakage_mw
            || self.point.temp_k > fraction * limits.temp_k
    }

    #[doc = "Rank by peak limit utilization. Log ratios avoid overflow for very small budgets."]
    pub(super) fn stress(self, m: Margins) -> f64 {
        (self.energy_fj_per_bit.ln() - m.energy_fj_per_bit.ln())
            .max(self.delay_ps.ln() - m.delay_ps.ln())
            .max(self.leakage_mw.ln() - m.leakage_mw.ln())
            .max(self.point.temp_k.ln() - m.temp_k.ln())
    }
}

impl CornerSweep {
    pub(super) fn new(corners: Vec<PvtCornerResult>) -> Self {
        let worst = |metric: fn(&PvtCornerResult) -> f64| {
            (1..corners.len()).fold(0, |best, i| {
                if metric(&corners[i]) > metric(&corners[best]) {
                    i
                } else {
                    best
                }
            })
        };
        let worst_delay = worst(|c| c.delay_ps);
        let fastest = worst(|c| -c.delay_ps);
        Self {
            worst_energy: worst(|c| c.energy_fj_per_bit),
            worst_delay,
            worst_leakage: worst(|c| c.leakage_mw),
            worst_recovery: worst(|c| -c.eta_recovery),
            worst_thermal: worst(|c| -c.thermal_margin_k),
            delay_skew_ps: corners[worst_delay].delay_ps - corners[fastest].delay_ps,
            verdict: corners.iter().map(|c| c.verdict).max().unwrap(),
            corners,
        }
    }
}
