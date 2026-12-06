use crate::bank::Cx;
use crate::bank_slow_gdc_deck::CLOSED_STEPS;
use crate::bank_slow_gdc_full::state_jump;
use crate::bank_slow_gdc_multi::MultiBench;
use crate::bank_slow_gdc_multi_cal::inverse;
use crate::bank_slow_run::Cycle;

#[doc = "Current perturbation per driven rail, amperes."]
pub const PROBE: f64 = 100e-9;

#[doc = "Finite-window conductance measured from matched live current steps."]
pub struct ModeResponse {
    #[doc = "Inverse response averaged over cycles 0 through 31, siemens."]
    pub g_mean32: [[f64; 4]; 4],
    #[doc = "Inverse response averaged over cycles 28 through 31, siemens."]
    pub g_end32: [[f64; 4]; 4],
    #[doc = "Inverse response averaged over cycles 60 through 63, siemens."]
    pub g_end64: [[f64; 4]; 4],
    #[doc = "Direct common-mode conductance over the first 32 cycles, siemens."]
    pub cm_mean32: f64,
    #[doc = "Direct checkerboard conductance over the first 32 cycles, siemens."]
    pub diff_mean32: f64,
    #[doc = "Common-mode 3x3 (DC, k=1 Re, k=1 Im) resistance over cycles 0..32, ohms."]
    pub r_cm3_mean32: [[f64; 3]; 3],
    #[doc = "Common-mode 3x3 (DC, k=1 Re, k=1 Im) resistance over cycles 28..32, ohms."]
    pub r_cm3_end32: [[f64; 3]; 3],
    #[doc = "Common-mode 3x3 (DC, k=1 Re, k=1 Im) resistance over cycles 60..64, ohms."]
    pub r_cm3_end64: [[f64; 3]; 3],
    #[doc = "Inverse common-mode 3x3 conductance over cycles 0..32, siemens."]
    pub g_cm3_mean32: [[f64; 3]; 3],
    #[doc = "Inverse common-mode 3x3 conductance over cycles 28..32, siemens."]
    pub g_cm3_end32: [[f64; 3]; 3],
    #[doc = "Inverse common-mode 3x3 conductance over cycles 60..64, siemens."]
    pub g_cm3_end64: [[f64; 3]; 3],
}

#[doc = "Invert a 3x3 matrix with partial pivoting."]
pub fn inverse3(mut a: [[f64; 3]; 3]) -> Result<[[f64; 3]; 3], String> {
    let mut out = std::array::from_fn(|i| std::array::from_fn(|j| if i == j { 1.0 } else { 0.0 }));
    for col in 0..3 {
        let pivot = (col..3)
            .max_by(|&i, &j| a[i][col].abs().total_cmp(&a[j][col].abs()))
            .unwrap();
        a.swap(col, pivot);
        out.swap(col, pivot);
        let scale = a[col][col];
        if !scale.is_finite() || scale.abs() < 1e-12 {
            return Err("singular 3x3 common-mode response matrix".into());
        }
        for j in 0..3 {
            a[col][j] /= scale;
            out[col][j] /= scale;
        }
        for i in 0..3 {
            if i == col {
                continue;
            }
            let f = a[i][col];
            for j in 0..3 {
                a[i][j] -= f * a[col][j];
                out[i][j] -= f * out[col][j];
            }
        }
    }
    if out.iter().flatten().any(|v| !v.is_finite()) {
        return Err("nonfinite 3x3 conductance matrix".into());
    }
    Ok(out)
}

fn voltage(cs: &[Vec<Cycle>; 4], lo: usize, hi: usize) -> [f64; 4] {
    std::array::from_fn(|i| cs[i][lo..hi].iter().map(|c| c.v[0].re).sum::<f64>() / (hi - lo) as f64)
}

fn h1_voltage(cs: &[Vec<Cycle>; 4], lo: usize, hi: usize) -> [Cx; 4] {
    std::array::from_fn(|i| {
        cs[i][lo..hi]
            .iter()
            .fold(Cx::default(), |acc, c| acc + c.v[1])
            .scale(1.0 / (hi - lo) as f64)
    })
}

fn cm3_delta(cs: &[Vec<Cycle>; 4], base: &[Vec<Cycle>; 4], lo: usize, hi: usize) -> [f64; 3] {
    let dc0 = voltage(base, lo, hi);
    let dc1 = voltage(cs, lo, hi);
    let h0 = h1_voltage(base, lo, hi);
    let h1 = h1_voltage(cs, lo, hi);
    let d_dc = (0..4).map(|i| dc1[i] - dc0[i]).sum::<f64>() / 4.0;
    let d_h1 = (0..4)
        .fold(Cx::default(), |acc, i| acc + (h1[i] - h0[i]))
        .scale(0.25);
    [d_dc, d_h1.re, d_h1.im]
}

#[derive(Clone, Copy)]
enum ProbeInput {
    Dc([f64; 4]),
    CmH1(Cx),
}

impl MultiBench {
    #[doc = "Measure 4x4 DC basis, common/checker steps, and 3x3 common-mode (DC, k=1) steps."]
    pub fn measure_modes(&self) -> Result<ModeResponse, String> {
        let inputs = [
            ProbeInput::Dc([0.0; 4]),
            ProbeInput::Dc([1.0, 0.0, 0.0, 0.0]),
            ProbeInput::Dc([0.0, 1.0, 0.0, 0.0]),
            ProbeInput::Dc([0.0, 0.0, 1.0, 0.0]),
            ProbeInput::Dc([0.0, 0.0, 0.0, 1.0]),
            ProbeInput::Dc([1.0; 4]),
            ProbeInput::Dc([1.0, -1.0, 1.0, -1.0]),
            ProbeInput::CmH1(Cx::new(1.0, 0.0)),
            ProbeInput::CmH1(Cx::new(0.0, 1.0)),
        ];
        let legs = std::thread::scope(|scope| {
            let handles: Vec<_> = inputs
                .iter()
                .enumerate()
                .map(|(leg, &input)| {
                    scope.spawn(recant_meter::carry(move || {
                        let mut drives = self.eq.clone();
                        match input {
                            ProbeInput::Dc(weights) => {
                                for (i, d) in drives.iter_mut().enumerate() {
                                    d.dc += PROBE * weights[i];
                                }
                            }
                            ProbeInput::CmH1(step) => {
                                for d in &mut drives {
                                    let Some(h1) = d.j.first_mut() else {
                                        return Err("missing k=1 harmonic drive".into());
                                    };
                                    *h1 = *h1 + step.scale(PROBE);
                                }
                            }
                        }
                        let mut all: [Vec<Cycle>; 4] = std::array::from_fn(|_| Vec::new());
                        let mut state = None;
                        for first in [0, 32] {
                            let seg = self.segment(
                                &drives,
                                [0.0; 4],
                                (32, first, CLOSED_STEPS),
                                state.as_ref(),
                                [0.0; 4],
                            )?;
                            let jump = match &state {
                                Some(prev) => state_jump(prev, &seg.start)?,
                                None => 0.0,
                            };
                            if jump > 1e-12 {
                                return Err(format!("mode leg {leg} restart jump {jump:e}"));
                            }
                            println!(
                                "MODE_PROGRESS leg={leg} cycles={} mean_V={:?} RSS_bytes={} wall_s={:.3} jump_V={jump:e}",
                                first + 32,
                                voltage(&seg.cycles, 0, 32),
                                seg.peak,
                                seg.wall
                            );
                            for (dst, src) in all.iter_mut().zip(seg.cycles) {
                                dst.extend(src);
                            }
                            state = Some(seg.end);
                        }
                        Ok(all)
                    }))
                })
                .collect();
            handles
                .into_iter()
                .map(|h| h.join().expect("live mode worker"))
                .collect::<Result<Vec<_>, String>>()
        })?;
        let windows = [
            (0, 1),
            (0, 4),
            (4, 8),
            (8, 16),
            (16, 24),
            (24, 32),
            (32, 40),
            (40, 48),
            (48, 56),
            (56, 64),
            (0, 32),
            (28, 32),
            (32, 64),
            (60, 64),
        ];
        for (leg, cs) in legs.iter().enumerate() {
            for (lo, hi) in windows {
                let base = voltage(&legs[0], lo, hi);
                let dv =
                    std::array::from_fn::<_, 4, _>(|i| (voltage(cs, lo, hi)[i] - base[i]) * 1e3);
                let h1 = std::array::from_fn::<_, 4, _>(|i| {
                    cs[i][lo..hi]
                        .iter()
                        .zip(&legs[0][i][lo..hi])
                        .map(|(a, b)| (a.v[1] - b.v[1]).abs())
                        .sum::<f64>()
                        * 1e3
                        / (hi - lo) as f64
                });
                let cm3 = cm3_delta(cs, &legs[0], lo, hi).map(|v| v * 1e3);
                match inputs[leg] {
                    ProbeInput::Dc(weights) => println!(
                        "MODE leg={leg} cycles={lo}..{hi} input_nA={:?} delta_dc_mV={dv:?} delta_h1_mV={h1:?} cm3_mV={cm3:?}",
                        weights.map(|x| x * PROBE * 1e9)
                    ),
                    ProbeInput::CmH1(step) => println!(
                        "MODE_H1 leg={leg} cycles={lo}..{hi} input_h1_nA=[{:.1}, {:.1}] delta_dc_mV={dv:?} cm3_mV={cm3:?}",
                        step.re * PROBE * 1e9,
                        step.im * PROBE * 1e9
                    ),
                }
            }
        }
        let conductance = |lo, hi| {
            let base = voltage(&legs[0], lo, hi);
            let r = std::array::from_fn(|i| {
                std::array::from_fn(|j| (voltage(&legs[j + 1], lo, hi)[i] - base[i]) / PROBE)
            });
            inverse(r)
        };
        let cm3_resistance = |lo, hi| -> [[f64; 3]; 3] {
            let cols = [5, 7, 8].map(|leg| cm3_delta(&legs[leg], &legs[0], lo, hi));
            std::array::from_fn(|row| std::array::from_fn(|col| cols[col][row] / PROBE))
        };
        let mode = |leg: usize, weights: [f64; 4]| {
            let base = voltage(&legs[0], 0, 32);
            let v = voltage(&legs[leg], 0, 32);
            PROBE
                / (v.into_iter()
                    .zip(base)
                    .zip(weights)
                    .map(|((v, b), s)| (v - b) * s)
                    .sum::<f64>()
                    / 4.0)
        };
        let r_cm3_mean32 = cm3_resistance(0, 32);
        let r_cm3_end32 = cm3_resistance(28, 32);
        let r_cm3_end64 = cm3_resistance(60, 64);
        let g_cm3_mean32 = inverse3(r_cm3_mean32)?;
        let g_cm3_end32 = inverse3(r_cm3_end32)?;
        let g_cm3_end64 = inverse3(r_cm3_end64)?;
        let result = ModeResponse {
            g_mean32: conductance(0, 32)?,
            g_end32: conductance(28, 32)?,
            g_end64: conductance(60, 64)?,
            cm_mean32: mode(5, [1.0; 4]),
            diff_mean32: mode(6, [1.0, -1.0, 1.0, -1.0]),
            r_cm3_mean32,
            r_cm3_end32,
            r_cm3_end64,
            g_cm3_mean32,
            g_cm3_end32,
            g_cm3_end64,
        };
        println!(
            "MODE_CAL G_mean32_S={:?} G_end32_S={:?} G_end64_S={:?} G_cm_mean32_S={:.12e} G_diff_mean32_S={:.12e}",
            result.g_mean32, result.g_end32, result.g_end64, result.cm_mean32, result.diff_mean32
        );
        println!(
            "MODE_CM3_CAL R_mean32={:?} R_end32={:?} R_end64={:?} G_mean32={:?} G_end32={:?} G_end64={:?}",
            result.r_cm3_mean32,
            result.r_cm3_end32,
            result.r_cm3_end64,
            result.g_cm3_mean32,
            result.g_cm3_end32,
            result.g_cm3_end64
        );
        Ok(result)
    }
}

#[cfg(test)]
mod tests {
    use super::inverse3;
    use crate::bank_slow_gdc_c4::apply3;

    #[test]
    fn inverse3_reconstructs_identity_and_rejects_singular() {
        let a = [
            [16.9e3, 4.2e3, -0.8e3],
            [11.7e3, 18.5e3, 2.1e3],
            [0.5e3, -2.1e3, 18.5e3],
        ];
        let inv = inverse3(a).unwrap();
        for j in 0..3 {
            let basis = std::array::from_fn(|i| if i == j { 1.0 } else { 0.0 });
            for (got, want) in apply3(&a, apply3(&inv, basis)).into_iter().zip(basis) {
                assert!((got - want).abs() < 1e-12, "{got} != {want}");
            }
        }
        assert!(inverse3([[1.0; 3]; 3]).is_err());
        assert!(inverse3([[f64::NAN, 0.0, 0.0], [0.0, 1.0, 0.0], [0.0, 0.0, 1.0]]).is_err());
    }
}
