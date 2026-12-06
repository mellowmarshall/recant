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
}

fn voltage(cs: &[Vec<Cycle>; 4], lo: usize, hi: usize) -> [f64; 4] {
    std::array::from_fn(|i| cs[i][lo..hi].iter().map(|c| c.v[0].re).sum::<f64>() / (hi - lo) as f64)
}

impl MultiBench {
    #[doc = "Measure four basis steps, common and checkerboard steps against a matched zero-step run."]
    pub fn measure_modes(&self) -> Result<ModeResponse, String> {
        let inputs = [
            [0.0; 4],
            [1.0, 0.0, 0.0, 0.0],
            [0.0, 1.0, 0.0, 0.0],
            [0.0, 0.0, 1.0, 0.0],
            [0.0, 0.0, 0.0, 1.0],
            [1.0; 4],
            [1.0, -1.0, 1.0, -1.0],
        ];
        let legs = std::thread::scope(|scope| {
            let handles: Vec<_> = inputs.iter().enumerate().map(|(leg, input)| {
                scope.spawn(recant_meter::carry(move || {
                    let mut drives = self.eq.clone();
                    for (i, d) in drives.iter_mut().enumerate() {
                        d.dc += PROBE * input[i];
                    }
                    let mut all: [Vec<Cycle>; 4] = std::array::from_fn(|_| Vec::new());
                    let mut state = None;
                    for first in [0, 32] {
                        let seg = self.segment(&drives, [0.0; 4], (32, first, CLOSED_STEPS), state.as_ref(), [0.0; 4])?;
                        let jump = match &state {
                            Some(prev) => state_jump(prev, &seg.start)?,
                            None => 0.0,
                        };
                        if jump > 1e-12 {
                            return Err(format!("mode leg {leg} restart jump {jump:e}"));
                        }
                        println!("MODE_PROGRESS leg={leg} cycles={} mean_V={:?} RSS_bytes={} wall_s={:.3} jump_V={jump:e}", first + 32, voltage(&seg.cycles, 0, 32), seg.peak, seg.wall);
                        for (dst, src) in all.iter_mut().zip(seg.cycles) {
                            dst.extend(src);
                        }
                        state = Some(seg.end);
                    }
                    Ok(all)
                }))
            }).collect();
            handles
                .into_iter()
                .map(|h| h.join().expect("live mode worker"))
                .collect::<Result<Vec<_>, String>>()
        })?;
        for (leg, cs) in legs.iter().enumerate() {
            for (lo, hi) in [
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
            ] {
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
                println!(
                    "MODE leg={leg} cycles={lo}..{hi} input_nA={:?} delta_dc_mV={dv:?} delta_h1_mV={h1:?}",
                    inputs[leg].map(|x| x * PROBE * 1e9)
                );
            }
        }
        let conductance = |lo, hi| {
            let base = voltage(&legs[0], lo, hi);
            let r = std::array::from_fn(|i| {
                std::array::from_fn(|j| (voltage(&legs[j + 1], lo, hi)[i] - base[i]) / PROBE)
            });
            inverse(r)
        };
        let mode = |leg: usize| {
            let base = voltage(&legs[0], 0, 32);
            let v = voltage(&legs[leg], 0, 32);
            PROBE
                / (v.into_iter()
                    .zip(base)
                    .zip(inputs[leg])
                    .map(|((v, b), s)| (v - b) * s)
                    .sum::<f64>()
                    / 4.0)
        };
        let result = ModeResponse {
            g_mean32: conductance(0, 32)?,
            g_end32: conductance(28, 32)?,
            g_end64: conductance(60, 64)?,
            cm_mean32: mode(5),
            diff_mean32: mode(6),
        };
        println!(
            "MODE_CAL G_mean32_S={:?} G_end32_S={:?} G_end64_S={:?} G_cm_mean32_S={:.12e} G_diff_mean32_S={:.12e}",
            result.g_mean32, result.g_end32, result.g_end64, result.cm_mean32, result.diff_mean32
        );
        Ok(result)
    }
}
