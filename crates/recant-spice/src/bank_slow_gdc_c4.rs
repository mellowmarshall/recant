use crate::bank::Cx;
use crate::bank_cosim::Drive;
use crate::bank_slow::{Acc, ROTATIONS, STROBES, Slow, State, strobe};
use crate::bank_slow_gdc_modes::{CM11_HARMS, inverse_n};
use std::f64::consts::PI;

#[doc = "Linear response of an NxN matrix to a length-N vector."]
pub fn apply_n<const N: usize>(g: &[[f64; N]; N], v: [f64; N]) -> [f64; N] {
    g.map(|row| row.into_iter().zip(v).map(|(g, v)| g * v).sum())
}

#[doc = "Four-rail current response to a voltage vector, in phase order 0, 2, 4, 6."]
pub fn apply(g: &[[f64; 4]; 4], v: [f64; 4]) -> [f64; 4] {
    apply_n(g, v)
}

#[doc = "Three-channel common-mode (DC, k=1 Re, k=1 Im) current response to a voltage vector."]
pub fn apply3(g: &[[f64; 3]; 3], v: [f64; 3]) -> [f64; 3] {
    apply_n(g, v)
}

#[doc = "Exact 5x5 inverse sign-LMS harmonic correlation matrices (cosine, sine) for k=1,3,5,7,9."]
pub fn dealias_matrices() -> ([[f64; 5]; 5], [[f64; 5]; 5]) {
    let scale = 2.0 / PI;
    let slots = (ROTATIONS * STROBES) as f64;
    let sg = |x: f64| if x >= 0.0 { 1.0 } else { -1.0 };
    let mut c_cos = [[0.0; 5]; 5];
    let mut c_sin = [[0.0; 5]; 5];
    for r in 0..ROTATIONS {
        for j in 0..STROBES {
            let th = strobe(r, j);
            for (row, &ki) in CM11_HARMS.iter().enumerate() {
                let sc = sg((ki as f64 * th).cos());
                let ss = sg((ki as f64 * th).sin());
                for (col, &kj) in CM11_HARMS.iter().enumerate() {
                    c_cos[row][col] += sc * (kj as f64 * th).cos();
                    c_sin[row][col] += ss * (kj as f64 * th).sin();
                }
            }
        }
    }
    for row in 0..5 {
        for col in 0..5 {
            c_cos[row][col] /= slots * scale;
            c_sin[row][col] /= slots * scale;
        }
    }
    (
        inverse_n(c_cos).expect("invertible strobe cosine correlation"),
        inverse_n(c_sin).expect("invertible strobe sine correlation"),
    )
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

#[doc = "Coupled 11x11 common-mode (DC, k=1..9 Re/Im) normalized update parameters."]
#[derive(Clone, Copy, Debug)]
pub struct CoupledCm11 {
    #[doc = "Live-calibrated 11x11 common-mode conductance matrix [DC, H1..H9 Re/Im], siemens."]
    pub conductance: [[f64; 11]; 11],
    #[doc = "Diagonal 32-cycle harmonic lead conductance 1 / R_cm11_end32[k][k], siemens."]
    pub lead_conductance: [f64; 10],
    #[doc = "Common-mode harmonic voltage increment per update before hold scaling, volts."]
    pub step_h: f64,
    #[doc = "Common-mode harmonic proportional lead, in integral steps."]
    pub p_h: f64,
    #[doc = "Minimum hold scale applied to common-mode harmonic updates, in [0, 1]."]
    pub hold_h: f64,
    #[doc = "Normalized differential harmonic step multiplier applied to shared law steps."]
    pub diff_h_gain: f64,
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
    #[doc = "Optional 11x11 coupled common-mode (DC, k=1..9 Re/Im) controller."]
    pub cm_all: Option<CoupledCm11>,
}

struct CmInputs {
    full_scale: f64,
    slow_p: f64,
    q_cm: f64,
    q_diff: [f64; 4],
    scale_dc: f64,
    scale_cm: f64,
    scale_diff: f64,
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
            cm_all: None,
        }
    }

    #[doc = "Verify all gains, conductances, hold floors, and harmonic counts before running."]
    pub fn validate(&self, harmonics: usize) -> Result<(), String> {
        let bad_cm_h1 = self.cm_h1.is_some_and(|cm| {
            !cm.step_h1.is_finite()
                || cm.step_h1 <= 0.0
                || !cm.p_h1.is_finite()
                || !cm.d_h1.is_finite()
                || !cm.hold_h1.is_finite()
                || !(0.0..=1.0).contains(&cm.hold_h1)
                || cm.conductance.iter().flatten().any(|v| !v.is_finite())
                || harmonics == 0
        });
        let bad_cm_all = self.cm_all.is_some_and(|cm| {
            !cm.step_h.is_finite()
                || cm.step_h <= 0.0
                || !cm.p_h.is_finite()
                || !cm.hold_h.is_finite()
                || !(0.0..=1.0).contains(&cm.hold_h)
                || !cm.diff_h_gain.is_finite()
                || cm.diff_h_gain < 0.0
                || cm.conductance.iter().flatten().any(|v| !v.is_finite())
                || cm
                    .lead_conductance
                    .iter()
                    .any(|v| !v.is_finite() || *v <= 0.0)
                || harmonics < 5
        });
        if !self.step_v.is_finite()
            || self.step_v <= 0.0
            || !self.step_v_diff.is_finite()
            || self.step_v_diff <= 0.0
            || !self.p_dc.is_finite()
            || !self.d_dc.is_finite()
            || !self.p_diff.is_finite()
            || !self.hold_cm.is_finite()
            || !(0.0..=1.0).contains(&self.hold_cm)
            || !self.hold_diff.is_finite()
            || !(0.0..=1.0).contains(&self.hold_diff)
            || self.conductance.iter().flatten().any(|v| !v.is_finite())
            || (self.cm_h1.is_some() && self.cm_all.is_some())
            || bad_cm_h1
            || bad_cm_all
        {
            return Err("nonfinite or nonpositive Fix C4 configuration".into());
        }
        Ok(())
    }

    #[doc = "Apply simultaneous DC (and optional 3x3 or 11x11 common-mode harmonic) updates."]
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

        debug_assert!(
            self.cm_h1.is_none() || self.cm_all.is_none(),
            "cm_h1 and cm_all are mutually exclusive"
        );
        if let Some(cm) = self.cm_all {
            let ctx = CmInputs {
                full_scale,
                slow_p: slow.p,
                q_cm,
                q_diff,
                scale_dc,
                scale_cm,
                scale_diff,
            };
            return self.update_cm11(cm, state, acc, steps, prev_q_cm, ctx);
        }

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

    fn update_cm11(
        &self,
        cm: CoupledCm11,
        state: &mut [State; 4],
        acc: &[Acc; 4],
        steps: &[(f64, Vec<Cx>); 4],
        prev_q_cm: &mut Option<[f64; 3]>,
        ctx: CmInputs,
    ) -> [Drive; 4] {
        let (c_cos_inv, c_sin_inv) = dealias_matrices();
        let unblind = (1.0 - ctx.q_cm * ctx.q_cm).max(0.4);
        let q_re_rail: [[f64; 5]; 4] = std::array::from_fn(|i| {
            let raw = std::array::from_fn(|h| {
                let c = acc[i].k.get(h).map_or(0, |k| k[0]) as f64;
                (c / ctx.full_scale).clamp(-1.0, 1.0)
            });
            apply_n(&c_cos_inv, raw)
        });
        let q_im_rail: [[f64; 5]; 4] = std::array::from_fn(|i| {
            let raw = std::array::from_fn(|h| {
                let s = acc[i].k.get(h).map_or(0, |k| k[1]) as f64;
                (-s / ctx.full_scale).clamp(-1.0, 1.0)
            });
            apply_n(&c_sin_inv, raw)
        });
        let q_re_cm: [f64; 5] =
            std::array::from_fn(|h| 0.25 * (0..4).map(|i| q_re_rail[i][h]).sum::<f64>());
        let q_im_cm: [f64; 5] =
            std::array::from_fn(|h| 0.25 * (0..4).map(|i| q_im_rail[i][h]).sum::<f64>());
        let mut q11 = [0.0; 11];
        q11[0] = ctx.q_cm;
        for h in 0..5 {
            q11[1 + 2 * h] = (q_re_cm[h] / unblind).clamp(-1.0, 1.0);
            q11[2 + 2 * h] = (q_im_cm[h] / unblind).clamp(-1.0, 1.0);
        }
        let dq_dc = prev_q_cm
            .replace([q11[0], q11[1], q11[2]])
            .map_or(0.0, |prev| q11[0] - prev[0]);
        let scale_h = ctx.scale_dc.max(cm.hold_h);
        let mut dv_int = [0.0; 11];
        dv_int[0] = ctx.scale_cm * self.step_v * q11[0];
        for k in 1..11 {
            dv_int[k] = scale_h * cm.step_h * q11[k];
        }
        let di_cm_int = apply_n(&cm.conductance, dv_int);
        let dv_dc_lead = ctx.scale_cm * self.step_v * (self.p_dc * q11[0] + self.d_dc * dq_dc);
        let di_cm_h_lead: [f64; 10] = std::array::from_fn(|k| {
            cm.lead_conductance[k] * scale_h * cm.step_h * cm.p_h * q11[k + 1]
                + cm.conductance[k + 1][0] * dv_dc_lead
        });
        let dv_diff_int = ctx.q_diff.map(|qd| ctx.scale_diff * self.step_v_diff * qd);
        let dv_diff_lead = ctx
            .q_diff
            .map(|qd| ctx.scale_diff * self.step_v_diff * self.p_diff * qd);
        let di_diff_int = apply(&self.conductance, dv_diff_int);
        let di_diff_lead = apply(&self.conductance, dv_diff_lead);

        let mut out: [Drive; 4] = std::array::from_fn(|i| state[i].i.clone());
        let has_five =
            state.iter().all(|s| s.i.j.len() >= 5) && steps.iter().all(|s| s.1.len() >= 5);
        if has_five {
            for h in 0..5 {
                let dh_mean = (0..4)
                    .fold(Cx::default(), |a, i| a + steps[i].1[h])
                    .scale(0.25 * cm.diff_h_gain);
                let qdr: [f64; 4] =
                    std::array::from_fn(|i| (q_re_rail[i][h] - q_re_cm[h]).clamp(-1.0, 1.0));
                let qdi: [f64; 4] =
                    std::array::from_fn(|i| (q_im_rail[i][h] - q_im_cm[h]).clamp(-1.0, 1.0));
                let qdr_m = 0.25 * qdr.iter().sum::<f64>();
                let qdi_m = 0.25 * qdi.iter().sum::<f64>();
                let cm_int = Cx::new(di_cm_int[1 + 2 * h], di_cm_int[2 + 2 * h]);
                let cm_lead = Cx::new(di_cm_h_lead[2 * h], di_cm_h_lead[2 * h + 1]);
                for i in 0..4 {
                    let dj_diff = Cx::new(qdr[i] - qdr_m, qdi[i] - qdi_m) * dh_mean;
                    state[i].i.j[h] = state[i].i.j[h] + dj_diff + cm_int;
                    out[i].j[h] = state[i].i.j[h] + dj_diff.scale(ctx.slow_p) + cm_lead;
                }
            }
        }
        for i in 0..4 {
            state[i].i.dc += di_cm_int[0] + di_diff_int[i];
            out[i].dc = state[i].i.dc + cm.conductance[0][0] * dv_dc_lead + di_diff_lead[i];
        }
        out
    }
}

#[cfg(test)]
#[path = "bank_slow_gdc_c4_tests.rs"]
mod tests;

#[cfg(test)]
#[path = "bank_slow_gdc_c4_cm11_tests.rs"]
mod cm11_tests;
