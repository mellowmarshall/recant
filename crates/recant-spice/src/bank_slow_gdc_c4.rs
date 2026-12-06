use crate::bank::Cx;
use crate::bank_cosim::Drive;
use crate::bank_slow::{Acc, STROBES, Slow, State};

#[doc = "Four-rail current response to a voltage vector, in phase order 0, 2, 4, 6."]
pub fn apply(g: &[[f64; 4]; 4], v: [f64; 4]) -> [f64; 4] {
    g.map(|row| row.into_iter().zip(v).map(|(g, v)| g * v).sum())
}

#[doc = "Three-channel common-mode (DC, k=1 Re, k=1 Im) current response to a voltage vector."]
pub fn apply3(g: &[[f64; 3]; 3], v: [f64; 3]) -> [f64; 3] {
    g.map(|row| row.into_iter().zip(v).map(|(g, v)| g * v).sum())
}

#[doc = "DC accumulator quantization before coupled voltage-to-current mapping."]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DcQuant {
    #[doc = "Legacy 1-bit sign of the DC comparator counter."]
    Sign,
    #[doc = "Magnitude-preserving normalized counter in [-1, 1] over one segment."]
    Normalized,
}

#[doc = "Coupled 3x3 common-mode (DC, k=1 Re, k=1 Im) normalized update parameters."]
#[derive(Clone, Copy, Debug)]
pub struct CoupledCmH1 {
    #[doc = "Live-calibrated 3x3 common-mode conductance matrix [DC, H1_re, H1_im], siemens."]
    pub conductance: [[f64; 3]; 3],
    #[doc = "Common-mode k=1 voltage increment per update before hold scaling, volts."]
    pub step_h1: f64,
    #[doc = "Common-mode k=1 proportional lead, in integral steps."]
    pub p_h1: f64,
    #[doc = "Common-mode k=1 derivative lead on consecutive counter changes, in integral steps."]
    pub d_h1: f64,
    #[doc = "Minimum hold scale applied to common-mode k=1 updates, in [0, 1]."]
    pub hold_h1: f64,
}

#[doc = "DC update in voltage coordinates, followed by the measured coupled conductance."]
#[derive(Clone, Copy, Debug)]
pub struct CoupledDc {
    #[doc = "Effective DC conductance matrix, siemens."]
    pub conductance: [[f64; 4]; 4],
    #[doc = "Common-mode voltage increment per update before the frozen hold scale, volts."]
    pub step_v: f64,
    #[doc = "Differential-mode voltage increment per update before the frozen hold scale, volts."]
    pub step_v_diff: f64,
    #[doc = "Common-mode DC proportional lead, in integral steps."]
    pub p_dc: f64,
    #[doc = "Common-mode DC derivative lead on consecutive counter changes, in integral steps."]
    pub d_dc: f64,
    #[doc = "Differential-mode DC proportional lead, in integral steps."]
    pub p_diff: f64,
    #[doc = "Minimum hold scale applied to common-mode DC updates, in [0, 1]."]
    pub hold_cm: f64,
    #[doc = "Minimum hold scale applied to differential-mode DC updates, in [0, 1]."]
    pub hold_diff: f64,
    #[doc = "DC accumulator quantization mode."]
    pub quant: DcQuant,
    #[doc = "Optional 3x3 coupled common-mode (DC, k=1 Re, k=1 Im) controller."]
    pub cm_h1: Option<CoupledCmH1>,
}

impl CoupledDc {
    #[doc = "Independent scalar control with the same voltage increment on every rail."]
    pub fn scalar(g: f64, step_v: f64) -> Self {
        Self {
            conductance: std::array::from_fn(|i| {
                std::array::from_fn(|j| if i == j { g } else { 0.0 })
            }),
            step_v,
            step_v_diff: step_v,
            p_dc: 0.0,
            d_dc: 0.0,
            p_diff: 0.0,
            hold_cm: 0.0,
            hold_diff: 0.0,
            quant: DcQuant::Sign,
            cm_h1: None,
        }
    }

    #[doc = "Apply simultaneous DC (and optional 3x3 common-mode DC+k=1) steps; preserve higher harmonics."]
    pub fn update(
        &self,
        slow: &Slow,
        state: &mut [State; 4],
        acc: &[Acc; 4],
        steps: &[(f64, Vec<Cx>); 4],
        prev_q_cm: &mut Option<[f64; 3]>,
    ) -> [Drive; 4] {
        let full_scale = (slow.m * STROBES).max(1) as f64;
        let q: [f64; 4] = std::array::from_fn(|i| match self.quant {
            DcQuant::Sign => acc[i].dc.signum() as f64,
            DcQuant::Normalized => (acc[i].dc as f64 / full_scale).clamp(-1.0, 1.0),
        });
        let q_cm = 0.25 * (q[0] + q[1] + q[2] + q[3]);
        let q_diff: [f64; 4] = std::array::from_fn(|i| q[i] - q_cm);
        let scale_dc = 0.25 * (steps[0].0 + steps[1].0 + steps[2].0 + steps[3].0);
        let scale_cm = scale_dc.max(self.hold_cm);
        let scale_diff = scale_dc.max(self.hold_diff);

        let Some(cm) = self.cm_h1 else {
            let dq_cm = prev_q_cm
                .replace([q_cm, 0.0, 0.0])
                .map_or(0.0, |prev| q_cm - prev[0]);
            let dv_int = std::array::from_fn(|i| {
                scale_cm * self.step_v * q_cm + scale_diff * self.step_v_diff * q_diff[i]
            });
            let dv_lead = std::array::from_fn(|i| {
                scale_cm * self.step_v * (self.p_dc * q_cm + self.d_dc * dq_cm)
                    + scale_diff * self.step_v_diff * self.p_diff * q_diff[i]
            });
            let di_int = apply(&self.conductance, dv_int);
            let di_lead = apply(&self.conductance, dv_lead);
            return std::array::from_fn(|i| {
                let mut out = slow.update_by(&mut state[i], &acc[i], &(0.0, steps[i].1.clone()));
                state[i].i.dc += di_int[i];
                out.dc = state[i].i.dc + di_lead[i];
                out
            });
        };

        let unblind = (1.0 - q_cm * q_cm).max(0.4);
        let q_h1_re_cm = (0.25
            * acc
                .iter()
                .map(|a| {
                    let c = a.k.first().map_or(0, |k| k[0]) as f64;
                    (c / full_scale).clamp(-1.0, 1.0)
                })
                .sum::<f64>()
            / unblind)
            .clamp(-1.0, 1.0);
        let q_h1_im_cm = (0.25
            * acc
                .iter()
                .map(|a| {
                    let s = a.k.first().map_or(0, |k| k[1]) as f64;
                    (-s / full_scale).clamp(-1.0, 1.0)
                })
                .sum::<f64>()
            / unblind)
            .clamp(-1.0, 1.0);
        let q_cm3 = [q_cm, q_h1_re_cm, q_h1_im_cm];
        let dq_cm3 = prev_q_cm
            .replace(q_cm3)
            .map_or([0.0; 3], |prev| std::array::from_fn(|k| q_cm3[k] - prev[k]));
        let scale_h1 = scale_dc.max(cm.hold_h1);
        let dv_cm_int = [
            scale_cm * self.step_v * q_cm3[0],
            scale_h1 * cm.step_h1 * q_cm3[1],
            scale_h1 * cm.step_h1 * q_cm3[2],
        ];
        let dv_cm_lead = [
            scale_cm * self.step_v * (self.p_dc * q_cm3[0] + self.d_dc * dq_cm3[0]),
            scale_h1 * cm.step_h1 * (cm.p_h1 * q_cm3[1] + cm.d_h1 * dq_cm3[1]),
            scale_h1 * cm.step_h1 * (cm.p_h1 * q_cm3[2] + cm.d_h1 * dq_cm3[2]),
        ];
        let di_cm_int = apply3(&cm.conductance, dv_cm_int);
        let di_cm_lead = apply3(&cm.conductance, dv_cm_lead);
        let dv_diff_int = q_diff.map(|qd| scale_diff * self.step_v_diff * qd);
        let dv_diff_lead = q_diff.map(|qd| scale_diff * self.step_v_diff * self.p_diff * qd);
        let di_diff_int = apply(&self.conductance, dv_diff_int);
        let di_diff_lead = apply(&self.conductance, dv_diff_lead);

        let prev_j0: [Option<Cx>; 4] = std::array::from_fn(|i| state[i].i.j.first().copied());
        let mut out = std::array::from_fn(|i| {
            slow.update_by(&mut state[i], &acc[i], &(0.0, steps[i].1.clone()))
        });
        if prev_j0.iter().all(Option::is_some)
            && state.iter().all(|s| !s.i.j.is_empty())
            && out.iter().all(|d| !d.j.is_empty())
        {
            let dj0_int: [Cx; 4] = std::array::from_fn(|i| state[i].i.j[0] - prev_j0[i].unwrap());
            let dj0_lead: [Cx; 4] = std::array::from_fn(|i| out[i].j[0] - state[i].i.j[0]);
            let dj0_int_cm = dj0_int
                .into_iter()
                .fold(Cx::default(), |a, b| a + b)
                .scale(0.25);
            let dj0_lead_cm = dj0_lead
                .into_iter()
                .fold(Cx::default(), |a, b| a + b)
                .scale(0.25);
            let cm_int_h1 = Cx::new(di_cm_int[1], di_cm_int[2]);
            let cm_lead_h1 = Cx::new(di_cm_lead[1], di_cm_lead[2]);
            for i in 0..4 {
                state[i].i.j[0] = prev_j0[i].unwrap() + (dj0_int[i] - dj0_int_cm) + cm_int_h1;
                out[i].j[0] = state[i].i.j[0] + (dj0_lead[i] - dj0_lead_cm) + cm_lead_h1;
            }
        }
        for i in 0..4 {
            state[i].i.dc += di_cm_int[0] + di_diff_int[i];
            out[i].dc = state[i].i.dc + di_cm_lead[0] + di_diff_lead[i];
        }
        out
    }
}

#[cfg(test)]
#[path = "bank_slow_gdc_c4_tests.rs"]
mod tests;
