use crate::bank::Cx;
use crate::bank_slow_block::BLOCK;
use crate::bank_slow_gdc_bench::{LAW, LOOP};
use crate::bank_slow_gdc_deck::CLOSED_STEPS;
use crate::bank_slow_gdc_full::state_jump;
use crate::bank_slow_gdc_multi::MultiBench;
use crate::bank_slow_gdc_multi_cal::inverse;
use crate::bank_slow_run::Cycle;

#[doc = "Current perturbation per driven rail, amperes."]
pub const PROBE: f64 = 100e-9;

#[doc = "Odd harmonic orders coupled in the 11-channel common-mode basis."]
pub const CM11_HARMS: [usize; 5] = [1, 3, 5, 7, 9];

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
    #[doc = "Common-mode 11x11 (DC, k=1..9 Re/Im) resistance over cycles 28..32, ohms."]
    pub r_cm11_end32: [[f64; 11]; 11],
    #[doc = "Common-mode 11x11 (DC, k=1..9 Re/Im) resistance over cycles 60..64, ohms."]
    pub r_cm11_end64: [[f64; 11]; 11],
    #[doc = "Inverse common-mode 11x11 conductance over cycles 60..64, siemens."]
    pub g_cm11_end64: [[f64; 11]; 11],
    #[doc = "Diagonal 32-cycle harmonic lead conductance 1 / R_cm11_end32[k][k] for k=1..10, siemens."]
    pub cm11_lead_s: [f64; 10],
}

#[doc = "Invert an NxN matrix with partial pivoting."]
pub fn inverse_n<const N: usize>(mut a: [[f64; N]; N]) -> Result<[[f64; N]; N], String> {
    let mut out = std::array::from_fn(|i| std::array::from_fn(|j| if i == j { 1.0 } else { 0.0 }));
    for col in 0..N {
        let pivot = (col..N)
            .max_by(|&i, &j| a[i][col].abs().total_cmp(&a[j][col].abs()))
            .unwrap();
        a.swap(col, pivot);
        out.swap(col, pivot);
        let scale = a[col][col];
        if !scale.is_finite() || scale.abs() < 1e-12 {
            return Err(format!("singular {N}x{N} response matrix"));
        }
        for j in 0..N {
            a[col][j] /= scale;
            out[col][j] /= scale;
        }
        for i in 0..N {
            if i == col {
                continue;
            }
            let f = a[i][col];
            for j in 0..N {
                a[i][j] -= f * a[col][j];
                out[i][j] -= f * out[col][j];
            }
        }
    }
    if out.iter().flatten().any(|v| !v.is_finite()) {
        return Err(format!("nonfinite {N}x{N} conductance matrix"));
    }
    Ok(out)
}

#[doc = "Invert a 3x3 matrix with partial pivoting."]
pub fn inverse3(a: [[f64; 3]; 3]) -> Result<[[f64; 3]; 3], String> {
    inverse_n(a)
}

fn voltage(cs: &[Vec<Cycle>; 4], lo: usize, hi: usize) -> [f64; 4] {
    std::array::from_fn(|i| cs[i][lo..hi].iter().map(|c| c.v[0].re).sum::<f64>() / (hi - lo) as f64)
}

fn cm11_mean(cs: &[Vec<Cycle>; 4], lo: usize, hi: usize) -> [f64; 11] {
    let scale = 1.0 / (4.0 * (hi - lo) as f64);
    let mut out = [0.0; 11];
    for rail in cs {
        for c in &rail[lo..hi] {
            out[0] += c.v[0].re;
            for (h, k) in CM11_HARMS.into_iter().enumerate() {
                out[1 + 2 * h] += c.v[k].re;
                out[2 + 2 * h] += c.v[k].im;
            }
        }
    }
    out.map(|x| x * scale)
}

fn cm11_delta(cs: &[Vec<Cycle>; 4], base: &[Vec<Cycle>; 4], lo: usize, hi: usize) -> [f64; 11] {
    let a = cm11_mean(cs, lo, hi);
    let b = cm11_mean(base, lo, hi);
    std::array::from_fn(|k| a[k] - b[k])
}

fn cm3_delta(cs: &[Vec<Cycle>; 4], base: &[Vec<Cycle>; 4], lo: usize, hi: usize) -> [f64; 3] {
    let d = cm11_delta(cs, base, lo, hi);
    [d[0], d[1], d[2]]
}

#[derive(Clone, Copy)]
enum ProbeInput {
    Dc([f64; 4]),
    CmHarm(usize, Cx),
}

impl MultiBench {
    #[doc = "Measure 4x4 DC basis, common/checker steps, and 11x11 common-mode (DC, k=1..9) steps."]
    pub fn measure_modes(&self) -> Result<ModeResponse, String> {
        let (_, dh) = LAW.steps(&LOOP, &self.design, self.stage.tau, &BLOCK);
        if dh.len() < 5
            || dh[1..5]
                .iter()
                .any(|c| !c.abs().is_finite() || c.abs() <= 0.0)
        {
            return Err("11-channel calibration requires five finite nonzero odd harmonics".into());
        }
        let inputs = [
            (ProbeInput::Dc([0.0; 4]), PROBE),
            (ProbeInput::Dc([1.0, 0.0, 0.0, 0.0]), PROBE),
            (ProbeInput::Dc([0.0, 1.0, 0.0, 0.0]), PROBE),
            (ProbeInput::Dc([0.0, 0.0, 1.0, 0.0]), PROBE),
            (ProbeInput::Dc([0.0, 0.0, 0.0, 1.0]), PROBE),
            (ProbeInput::Dc([1.0; 4]), PROBE),
            (ProbeInput::Dc([1.0, -1.0, 1.0, -1.0]), PROBE),
            (ProbeInput::CmHarm(0, Cx::new(1.0, 0.0)), PROBE),
            (ProbeInput::CmHarm(0, Cx::new(0.0, 1.0)), PROBE),
            (ProbeInput::CmHarm(1, Cx::new(1.0, 0.0)), 4.0 * dh[1].abs()),
            (ProbeInput::CmHarm(1, Cx::new(0.0, 1.0)), 4.0 * dh[1].abs()),
            (ProbeInput::CmHarm(2, Cx::new(1.0, 0.0)), 4.0 * dh[2].abs()),
            (ProbeInput::CmHarm(2, Cx::new(0.0, 1.0)), 4.0 * dh[2].abs()),
            (ProbeInput::CmHarm(3, Cx::new(1.0, 0.0)), 4.0 * dh[3].abs()),
            (ProbeInput::CmHarm(3, Cx::new(0.0, 1.0)), 4.0 * dh[3].abs()),
            (ProbeInput::CmHarm(4, Cx::new(1.0, 0.0)), 4.0 * dh[4].abs()),
            (ProbeInput::CmHarm(4, Cx::new(0.0, 1.0)), 4.0 * dh[4].abs()),
        ];
        let mut legs = Vec::with_capacity(inputs.len());
        for (batch_idx, batch) in inputs.chunks(6).enumerate() {
            let offset = batch_idx * 6;
            let done = std::thread::scope(|scope| {
                let handles: Vec<_> = batch
                    .iter()
                    .enumerate()
                    .map(|(k, &(input, amp))| {
                        let leg = offset + k;
                        scope.spawn(recant_meter::carry(move || {
                            let mut drives = self.eq.clone();
                            match input {
                                ProbeInput::Dc(weights) => {
                                    for (i, d) in drives.iter_mut().enumerate() {
                                        d.dc += amp * weights[i];
                                    }
                                }
                                ProbeInput::CmHarm(h, step) => {
                                    for d in &mut drives {
                                        let Some(jh) = d.j.get_mut(h) else {
                                            return Err(format!("missing harmonic index {h}"));
                                        };
                                        *jh = *jh + step.scale(amp);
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
            legs.extend(done);
        }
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
            let (input, amp) = inputs[leg];
            for (lo, hi) in windows {
                let base = voltage(&legs[0], lo, hi);
                let dv =
                    std::array::from_fn::<_, 4, _>(|i| (voltage(cs, lo, hi)[i] - base[i]) * 1e3);
                let cm3 = cm3_delta(cs, &legs[0], lo, hi).map(|v| v * 1e3);
                match input {
                    ProbeInput::Dc(weights) => {
                        let h1 = std::array::from_fn::<_, 4, _>(|i| {
                            cs[i][lo..hi]
                                .iter()
                                .zip(&legs[0][i][lo..hi])
                                .map(|(a, b)| (a.v[1] - b.v[1]).abs())
                                .sum::<f64>()
                                * 1e3
                                / (hi - lo) as f64
                        });
                        println!(
                            "MODE leg={leg} cycles={lo}..{hi} input_nA={:?} delta_dc_mV={dv:?} delta_h1_mV={h1:?} cm3_mV={cm3:?}",
                            weights.map(|x| x * amp * 1e9)
                        );
                    }
                    ProbeInput::CmHarm(h, step) => println!(
                        "MODE_H{} leg={leg} cycles={lo}..{hi} input_nA=[{:.2}, {:.2}] delta_dc_mV={dv:?} cm3_mV={cm3:?}",
                        CM11_HARMS[h],
                        step.re * amp * 1e9,
                        step.im * amp * 1e9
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
        let cm11_legs = [5, 7, 8, 9, 10, 11, 12, 13, 14, 15, 16];
        let cm11_resistance = |lo, hi| -> [[f64; 11]; 11] {
            let cols = cm11_legs.map(|leg| {
                let d = cm11_delta(&legs[leg], &legs[0], lo, hi);
                let amp = inputs[leg].1;
                d.map(|v| v / amp)
            });
            std::array::from_fn(|row| std::array::from_fn(|col| cols[col][row]))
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
        let r_cm11_end32 = cm11_resistance(28, 32);
        let r_cm11_end64 = cm11_resistance(60, 64);
        let g_cm11_end64 = inverse_n(r_cm11_end64)?;
        let mut cm11_lead_s = [0.0; 10];
        for (k, dst) in cm11_lead_s.iter_mut().enumerate() {
            let r_diag = r_cm11_end32[k + 1][k + 1];
            if !r_diag.is_finite() || r_diag <= 0.0 {
                return Err(format!("non-positive cm11 lead resistance {r_diag:e}"));
            }
            *dst = 1.0 / r_diag;
        }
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
            r_cm11_end32,
            r_cm11_end64,
            g_cm11_end64,
            cm11_lead_s,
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
        println!(
            "MODE_CM11_CAL R_end32_diag={:?} R_end64_diag={:?} lead_s={:?}",
            std::array::from_fn::<_, 11, _>(|k| result.r_cm11_end32[k][k]),
            std::array::from_fn::<_, 11, _>(|k| result.r_cm11_end64[k][k]),
            result.cm11_lead_s
        );
        Ok(result)
    }
}

#[cfg(test)]
mod tests {
    use super::{inverse_n, inverse3};
    use crate::bank_slow_gdc_c4::{apply_n, apply3};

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
        let b: [[f64; 5]; 5] = std::array::from_fn(|i| {
            std::array::from_fn(|j| {
                if i == j {
                    4.0 + i as f64
                } else {
                    0.25 * (i as f64 - j as f64)
                }
            })
        });
        let binv = inverse_n(b).unwrap();
        for j in 0..5 {
            let basis = std::array::from_fn(|i| if i == j { 1.0 } else { 0.0 });
            for (got, want) in apply_n(&b, apply_n(&binv, basis)).into_iter().zip(basis) {
                assert!((got - want).abs() < 1e-12, "{got} != {want}");
            }
        }
    }
}
