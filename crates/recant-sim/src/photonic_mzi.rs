#![doc = "Programmable 2x2 Mach-Zehnder Interferometer gate representation and transfer matrix evaluation."]

use std::f64::consts::PI;

use crate::photonic::{
    Complex, MziNoiseModel, PhotonicError, coupler_amplitudes, loss_db_to_amplitude_gain,
    quantize_phase_rad, thermal_phase_drift_rad,
};

#[doc = "Single programmable 2x2 Mach-Zehnder Interferometer element connecting `(upper_mode, lower_mode)`."]
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct MziGate {
    #[doc = "Upper optical waveguide mode index."]
    pub upper_mode: usize,
    #[doc = "Lower optical waveguide mode index."]
    pub lower_mode: usize,
    #[doc = "Programmed internal phase shifter setting `theta`, radians (`pi` = bar, `0` = cross)."]
    pub theta_rad: f64,
    #[doc = "Programmed external input phase shifter setting `phi`, radians."]
    pub phi_rad: f64,
    #[doc = "Optional local per-MZI calibration error on `theta`, radians."]
    pub local_delta_theta_rad: f64,
    #[doc = "Optional local per-MZI calibration error on `phi`, radians."]
    pub local_delta_phi_rad: f64,
    #[doc = "Optional local per-MZI temperature offset added to global `delta_temp_k`, kelvin."]
    pub local_delta_temp_k: f64,
}

impl MziGate {
    #[doc = "Construct an MZI connecting `(upper_mode, lower_mode)` with programmed phases `(theta_rad, phi_rad)`."]
    pub const fn new(upper_mode: usize, lower_mode: usize, theta_rad: f64, phi_rad: f64) -> Self {
        Self {
            upper_mode,
            lower_mode,
            theta_rad,
            phi_rad,
            local_delta_theta_rad: 0.0,
            local_delta_phi_rad: 0.0,
            local_delta_temp_k: 0.0,
        }
    }

    #[doc = "Construct a phase-coherent identity bar MZI (`theta = pi`, `phi = pi`, transfer matrix `+I_2`)."]
    pub const fn bar(upper_mode: usize, lower_mode: usize) -> Self {
        Self::new(upper_mode, lower_mode, PI, PI)
    }

    #[doc = "Construct a cross-state MZI (`theta = 0`, `phi = 0`) that swaps the two rails."]
    pub const fn cross(upper_mode: usize, lower_mode: usize) -> Self {
        Self::new(upper_mode, lower_mode, 0.0, 0.0)
    }

    #[doc = "Construct a balanced 50:50 splitter MZI (`theta = pi/2`, `phi = 0`)."]
    pub const fn splitter(upper_mode: usize, lower_mode: usize) -> Self {
        Self::new(upper_mode, lower_mode, 0.5 * PI, 0.0)
    }

    #[doc = "Attach per-MZI deterministic calibration and local thermal offsets."]
    pub const fn with_local_offsets(
        mut self,
        delta_theta_rad: f64,
        delta_phi_rad: f64,
        delta_temp_k: f64,
    ) -> Self {
        self.local_delta_theta_rad = delta_theta_rad;
        self.local_delta_phi_rad = delta_phi_rad;
        self.local_delta_temp_k = delta_temp_k;
        self
    }

    #[doc = "Validate gate finiteness and mode index bounds for a mesh with `num_modes` rails."]
    pub fn validate(&self, num_modes: usize) -> Result<(), PhotonicError> {
        if self.upper_mode >= num_modes
            || self.lower_mode >= num_modes
            || self.upper_mode == self.lower_mode
        {
            return Err(PhotonicError::InvalidModeIndex);
        }
        if !(self.theta_rad.is_finite()
            && self.phi_rad.is_finite()
            && self.local_delta_theta_rad.is_finite()
            && self.local_delta_phi_rad.is_finite()
            && self.local_delta_temp_k.is_finite())
        {
            return Err(PhotonicError::NonFiniteInput);
        }
        Ok(())
    }
}

#[doc = "Evaluated 2x2 complex transfer matrix of one physical MZI including loss, drift, quantization, and coupler imbalance."]
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct MziMatrix2x2 {
    #[doc = "Row-major 2x2 complex matrix entries `[[t00, t01], [t10, t11]]`."]
    pub entries: [[Complex; 2]; 2],
}

impl MziMatrix2x2 {
    #[doc = "Build the physical 2x2 transfer matrix `g * B(eta_2) * diag(e^(i*theta_eff), 1) * B(eta_1) * diag(e^(i*phi_eff), 1)`."]
    pub fn from_gate(gate: &MziGate, noise: &MziNoiseModel) -> Result<Self, PhotonicError> {
        noise.validate()?;
        if !(gate.theta_rad.is_finite()
            && gate.phi_rad.is_finite()
            && gate.local_delta_theta_rad.is_finite()
            && gate.local_delta_phi_rad.is_finite()
            && gate.local_delta_temp_k.is_finite())
        {
            return Err(PhotonicError::NonFiniteInput);
        }
        let q_theta = quantize_phase_rad(gate.theta_rad, noise.phase_dac_bits)?;
        let q_phi = quantize_phase_rad(gate.phi_rad, noise.phase_dac_bits)?;
        let drift = thermal_phase_drift_rad(
            noise.d_phi_d_t_rad_per_k,
            noise.delta_temp_k + gate.local_delta_temp_k,
        )?;
        let theta_eff = q_theta + noise.delta_theta_rad + gate.local_delta_theta_rad + drift;
        let phi_eff = q_phi + noise.delta_phi_rad + gate.local_delta_phi_rad + drift;
        if !(theta_eff.is_finite() && phi_eff.is_finite()) {
            return Err(PhotonicError::NonFiniteInput);
        }
        let gain = loss_db_to_amplitude_gain(noise.mzi_insertion_loss_db)?;
        let (t1, k1, t2, k2) = coupler_amplitudes(noise.coupler_in_split, noise.coupler_out_split)?;
        let exp_theta = Complex::from_polar(1.0, theta_eff);
        let exp_phi = Complex::from_polar(1.0, phi_eff);
        let i_unit = Complex::i();

        let t00 = (exp_phi * (exp_theta.scale(t2 * t1) - Complex::new(k2 * k1, 0.0))).scale(gain);
        let t01 = (i_unit * (exp_theta.scale(t2 * k1) + Complex::new(k2 * t1, 0.0))).scale(gain);
        let t10 = (i_unit * exp_phi * (exp_theta.scale(k2 * t1) + Complex::new(t2 * k1, 0.0)))
            .scale(gain);
        let t11 = (Complex::new(t2 * t1, 0.0) - exp_theta.scale(k2 * k1)).scale(gain);

        Ok(Self {
            entries: [[t00, t01], [t10, t11]],
        })
    }

    #[doc = "Propagate `(upper, lower)` forward through `T`."]
    pub fn apply_forward(&self, upper: Complex, lower: Complex) -> (Complex, Complex) {
        let [[t00, t01], [t10, t11]] = self.entries;
        (t00 * upper + t01 * lower, t10 * upper + t11 * lower)
    }

    #[doc = "Propagate `(upper, lower)` backward through the conjugate transpose `T^dagger`."]
    pub fn apply_conjugate_transpose(&self, upper: Complex, lower: Complex) -> (Complex, Complex) {
        let [[t00, t01], [t10, t11]] = self.entries;
        (
            t00.conj() * upper + t10.conj() * lower,
            t01.conj() * upper + t11.conj() * lower,
        )
    }

    #[doc = "Frobenius norm `||T^dagger * T - I_2||_F`, which vanishes in the lossless unitary limit."]
    pub fn unitarity_frobenius_error(&self) -> f64 {
        let [[t00, t01], [t10, t11]] = self.entries;
        let g00 = t00.conj() * t00 + t10.conj() * t10;
        let g01 = t00.conj() * t01 + t10.conj() * t11;
        let g10 = t01.conj() * t00 + t11.conj() * t10;
        let g11 = t01.conj() * t01 + t11.conj() * t11;
        let e00 = (g00 - Complex::one()).norm_sq();
        let e11 = (g11 - Complex::one()).norm_sq();
        (e00 + g01.norm_sq() + g10.norm_sq() + e11).sqrt()
    }
}
