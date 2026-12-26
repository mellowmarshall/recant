#![doc = "Silicon-photonics Mach-Zehnder Interferometer (MZI) complex amplitudes, noise models, and physical helpers."]

use std::f64::consts::PI;
use std::fmt;
use std::ops::{Add, Mul, Sub};

pub use crate::photonic_mzi::{MziGate, MziMatrix2x2};

#[doc = "Complex optical field amplitude `(re, im)` in linear field units."]
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Complex {
    #[doc = "Real part of the optical field amplitude."]
    pub re: f64,
    #[doc = "Imaginary part of the optical field amplitude."]
    pub im: f64,
}

impl Complex {
    #[doc = "Construct a complex amplitude from `(re, im)` components."]
    pub const fn new(re: f64, im: f64) -> Self {
        Self { re, im }
    }

    #[doc = "Zero optical field `(0.0, 0.0)`."]
    pub const fn zero() -> Self {
        Self { re: 0.0, im: 0.0 }
    }

    #[doc = "Unit real optical field `(1.0, 0.0)`."]
    pub const fn one() -> Self {
        Self { re: 1.0, im: 0.0 }
    }

    #[doc = "Unit imaginary optical field `(0.0, 1.0)`."]
    pub const fn i() -> Self {
        Self { re: 0.0, im: 1.0 }
    }

    #[doc = "Construct a complex amplitude `r * exp(i * phase_rad)`."]
    pub fn from_polar(r: f64, phase_rad: f64) -> Self {
        let (sin_p, cos_p) = phase_rad.sin_cos();
        Self {
            re: r * cos_p,
            im: r * sin_p,
        }
    }

    #[doc = "Return the complex conjugate `(re, -im)`."]
    pub const fn conj(self) -> Self {
        Self {
            re: self.re,
            im: -self.im,
        }
    }

    #[doc = "Return the optical power `|z|^2 = re^2 + im^2`."]
    pub fn norm_sq(self) -> f64 {
        self.re * self.re + self.im * self.im
    }

    #[doc = "Return the optical field magnitude `|z|`."]
    pub fn norm(self) -> f64 {
        self.re.hypot(self.im)
    }

    #[doc = "Scale both components by a real factor."]
    pub fn scale(self, factor: f64) -> Self {
        Self {
            re: self.re * factor,
            im: self.im * factor,
        }
    }

    #[doc = "Convert to a `(re, im)` tuple."]
    pub const fn to_tuple(self) -> (f64, f64) {
        (self.re, self.im)
    }

    #[doc = "Whether both `re` and `im` are finite IEEE 754 values."]
    pub fn is_finite(self) -> bool {
        self.re.is_finite() && self.im.is_finite()
    }
}

impl Add for Complex {
    type Output = Self;

    fn add(self, other: Self) -> Self {
        Self {
            re: self.re + other.re,
            im: self.im + other.im,
        }
    }
}

impl Sub for Complex {
    type Output = Self;

    fn sub(self, other: Self) -> Self {
        Self {
            re: self.re - other.re,
            im: self.im - other.im,
        }
    }
}

impl Mul for Complex {
    type Output = Self;

    fn mul(self, other: Self) -> Self {
        Self {
            re: self.re * other.re - self.im * other.im,
            im: self.re * other.im + self.im * other.re,
        }
    }
}

impl From<(f64, f64)> for Complex {
    fn from((re, im): (f64, f64)) -> Self {
        Self { re, im }
    }
}

impl From<Complex> for (f64, f64) {
    fn from(z: Complex) -> Self {
        (z.re, z.im)
    }
}

#[doc = "Error returned when photonic MZI parameters, mesh topology, or optical inputs are invalid."]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PhotonicError {
    #[doc = "An input float parameter or complex amplitude is NaN or infinite."]
    NonFiniteInput,
    #[doc = "A directional coupler power splitting ratio lies outside `[0.0, 1.0]`."]
    InvalidSplitRatio,
    #[doc = "An optical loss value in dB is negative or non-finite."]
    InvalidLossDb,
    #[doc = "An extinction ratio in dB is negative or non-finite."]
    InvalidExtinctionRatioDb,
    #[doc = "Phase-shifter DAC bit width lies outside `1..=52`."]
    InvalidDacBits,
    #[doc = "Detector noise floor power is negative or non-finite."]
    InvalidNoiseFloor,
    #[doc = "Optical mode count is invalid for the requested mesh or dual-rail operation."]
    InvalidModeCount,
    #[doc = "Stage count exceeds the bounded simulation limit."]
    TooManyStages,
    #[doc = "A mode index is out of bounds or pairs a waveguide with itself."]
    InvalidModeIndex,
    #[doc = "Two elements in the same stage layer share an optical waveguide mode."]
    OverlappingStageModes,
    #[doc = "Input vector or bit-slice lengths do not match the mesh mode count."]
    LengthMismatch,
    #[doc = "Input optical field has zero total power."]
    ZeroInputPower,
    #[doc = "An empty sweep slice was supplied."]
    EmptySweep,
}

impl fmt::Display for PhotonicError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let msg = match self {
            Self::NonFiniteInput => "non-finite photonic parameter or optical amplitude",
            Self::InvalidSplitRatio => "directional coupler split ratio must be in [0.0, 1.0]",
            Self::InvalidLossDb => "optical loss in dB must be finite and non-negative",
            Self::InvalidExtinctionRatioDb => {
                "extinction ratio in dB must be finite and non-negative"
            }
            Self::InvalidDacBits => "phase-shifter DAC bit width must be in 1..=52",
            Self::InvalidNoiseFloor => "detector noise floor must be finite and non-negative",
            Self::InvalidModeCount => "invalid photonic mode count",
            Self::TooManyStages => "photonic mesh stage count exceeds limit",
            Self::InvalidModeIndex => "invalid or self-paired photonic mode index",
            Self::OverlappingStageModes => {
                "overlapping waveguide modes within a single stage layer"
            }
            Self::LengthMismatch => "optical input or bit vector length does not match mesh",
            Self::ZeroInputPower => "optical input power must be positive",
            Self::EmptySweep => "photonic sweep slice must not be empty",
        };
        f.write_str(msg)
    }
}

impl std::error::Error for PhotonicError {}

#[doc = "Physical imperfection and noise parameters for a silicon-photonics MZI mesh."]
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct MziNoiseModel {
    #[doc = "Global calibration / systematic phase error on internal arm phase `theta`, radians."]
    pub delta_theta_rad: f64,
    #[doc = "Global calibration / systematic phase error on external input phase `phi`, radians."]
    pub delta_phi_rad: f64,
    #[doc = "Optional phase-shifter DAC quantization width in bits over `[0, 2*pi)`. `None` is continuous."]
    pub phase_dac_bits: Option<u8>,
    #[doc = "Thermo-optic phase drift coefficient `d_phi / dT`, radians per kelvin."]
    pub d_phi_d_t_rad_per_k: f64,
    #[doc = "Global temperature excursion `delta_T`, kelvin."]
    pub delta_temp_k: f64,
    #[doc = "Input directional-coupler power cross-coupling ratio `eta_1` (`0.5` is ideal 50:50)."]
    pub coupler_in_split: f64,
    #[doc = "Output directional-coupler power cross-coupling ratio `eta_2` (`0.5` is ideal 50:50)."]
    pub coupler_out_split: f64,
    #[doc = "Waveguide insertion loss per traversed MZI, dB (`>= 0.0`)."]
    pub mzi_insertion_loss_db: f64,
    #[doc = "Waveguide crossing insertion loss per passive crossing, dB (`>= 0.0`)."]
    pub crossing_loss_db: f64,
    #[doc = "Straight waveguide loss per stage for modes not entering an MZI, dB (`>= 0.0`)."]
    pub idle_waveguide_loss_db: f64,
    #[doc = "Normalized photodetector noise floor power relative to unit input power (`>= 0.0`)."]
    pub detector_noise_floor: f64,
}

impl MziNoiseModel {
    #[doc = "Ideal lossless unitary MZI noise model with zero drift, exact 50:50 couplers, and zero loss."]
    pub const fn ideal() -> Self {
        Self {
            delta_theta_rad: 0.0,
            delta_phi_rad: 0.0,
            phase_dac_bits: None,
            d_phi_d_t_rad_per_k: 0.0,
            delta_temp_k: 0.0,
            coupler_in_split: 0.5,
            coupler_out_split: 0.5,
            mzi_insertion_loss_db: 0.0,
            crossing_loss_db: 0.0,
            idle_waveguide_loss_db: 0.0,
            detector_noise_floor: 0.0,
        }
    }

    #[doc = "Representative C-band (1550 nm) silicon-photonics MZI mesh parameters."]
    pub const fn silicon_photonics_1550nm() -> Self {
        Self {
            delta_theta_rad: 0.0,
            delta_phi_rad: 0.0,
            phase_dac_bits: Some(10),
            d_phi_d_t_rad_per_k: 0.075,
            delta_temp_k: 0.0,
            coupler_in_split: 0.505,
            coupler_out_split: 0.505,
            mzi_insertion_loss_db: 0.15,
            crossing_loss_db: 0.08,
            idle_waveguide_loss_db: 0.02,
            detector_noise_floor: 1.0e-5,
        }
    }

    #[doc = "Validate all physical bounds and finiteness of this noise model."]
    pub fn validate(&self) -> Result<(), PhotonicError> {
        if !(self.delta_theta_rad.is_finite()
            && self.delta_phi_rad.is_finite()
            && self.d_phi_d_t_rad_per_k.is_finite()
            && self.delta_temp_k.is_finite())
        {
            return Err(PhotonicError::NonFiniteInput);
        }
        if let Some(bits) = self.phase_dac_bits
            && !(1..=52).contains(&bits)
        {
            return Err(PhotonicError::InvalidDacBits);
        }
        if !(self.coupler_in_split.is_finite()
            && (0.0..=1.0).contains(&self.coupler_in_split)
            && self.coupler_out_split.is_finite()
            && (0.0..=1.0).contains(&self.coupler_out_split))
        {
            return Err(PhotonicError::InvalidSplitRatio);
        }
        if !(self.mzi_insertion_loss_db.is_finite()
            && self.mzi_insertion_loss_db >= 0.0
            && self.crossing_loss_db.is_finite()
            && self.crossing_loss_db >= 0.0
            && self.idle_waveguide_loss_db.is_finite()
            && self.idle_waveguide_loss_db >= 0.0)
        {
            return Err(PhotonicError::InvalidLossDb);
        }
        if !(self.detector_noise_floor.is_finite() && self.detector_noise_floor >= 0.0) {
            return Err(PhotonicError::InvalidNoiseFloor);
        }
        Ok(())
    }

    #[doc = "Return a copy whose symmetric directional couplers match a target cross-state extinction ratio in dB."]
    pub fn with_extinction_ratio_db(mut self, er_db: f64) -> Result<Self, PhotonicError> {
        let delta = splitting_imbalance_for_extinction_ratio_db(er_db)?;
        self.coupler_in_split = 0.5 + delta;
        self.coupler_out_split = 0.5 + delta;
        Ok(self)
    }
}

#[doc = "Quantize a phase angle in radians onto a uniform `2^bits` grid over `[0, 2*pi)`."]
pub fn quantize_phase_rad(phase_rad: f64, dac_bits: Option<u8>) -> Result<f64, PhotonicError> {
    if !phase_rad.is_finite() {
        return Err(PhotonicError::NonFiniteInput);
    }
    match dac_bits {
        None => Ok(phase_rad),
        Some(bits) => {
            if !(1..=52).contains(&bits) {
                return Err(PhotonicError::InvalidDacBits);
            }
            let step = (2.0 * PI) / ((1_u64 << bits) as f64);
            Ok((phase_rad / step).round() * step)
        }
    }
}

#[doc = "Compute thermo-optic phase drift `(d_phi / dT) * delta_T` in radians."]
pub fn thermal_phase_drift_rad(
    d_phi_d_t_rad_per_k: f64,
    delta_temp_k: f64,
) -> Result<f64, PhotonicError> {
    if !(d_phi_d_t_rad_per_k.is_finite() && delta_temp_k.is_finite()) {
        return Err(PhotonicError::NonFiniteInput);
    }
    let drift = d_phi_d_t_rad_per_k * delta_temp_k;
    if !drift.is_finite() {
        return Err(PhotonicError::NonFiniteInput);
    }
    Ok(drift)
}

#[doc = "Convert an optical power loss in dB (`>= 0`) into linear field amplitude gain `10^(-loss_db / 20)`."]
pub fn loss_db_to_amplitude_gain(loss_db: f64) -> Result<f64, PhotonicError> {
    if !(loss_db.is_finite() && loss_db >= 0.0) {
        return Err(PhotonicError::InvalidLossDb);
    }
    Ok(10.0_f64.powf(-loss_db / 20.0))
}

#[doc = "Symmetric directional-coupler splitting offset `delta` from `0.5` yielding finite cross-state extinction ratio `er_db`."]
pub fn splitting_imbalance_for_extinction_ratio_db(er_db: f64) -> Result<f64, PhotonicError> {
    if !(er_db.is_finite() && er_db >= 0.0) {
        return Err(PhotonicError::InvalidExtinctionRatioDb);
    }
    let er_lin = 10.0_f64.powf(er_db / 10.0);
    if !er_lin.is_finite() {
        return Ok(0.0);
    }
    Ok(0.5 / (1.0 + er_lin).sqrt())
}

#[doc = "Exact lossless cross-state (`theta = 0`) extinction ratio in dB for coupler split ratios `(eta_1, eta_2)`."]
pub fn cross_state_extinction_ratio_db(
    coupler_in_split: f64,
    coupler_out_split: f64,
) -> Result<f64, PhotonicError> {
    let (t1, k1, t2, k2) = coupler_amplitudes(coupler_in_split, coupler_out_split)?;
    Ok(power_ratio_db(
        (k2 * t1 + t2 * k1).powi(2),
        (t2 * t1 - k2 * k1).powi(2),
    ))
}

#[doc = "Exact lossless bar-state (`theta = pi`) extinction ratio in dB for coupler split ratios `(eta_1, eta_2)`."]
pub fn bar_state_extinction_ratio_db(
    coupler_in_split: f64,
    coupler_out_split: f64,
) -> Result<f64, PhotonicError> {
    let (t1, k1, t2, k2) = coupler_amplitudes(coupler_in_split, coupler_out_split)?;
    Ok(power_ratio_db(
        (t2 * t1 + k2 * k1).powi(2),
        (t2 * k1 - k2 * t1).powi(2),
    ))
}

pub(crate) fn coupler_amplitudes(
    coupler_in_split: f64,
    coupler_out_split: f64,
) -> Result<(f64, f64, f64, f64), PhotonicError> {
    if !(coupler_in_split.is_finite()
        && (0.0..=1.0).contains(&coupler_in_split)
        && coupler_out_split.is_finite()
        && (0.0..=1.0).contains(&coupler_out_split))
    {
        return Err(PhotonicError::InvalidSplitRatio);
    }
    Ok((
        (1.0 - coupler_in_split).sqrt(),
        coupler_in_split.sqrt(),
        (1.0 - coupler_out_split).sqrt(),
        coupler_out_split.sqrt(),
    ))
}

pub(crate) fn power_ratio_db(signal: f64, noise: f64) -> f64 {
    if signal <= 0.0 {
        f64::NEG_INFINITY
    } else if noise <= 0.0 {
        f64::INFINITY
    } else {
        10.0 * (signal / noise).log10()
    }
}
