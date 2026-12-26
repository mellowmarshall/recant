#![doc = "Dual-rail photonic link evaluation, SNR and bit-error margin metrics, and deterministic sweeps."]

use crate::photonic::{Complex, MziNoiseModel, PhotonicError, power_ratio_db};
use crate::photonic_mesh::{MAX_PHOTONIC_MODES, PhotonicMesh, PropagationResult};

#[doc = "Per-bit optical detection metrics for one dual-rail bit `(rail_0, rail_1)`."]
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct DualRailBitMetrics {
    #[doc = "Logical bit index in `0..num_bits`."]
    pub bit_index: usize,
    #[doc = "Expected logical output value for this dual-rail bit."]
    pub expected: bool,
    #[doc = "Detected logical output value (`rail_1_power > rail_0_power`)."]
    pub detected: bool,
    #[doc = "Optical power on the expected bright rail."]
    pub signal_power: f64,
    #[doc = "Leakage optical power on the expected dark rail."]
    pub dark_power: f64,
    #[doc = "Extinction ratio `10 * log10(signal_power / dark_power)`, dB."]
    pub extinction_ratio_db: f64,
    #[doc = "Optical SNR `10 * log10(signal_power / (dark_power + detector_noise_floor))`, dB."]
    pub snr_db: f64,
    #[doc = "Normalized bit-error margin `(signal_power - dark_power - detector_noise_floor) / bit_input_power`."]
    pub bit_error_margin: f64,
}

#[doc = "Aggregated dual-rail photonic link evaluation including worst-case extinction ratio, SNR, and bit-error margin."]
#[derive(Debug, Clone, PartialEq)]
pub struct DualRailReport {
    #[doc = "Underlying forward propagation amplitudes, powers, and total optical power loss."]
    pub propagation: PropagationResult,
    #[doc = "Per-bit optical detection and margin metrics."]
    pub per_bit: Vec<DualRailBitMetrics>,
    #[doc = "Minimum extinction ratio across all dual-rail bits, dB."]
    pub worst_extinction_ratio_db: f64,
    #[doc = "Minimum optical SNR across all dual-rail bits, dB."]
    pub worst_snr_db: f64,
    #[doc = "Worst-case normalized bit-error margin across all dual-rail bits."]
    pub worst_bit_error_margin: f64,
    #[doc = "Whether every dual-rail bit decoded to its expected logical value with positive margin."]
    pub all_bits_correct: bool,
    #[doc = "Normalized complex state fidelity `|<psi_ideal | psi_out>|^2 / (P_ideal * P_out)` against the ideal lossless pass."]
    pub state_fidelity: f64,
}

#[doc = "One sample point in a deterministic photonic parameter sweep."]
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct PhotonicSweepPoint {
    #[doc = "Swept perturbation parameter value (kelvin, radians, or dB)."]
    pub parameter_value: f64,
    #[doc = "Total optical power loss through the mesh, dB."]
    pub total_loss_db: f64,
    #[doc = "Worst-case dual-rail extinction ratio across bits, dB."]
    pub worst_extinction_ratio_db: f64,
    #[doc = "Worst-case dual-rail optical SNR across bits, dB."]
    pub worst_snr_db: f64,
    #[doc = "Worst-case normalized dual-rail bit-error margin."]
    pub worst_bit_error_margin: f64,
    #[doc = "Whether all dual-rail bits remained correctly decoded with positive margin."]
    pub all_bits_correct: bool,
}

#[doc = "Encode a logical bit vector into normalized dual-rail complex optical amplitudes (`sum |amp|^2 == 1.0`)."]
pub fn dual_rail_input(bits: &[bool]) -> Result<Vec<Complex>, PhotonicError> {
    if bits.is_empty() || bits.len() * 2 > MAX_PHOTONIC_MODES {
        return Err(PhotonicError::InvalidModeCount);
    }
    let amp = (bits.len() as f64).sqrt().recip();
    let mut state = vec![Complex::zero(); bits.len() * 2];
    for (idx, &bit) in bits.iter().enumerate() {
        state[2 * idx + usize::from(bit)] = Complex::new(amp, 0.0);
    }
    Ok(state)
}

impl PhotonicMesh {
    #[doc = "Evaluate a dual-rail logical input word against expected outputs under `noise`."]
    pub fn evaluate_dual_rail(
        &self,
        input_bits: &[bool],
        expected_bits: &[bool],
        noise: &MziNoiseModel,
    ) -> Result<DualRailReport, PhotonicError> {
        if !self.num_modes().is_multiple_of(2) {
            return Err(PhotonicError::InvalidModeCount);
        }
        let num_bits = self.num_modes() / 2;
        if input_bits.len() != num_bits || expected_bits.len() != num_bits {
            return Err(PhotonicError::LengthMismatch);
        }
        let input_state = dual_rail_input(input_bits)?;
        let propagation = self.propagate_forward(&input_state, noise)?;
        let ideal = self.propagate_forward(&input_state, &MziNoiseModel::ideal())?;
        let bit_in = propagation.input_power / (num_bits as f64);
        let mut per_bit = Vec::with_capacity(num_bits);
        let (mut worst_er, mut worst_snr, mut worst_margin) =
            (f64::INFINITY, f64::INFINITY, f64::INFINITY);
        let mut all_bits_correct = true;
        for (bit_index, &expected) in expected_bits.iter().enumerate() {
            let p0 = propagation.output_powers[2 * bit_index];
            let p1 = propagation.output_powers[2 * bit_index + 1];
            let (sig, dark) = if expected { (p1, p0) } else { (p0, p1) };
            let detected = p1 > p0;
            let er_db = power_ratio_db(sig, dark);
            let snr_db = power_ratio_db(sig, dark + noise.detector_noise_floor);
            let margin = (sig - dark - noise.detector_noise_floor) / bit_in;
            if detected != expected || margin <= 0.0 {
                all_bits_correct = false;
            }
            worst_er = worst_er.min(er_db);
            worst_snr = worst_snr.min(snr_db);
            worst_margin = worst_margin.min(margin);
            per_bit.push(DualRailBitMetrics {
                bit_index,
                expected,
                detected,
                signal_power: sig,
                dark_power: dark,
                extinction_ratio_db: er_db,
                snr_db,
                bit_error_margin: margin,
            });
        }
        let overlap = ideal
            .output_amplitudes
            .iter()
            .zip(&propagation.output_amplitudes)
            .fold(Complex::zero(), |acc, (a, b)| acc + a.conj() * *b);
        let denom = ideal.output_power * propagation.output_power;
        let state_fidelity = if denom > 0.0 {
            (overlap.norm_sq() / denom).min(1.0)
        } else {
            0.0
        };
        Ok(DualRailReport {
            propagation,
            per_bit,
            worst_extinction_ratio_db: worst_er,
            worst_snr_db: worst_snr,
            worst_bit_error_margin: worst_margin,
            all_bits_correct,
            state_fidelity,
        })
    }

    #[doc = "Deterministically sweep a noise-model perturbation over `values` on a dual-rail link."]
    pub fn sweep_noise(
        &self,
        input_bits: &[bool],
        expected_bits: &[bool],
        base_noise: &MziNoiseModel,
        values: &[f64],
        mutate: impl Fn(MziNoiseModel, f64) -> MziNoiseModel,
    ) -> Result<Vec<PhotonicSweepPoint>, PhotonicError> {
        if values.is_empty() {
            return Err(PhotonicError::EmptySweep);
        }
        let mut out = Vec::with_capacity(values.len());
        for &val in values {
            let noise = mutate(*base_noise, val);
            let report = self.evaluate_dual_rail(input_bits, expected_bits, &noise)?;
            out.push(PhotonicSweepPoint {
                parameter_value: val,
                total_loss_db: report.propagation.total_loss_db,
                worst_extinction_ratio_db: report.worst_extinction_ratio_db,
                worst_snr_db: report.worst_snr_db,
                worst_bit_error_margin: report.worst_bit_error_margin,
                all_bits_correct: report.all_bits_correct,
            });
        }
        Ok(out)
    }

    #[doc = "Deterministically sweep temperature drift `delta_temps_k` (K) over a dual-rail link."]
    pub fn sweep_thermal_drift(
        &self,
        input_bits: &[bool],
        expected_bits: &[bool],
        base_noise: &MziNoiseModel,
        delta_temps_k: &[f64],
    ) -> Result<Vec<PhotonicSweepPoint>, PhotonicError> {
        self.sweep_noise(
            input_bits,
            expected_bits,
            base_noise,
            delta_temps_k,
            |mut n, dt| {
                n.delta_temp_k = dt;
                n
            },
        )
    }

    #[doc = "Deterministically sweep internal phase error `delta_thetas_rad` (rad) over a dual-rail link."]
    pub fn sweep_phase_error(
        &self,
        input_bits: &[bool],
        expected_bits: &[bool],
        base_noise: &MziNoiseModel,
        delta_thetas_rad: &[f64],
    ) -> Result<Vec<PhotonicSweepPoint>, PhotonicError> {
        self.sweep_noise(
            input_bits,
            expected_bits,
            base_noise,
            delta_thetas_rad,
            |mut n, dt| {
                n.delta_theta_rad = dt;
                n
            },
        )
    }

    #[doc = "Deterministically sweep per-MZI insertion loss `loss_db_values` (dB) over a dual-rail link."]
    pub fn sweep_insertion_loss(
        &self,
        input_bits: &[bool],
        expected_bits: &[bool],
        base_noise: &MziNoiseModel,
        loss_db_values: &[f64],
    ) -> Result<Vec<PhotonicSweepPoint>, PhotonicError> {
        self.sweep_noise(
            input_bits,
            expected_bits,
            base_noise,
            loss_db_values,
            |mut n, loss| {
                n.mzi_insertion_loss_db = loss;
                n
            },
        )
    }
}
