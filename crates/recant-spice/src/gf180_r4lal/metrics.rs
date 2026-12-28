#![doc = "Typed electrical and functional pass/fail metrics for GF180MCU R4LAL and matched CMOS runs."]

use super::identity::expected_check_count;
use super::spec::{CmosControlSpec, DriveKind, R4lalSpec};

#[doc = "Parsed steady-window electrical and functional metrics for one GF180MCU R4LAL simulation."]
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct R4lalMetrics {
    #[doc = "Total battery or source energy per nominal Fredkin evaluation in fJ/op."]
    pub battery_fj_per_op: f64,
    #[doc = "Sustainer rail energy per nominal Fredkin evaluation in fJ/op (coupled tank only)."]
    pub sustainer_fj_per_op: Option<f64>,
    #[doc = "Sustainer gate-driver rail energy per nominal Fredkin evaluation in fJ/op (coupled tank only)."]
    pub driver_fj_per_op: Option<f64>,
    #[doc = "Logic supply rail energy per nominal Fredkin evaluation in fJ/op (coupled tank only)."]
    pub logic_rail_fj_per_op: Option<f64>,
    #[doc = "Split star-divider stored energy delta across the measurement window in fJ/op."]
    pub delta_star_fj_per_op: Option<f64>,
    #[doc = "Minimum clock voltage across all four phases in the measurement window."]
    pub clock_min_v: f64,
    #[doc = "Maximum clock voltage across all four phases in the measurement window."]
    pub clock_max_v: f64,
    #[doc = "Worst sampled logic rail error across the measurement window in volts."]
    pub max_logic_err_v: f64,
    #[doc = "Count of sampled logic checks executed in the measurement window."]
    pub logic_checks: usize,
    #[doc = "Worst time-mirror discrepancy in volts when physical clock reversal is active."]
    pub reverse_mirror_err_v: Option<f64>,
    #[doc = "Worst node voltage drift in volts across a 50 us clock pause with current injection."]
    pub pause_drift_v: Option<f64>,
}

impl R4lalMetrics {
    #[doc = "Return true when all drive-required energy, rail, logic, and settling invariants pass."]
    pub fn is_passing(self, spec: &R4lalSpec) -> bool {
        if spec.validate().is_err() {
            return false;
        }
        let limit = 0.1 * spec.vdd_v;
        let basic = self.battery_fj_per_op.is_finite()
            && self.battery_fj_per_op > 0.0
            && self.clock_min_v.is_finite()
            && self.clock_max_v.is_finite()
            && self.clock_min_v <= self.clock_max_v
            && self.clock_min_v > -0.35
            && self.clock_max_v < spec.vdd_v + 0.35
            && self.max_logic_err_v.is_finite()
            && self.max_logic_err_v >= 0.0
            && self.max_logic_err_v < limit
            && self.logic_checks == expected_check_count(spec)
            && self.logic_checks > 0;
        if !basic {
            return false;
        }
        match spec.drive {
            DriveKind::SingleBatterySplitDivider(_) => {
                let tank_ok = matches!(
                    (
                        self.sustainer_fj_per_op,
                        self.driver_fj_per_op,
                        self.logic_rail_fj_per_op,
                        self.delta_star_fj_per_op,
                    ),
                    (Some(s), Some(d), Some(l), Some(ds))
                        if s.is_finite() && d.is_finite() && l.is_finite() && ds.is_finite() && ds.abs() <= 0.2
                );
                tank_ok && self.reverse_mirror_err_v.is_none() && self.pause_drift_v.is_none()
            }
            DriveKind::IdealFlatTop {
                reverse_at_cycle,
                pause_injection_na,
                ..
            } => {
                let no_tank = self.sustainer_fj_per_op.is_none()
                    && self.driver_fj_per_op.is_none()
                    && self.logic_rail_fj_per_op.is_none()
                    && self.delta_star_fj_per_op.is_none();
                let rev_ok = match (reverse_at_cycle, self.reverse_mirror_err_v) {
                    (Some(_), Some(e)) => e.is_finite() && e >= 0.0 && e < limit,
                    (None, None) => true,
                    _ => false,
                };
                let pause_ok = match (pause_injection_na, self.pause_drift_v) {
                    (Some(_), Some(e)) => e.is_finite() && e >= 0.0 && e < limit,
                    (None, None) => true,
                    _ => false,
                };
                no_tank && rev_ok && pause_ok
            }
        }
    }
}

#[doc = "Parsed steady-window metrics for the matched 140-FET two-Fredkin pipelined static CMOS control."]
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct CmosMetrics {
    #[doc = "VDD rail energy per Fredkin evaluation in fJ/op."]
    pub vdd_fj_per_op: f64,
    #[doc = "Clock input energy per Fredkin evaluation in fJ/op."]
    pub clock_fj_per_op: f64,
    #[doc = "Total energy per Fredkin evaluation in fJ/op."]
    pub total_fj_per_op: f64,
    #[doc = "Worst sampled logic rail error in volts."]
    pub max_logic_err_v: f64,
}

impl CmosMetrics {
    #[doc = "Return true when the CMOS reference switched cleanly with physical positive finite energy."]
    pub fn is_passing(self, spec: &CmosControlSpec) -> bool {
        spec.validate().is_ok()
            && self.vdd_fj_per_op.is_finite()
            && self.vdd_fj_per_op > 0.0
            && self.clock_fj_per_op.is_finite()
            && self.clock_fj_per_op >= 0.0
            && self.total_fj_per_op.is_finite()
            && self.total_fj_per_op > 0.0
            && self.max_logic_err_v.is_finite()
            && self.max_logic_err_v >= 0.0
            && self.max_logic_err_v < 0.05 * spec.vdd_v
    }
}
