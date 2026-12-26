#![doc = "Cascaded multi-stage photonic MZI mesh construction, forward/backward propagation, and unitarity analysis."]

use crate::photonic::{
    Complex, MziGate, MziMatrix2x2, MziNoiseModel, PhotonicError, loss_db_to_amplitude_gain,
};

pub use crate::photonic_eval::{
    DualRailBitMetrics, DualRailReport, PhotonicSweepPoint, dual_rail_input,
};

#[doc = "Maximum optical mode count accepted by a photonic mesh to keep allocations bounded."]
pub const MAX_PHOTONIC_MODES: usize = 1024;

#[doc = "Maximum cascaded stage count accepted by a photonic mesh."]
pub const MAX_PHOTONIC_STAGES: usize = 4096;

#[doc = "Maximum optical mode count accepted for dense `N x N` transfer-matrix materialization."]
pub const MAX_MATRIX_MODES: usize = 64;

#[doc = "One cascaded optical stage: a layer of disjoint 2x2 MZIs followed by disjoint passive waveguide crossings."]
#[derive(Debug, Clone, PartialEq)]
pub struct MeshStage {
    #[doc = "Disjoint programmable 2x2 MZIs acting in parallel during this stage."]
    pub mzis: Vec<MziGate>,
    #[doc = "Disjoint passive waveguide crossings `(mode_a, mode_b)` applied after the MZI layer."]
    pub crossings: Vec<(usize, usize)>,
}

impl MeshStage {
    #[doc = "Construct a photonic mesh stage from parallel MZIs and passive waveguide crossings."]
    pub fn new(mzis: Vec<MziGate>, crossings: Vec<(usize, usize)>) -> Self {
        Self { mzis, crossings }
    }
}

#[doc = "Cascaded multi-stage photonic MZI optical mesh supporting dual-rail logic and forward/backward propagation."]
#[derive(Debug, Clone, PartialEq)]
pub struct PhotonicMesh {
    num_modes: usize,
    stages: Vec<MeshStage>,
}

#[doc = "Complex field and optical power summary of one forward or backward mesh propagation."]
#[derive(Debug, Clone, PartialEq)]
pub struct PropagationResult {
    #[doc = "Output complex optical amplitudes `(re, im)` per waveguide mode."]
    pub output_amplitudes: Vec<Complex>,
    #[doc = "Output optical power `|amp|^2` per waveguide mode."]
    pub output_powers: Vec<f64>,
    #[doc = "Total optical power injected at the input ports."]
    pub input_power: f64,
    #[doc = "Total optical power emerging at the output ports."]
    pub output_power: f64,
    #[doc = "Total optical power insertion loss `-10 * log10(output_power / input_power)`, dB."]
    pub total_loss_db: f64,
}

fn check_dual_rail_dims(num_bits: usize, depth: usize) -> Result<(), PhotonicError> {
    if num_bits == 0 || num_bits > MAX_PHOTONIC_MODES / 2 {
        return Err(PhotonicError::InvalidModeCount);
    }
    if depth > MAX_PHOTONIC_STAGES {
        return Err(PhotonicError::TooManyStages);
    }
    Ok(())
}

impl PhotonicMesh {
    #[doc = "Construct and validate a cascaded photonic MZI mesh over `num_modes` optical rails."]
    pub fn new(num_modes: usize, stages: Vec<MeshStage>) -> Result<Self, PhotonicError> {
        if !(2..=MAX_PHOTONIC_MODES).contains(&num_modes) {
            return Err(PhotonicError::InvalidModeCount);
        }
        if stages.len() > MAX_PHOTONIC_STAGES {
            return Err(PhotonicError::TooManyStages);
        }
        let mut seen = vec![false; num_modes];
        for stage in &stages {
            seen.fill(false);
            for gate in &stage.mzis {
                gate.validate(num_modes)?;
                if seen[gate.upper_mode] || seen[gate.lower_mode] {
                    return Err(PhotonicError::OverlappingStageModes);
                }
                seen[gate.upper_mode] = true;
                seen[gate.lower_mode] = true;
            }
            seen.fill(false);
            for &(a, b) in &stage.crossings {
                if a >= num_modes || b >= num_modes || a == b {
                    return Err(PhotonicError::InvalidModeIndex);
                }
                if seen[a] || seen[b] {
                    return Err(PhotonicError::OverlappingStageModes);
                }
                seen[a] = true;
                seen[b] = true;
            }
        }
        Ok(Self { num_modes, stages })
    }

    #[doc = "Build a `num_bits` dual-rail mesh of `depth` cascaded coherent bar MZI stages (`theta = pi`, `phi = pi`)."]
    pub fn cascaded_dual_rail_bar(num_bits: usize, depth: usize) -> Result<Self, PhotonicError> {
        check_dual_rail_dims(num_bits, depth)?;
        let stages = (0..depth)
            .map(|_| {
                let mzis = (0..num_bits)
                    .map(|b| MziGate::bar(2 * b, 2 * b + 1))
                    .collect();
                MeshStage::new(mzis, Vec::new())
            })
            .collect();
        Self::new(num_bits * 2, stages)
    }

    #[doc = "Build a `num_bits` dual-rail mesh of `depth` cascaded cross MZI stages with optional passive rail crossings."]
    pub fn cascaded_dual_rail_cross(
        num_bits: usize,
        depth: usize,
        with_crossings: bool,
    ) -> Result<Self, PhotonicError> {
        check_dual_rail_dims(num_bits, depth)?;
        let stages = (0..depth)
            .map(|_| {
                let mzis = (0..num_bits)
                    .map(|b| MziGate::cross(2 * b, 2 * b + 1))
                    .collect();
                let crossings = if with_crossings {
                    (0..num_bits).map(|b| (2 * b, 2 * b + 1)).collect()
                } else {
                    Vec::new()
                };
                MeshStage::new(mzis, crossings)
            })
            .collect();
        Self::new(num_bits * 2, stages)
    }

    #[doc = "Build a Clements alternating even/odd MZI mesh over `2 * num_bits` modes with uniform `(theta_rad, phi_rad)`."]
    pub fn clements_dual_rail(
        num_bits: usize,
        depth: usize,
        theta_rad: f64,
        phi_rad: f64,
        with_interstage_crossings: bool,
    ) -> Result<Self, PhotonicError> {
        check_dual_rail_dims(num_bits, depth)?;
        let num_modes = num_bits * 2;
        let mut stages = Vec::with_capacity(depth);
        for layer in 0..depth {
            let offset = layer % 2;
            let mzis = (offset..num_modes.saturating_sub(1))
                .step_by(2)
                .map(|i| MziGate::new(i, i + 1, theta_rad, phi_rad))
                .collect();
            let crossings = if with_interstage_crossings && num_modes >= 4 {
                ((1 - offset)..num_modes.saturating_sub(1))
                    .step_by(2)
                    .map(|i| (i, i + 1))
                    .collect()
            } else {
                Vec::new()
            };
            stages.push(MeshStage::new(mzis, crossings));
        }
        Self::new(num_modes, stages)
    }

    #[doc = "Return the total number of optical waveguide modes in the mesh."]
    pub fn num_modes(&self) -> usize {
        self.num_modes
    }

    #[doc = "Return the slice of cascaded mesh stages."]
    pub fn stages(&self) -> &[MeshStage] {
        &self.stages
    }

    #[doc = "Propagate complex optical amplitudes forward across all cascaded stages (`U * input`)."]
    pub fn propagate_forward(
        &self,
        input: &[Complex],
        noise: &MziNoiseModel,
    ) -> Result<PropagationResult, PhotonicError> {
        self.propagate_internal(input, noise, false)
    }

    #[doc = "Propagate complex optical amplitudes backward through the conjugate transpose (`U^dagger * input`)."]
    pub fn propagate_backward(
        &self,
        input: &[Complex],
        noise: &MziNoiseModel,
    ) -> Result<PropagationResult, PhotonicError> {
        self.propagate_internal(input, noise, true)
    }

    fn propagate_internal(
        &self,
        input: &[Complex],
        noise: &MziNoiseModel,
        backward: bool,
    ) -> Result<PropagationResult, PhotonicError> {
        noise.validate()?;
        if input.len() != self.num_modes {
            return Err(PhotonicError::LengthMismatch);
        }
        if input.iter().any(|z| !z.is_finite()) {
            return Err(PhotonicError::NonFiniteInput);
        }
        let input_power: f64 = input.iter().map(|z| z.norm_sq()).sum();
        if !(input_power.is_finite() && input_power > 0.0) {
            return Err(PhotonicError::ZeroInputPower);
        }
        let crossing_gain = loss_db_to_amplitude_gain(noise.crossing_loss_db)?;
        let idle_gain = loss_db_to_amplitude_gain(noise.idle_waveguide_loss_db)?;
        let mut state = input.to_vec();
        let mut touched = vec![false; self.num_modes];
        let stages_iter: Box<dyn Iterator<Item = &MeshStage>> = if backward {
            Box::new(self.stages.iter().rev())
        } else {
            Box::new(self.stages.iter())
        };
        for stage in stages_iter {
            if backward {
                apply_crossings(&mut state, &stage.crossings, crossing_gain);
                apply_mzi_layer(
                    &mut state,
                    &mut touched,
                    &stage.mzis,
                    noise,
                    idle_gain,
                    true,
                )?;
            } else {
                apply_mzi_layer(
                    &mut state,
                    &mut touched,
                    &stage.mzis,
                    noise,
                    idle_gain,
                    false,
                )?;
                apply_crossings(&mut state, &stage.crossings, crossing_gain);
            }
        }
        if state.iter().any(|z| !z.is_finite()) {
            return Err(PhotonicError::NonFiniteInput);
        }
        let output_powers: Vec<f64> = state.iter().map(|z| z.norm_sq()).collect();
        let output_power: f64 = output_powers.iter().sum();
        if !output_power.is_finite() {
            return Err(PhotonicError::NonFiniteInput);
        }
        let ratio = output_power / input_power;
        let total_loss_db = if output_power <= 0.0 {
            f64::INFINITY
        } else if (1.0..=1.0 + 1.0e-9).contains(&ratio) {
            0.0
        } else {
            -10.0 * ratio.log10()
        };
        Ok(PropagationResult {
            output_amplitudes: state,
            output_powers,
            input_power,
            output_power,
            total_loss_db,
        })
    }

    #[doc = "Compute relative round-trip reconstruction error `||U^dagger * U * input - input||_2 / ||input||_2`."]
    pub fn round_trip_identity_error(
        &self,
        input: &[Complex],
        noise: &MziNoiseModel,
    ) -> Result<f64, PhotonicError> {
        let fwd = self.propagate_forward(input, noise)?;
        let bwd = self.propagate_backward(&fwd.output_amplitudes, noise)?;
        let diff_sq: f64 = bwd
            .output_amplitudes
            .iter()
            .zip(input)
            .map(|(a, b)| (*a - *b).norm_sq())
            .sum();
        Ok((diff_sq / fwd.input_power).sqrt())
    }

    #[doc = "Materialize the full dense `N x N` forward transfer matrix `U` (for `N <= MAX_MATRIX_MODES`)."]
    pub fn transfer_matrix(
        &self,
        noise: &MziNoiseModel,
    ) -> Result<Vec<Vec<Complex>>, PhotonicError> {
        if self.num_modes > MAX_MATRIX_MODES {
            return Err(PhotonicError::InvalidModeCount);
        }
        let mut rows = vec![vec![Complex::zero(); self.num_modes]; self.num_modes];
        let mut basis = vec![Complex::zero(); self.num_modes];
        for col in 0..self.num_modes {
            basis.fill(Complex::zero());
            basis[col] = Complex::one();
            let res = self.propagate_forward(&basis, noise)?;
            for (r, &val) in res.output_amplitudes.iter().enumerate() {
                rows[r][col] = val;
            }
        }
        Ok(rows)
    }

    #[doc = "Compute global Frobenius unitarity deviation `||U^dagger * U - I_N||_F`."]
    pub fn unitarity_error(&self, noise: &MziNoiseModel) -> Result<f64, PhotonicError> {
        let u = self.transfer_matrix(noise)?;
        let mut err_sq = 0.0;
        for i in 0..self.num_modes {
            for j in 0..self.num_modes {
                let dot = u
                    .iter()
                    .fold(Complex::zero(), |acc, row| acc + row[i].conj() * row[j]);
                let target = if i == j {
                    Complex::one()
                } else {
                    Complex::zero()
                };
                err_sq += (dot - target).norm_sq();
            }
        }
        Ok(err_sq.sqrt())
    }
}

fn apply_mzi_layer(
    state: &mut [Complex],
    touched: &mut [bool],
    mzis: &[MziGate],
    noise: &MziNoiseModel,
    idle_gain: f64,
    backward: bool,
) -> Result<(), PhotonicError> {
    touched.fill(false);
    for gate in mzis {
        let mat = MziMatrix2x2::from_gate(gate, noise)?;
        let (u, l) = (state[gate.upper_mode], state[gate.lower_mode]);
        let (nu, nl) = if backward {
            mat.apply_conjugate_transpose(u, l)
        } else {
            mat.apply_forward(u, l)
        };
        state[gate.upper_mode] = nu;
        state[gate.lower_mode] = nl;
        touched[gate.upper_mode] = true;
        touched[gate.lower_mode] = true;
    }
    if idle_gain != 1.0 {
        for (idx, amp) in state.iter_mut().enumerate() {
            if !touched[idx] {
                *amp = amp.scale(idle_gain);
            }
        }
    }
    Ok(())
}

fn apply_crossings(state: &mut [Complex], crossings: &[(usize, usize)], crossing_gain: f64) {
    for &(a, b) in crossings {
        let va = state[a].scale(crossing_gain);
        let vb = state[b].scale(crossing_gain);
        state[a] = vb;
        state[b] = va;
    }
}
