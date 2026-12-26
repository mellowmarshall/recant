//! Per-device fabrication draws and paired full-matrix propagation.

use std::f64::consts::PI;

use crate::photonic::{Complex, MziGate, MziNoiseModel, PhotonicError, quantize_phase_rad};
use crate::photonic_mesh::PhotonicMesh;
use crate::photonic_mzi::MziMatrix2x2;

use super::YieldConfig;

/// SplitMix64 with a fixed four draws per MZI, including zero-variance axes.
struct Process(u64);

impl Process {
    /// Center a 53-bit uniform draw and scale to the requested standard deviation.
    fn offset(&mut self, sigma: f64) -> f64 {
        self.0 = self.0.wrapping_add(0x9e37_79b9_7f4a_7c15);
        let mut z = self.0;
        z = (z ^ (z >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
        let u = ((z ^ (z >> 31)) >> 11) as f64 / (1_u64 << 53) as f64;
        (2.0 * u - 1.0) * 3.0_f64.sqrt() * sigma
    }

    fn draw(&mut self, cfg: YieldConfig) -> MziNoiseModel {
        MziNoiseModel {
            delta_theta_rad: self.offset(cfg.sigma_phase_rad),
            delta_phi_rad: self.offset(cfg.sigma_phase_rad),
            coupler_in_split: 0.5 + self.offset(cfg.sigma_kappa),
            coupler_out_split: 0.5 + self.offset(cfg.sigma_kappa),
            phase_dac_bits: Some(cfg.phase_dac_bits),
            d_phi_d_t_rad_per_k: cfg.tech.default_d_phi_d_t_rad_per_k(),
            delta_temp_k: cfg.delta_temp_k,
            ..MziNoiseModel::ideal()
        }
    }
}

/// A differential heater can correct either sign. Charge the absolute
/// change in commanded phase after rounding both setpoints to the DAC grid.
fn trim(gate: &MziGate, noise: &MziNoiseModel) -> Result<(MziGate, f64), PhotonicError> {
    let q = |angle| quantize_phase_rad(angle, noise.phase_dac_bits);
    let mut corrected = *gate;
    corrected.theta_rad -= noise.delta_theta_rad;
    corrected.phi_rad -= noise.delta_phi_rad;
    let radians = (q(corrected.theta_rad)? - q(gate.theta_rad)?).abs()
        + (q(corrected.phi_rad)? - q(gate.phi_rad)?).abs();
    Ok((corrected, radians))
}

/// Each MZI acts on two rows of the transfer matrix, sharing its physical
/// errors across every basis input and both trim policies.
fn apply(
    rows: &mut [Vec<Complex>],
    gate: &MziGate,
    noise: &MziNoiseModel,
) -> Result<(), PhotonicError> {
    let matrix = MziMatrix2x2::from_gate(gate, noise)?;
    let (before, after) = rows.split_at_mut(gate.lower_mode);
    for (a, b) in before[gate.upper_mode].iter_mut().zip(&mut after[0]) {
        (*a, *b) = matrix.apply_forward(*a, *b);
    }
    Ok(())
}

fn fidelity(ideal: &[Vec<Complex>], actual: &[Vec<Complex>]) -> Result<f64, PhotonicError> {
    let mut trace = Complex::zero();
    let (mut lhs, mut rhs) = (0.0, 0.0);
    for (&a, &b) in ideal.iter().flatten().zip(actual.iter().flatten()) {
        trace = trace + a.conj() * b;
        lhs += a.norm_sq();
        rhs += b.norm_sq();
    }
    let f = trace.norm_sq() / (lhs * rhs);
    if !f.is_finite() {
        return Err(PhotonicError::NonFiniteInput);
    }
    Ok(f.clamp(0.0, 1.0))
}

pub(super) fn sample(
    mesh: &PhotonicMesh,
    ideal: &[Vec<Complex>],
    cfg: YieldConfig,
) -> Result<(Vec<f64>, Vec<f64>, f64), PhotonicError> {
    let mut process = Process(cfg.seed);
    let mut raw = Vec::with_capacity(cfg.samples);
    let mut trimmed = Vec::with_capacity(cfg.samples);
    let mut trim_rad = 0.0;
    let mut a = vec![vec![Complex::zero(); mesh.num_modes()]; mesh.num_modes()];
    let mut b = a.clone();
    for _ in 0..cfg.samples {
        for (i, row) in a.iter_mut().enumerate() {
            row.fill(Complex::zero());
            row[i] = Complex::one();
        }
        b.clone_from(&a);
        for gate in mesh.stages().iter().flat_map(|stage| &stage.mzis) {
            let noise = process.draw(cfg);
            let (corrected, cost) = trim(gate, &noise)?;
            trim_rad += cost;
            apply(&mut a, gate, &noise)?;
            apply(&mut b, &corrected, &noise)?;
        }
        raw.push(fidelity(ideal, &a)?);
        trimmed.push(fidelity(ideal, &b)?);
    }
    Ok((raw, trimmed, trim_rad * cfg.trim_w_per_pi / PI))
}
