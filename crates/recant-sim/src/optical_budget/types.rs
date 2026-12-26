//! Types, presets, and input validation for Clements MZI optical compute link budgets.

use std::fmt;

use crate::photonic::{MziNoiseModel, PhotonicError};
use crate::photonic_mesh::{MAX_PHOTONIC_MODES, MAX_PHOTONIC_STAGES};

/// Speed of light in vacuum, meters per second.
pub const SPEED_OF_LIGHT_M_PER_S: f64 = 299_792_458.0;

/// Single-photon energy at C-band 1550 nm (`h * c / lambda`), joules.
pub const PHOTON_ENERGY_1550NM_J: f64 = 1.281_577_92e-19;

/// Maximum supported total optical loss in dB before `10^(loss_db / 10)` risks overflow.
pub const MAX_TOTAL_LOSS_DB: f64 = 250.0;

/// Maximum supported symbol rate in hertz to guard against non-physical overflow.
pub const MAX_SYMBOL_RATE_HZ: f64 = 1.0e14;

/// Phase-shifter modulator technology family for programmable MZI meshes.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum ModulatorTech {
    /// Silicon thermo-optic heater phase shifter (compact, high static power, strong thermal drift) `[I]`.
    ThermoOpticSi,
    /// Thin-film lithium niobate Pockels electro-optic modulator (near-zero static power, low thermal drift) `[I]`.
    ElectroOpticLiNbO3,
}

impl ModulatorTech {
    /// Canonical lowercase identifier for reports and JSON output.
    pub const fn key(self) -> &'static str {
        match self {
            Self::ThermoOpticSi => "thermo_optic_si",
            Self::ElectroOpticLiNbO3 => "electro_optic_linbo3",
        }
    }

    /// Human-readable display label.
    pub const fn label(self) -> &'static str {
        match self {
            Self::ThermoOpticSi => "Thermo-Optic Si",
            Self::ElectroOpticLiNbO3 => "Electro-Optic LiNbO3",
        }
    }

    /// Representative steady-state phase-shifter tuning power per MZI, watts `[I]`.
    pub const fn default_heater_power_per_mzi_w(self) -> f64 {
        match self {
            Self::ThermoOpticSi => 15.0e-3,
            Self::ElectroOpticLiNbO3 => 50.0e-6,
        }
    }

    /// Representative thermo-optic phase drift coefficient `d_phi / dT`, rad/K `[I]`.
    pub const fn default_d_phi_d_t_rad_per_k(self) -> f64 {
        match self {
            Self::ThermoOpticSi => 0.075,
            Self::ElectroOpticLiNbO3 => 0.008,
        }
    }

    /// Representative insertion loss per MZI stage, dB `[I]`.
    pub const fn default_mzi_loss_db(self) -> f64 {
        match self {
            Self::ThermoOpticSi => 0.15,
            Self::ElectroOpticLiNbO3 => 0.08,
        }
    }

    /// Representative waveguide group index `n_g` at 1550 nm `[I]`.
    pub const fn default_group_index(self) -> f64 {
        match self {
            Self::ThermoOpticSi => 4.2,
            Self::ElectroOpticLiNbO3 => 2.25,
        }
    }

    /// Representative physical length per Clements MZI stage, centimeters `[I]`.
    pub const fn default_stage_pitch_cm(self) -> f64 {
        match self {
            Self::ThermoOpticSi => 0.020,
            Self::ElectroOpticLiNbO3 => 0.080,
        }
    }

    /// Representative die area proxy per MZI cell, square millimeters `[I]`.
    pub const fn default_area_per_mzi_mm2(self) -> f64 {
        match self {
            Self::ThermoOpticSi => 0.012,
            Self::ElectroOpticLiNbO3 => 0.060,
        }
    }

    /// Representative reconfiguration settling time, seconds `[I]`.
    pub const fn default_reconfig_time_s(self) -> f64 {
        match self {
            Self::ThermoOpticSi => 10.0e-6,
            Self::ElectroOpticLiNbO3 => 1.0e-9,
        }
    }
}

/// Error returned when photonic optical budget inputs or sweep bounds are invalid.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum OpticalBudgetError {
    /// A floating-point input or intermediate result was NaN or infinite.
    NonFiniteInput,
    /// A strictly positive input (`p_rx_min_w`, `f_sym_hz`, `group_index`, etc.) was `<= 0`.
    NonPositiveParameter,
    /// A non-negative input (loss, heater power, phase noise, transceiver energy) was `< 0`.
    NegativeParameter,
    /// Laser wall-plug efficiency lay outside `(0.0, 1.0]`.
    InvalidWallPlugEfficiency,
    /// Optical mode count lay outside `2..=MAX_PHOTONIC_MODES`.
    InvalidModeCount,
    /// Optical stage depth lay outside `1..=MAX_PHOTONIC_STAGES`.
    InvalidDepth,
    /// Symbol rate exceeded `MAX_SYMBOL_RATE_HZ`.
    SymbolRateOutOfRange,
    /// Integer geometry calculation overflowed `usize`.
    IntegerOverflow,
    /// Total optical loss exceeded `MAX_TOTAL_LOSS_DB` or overflowed linear attenuation.
    LossBudgetOverflow,
    /// An intermediate power, energy, latency, or area calculation overflowed finite `f64` range.
    NumericOverflow,
    /// A sweep slice was empty.
    EmptySweep,
    /// Sweep cardinality exceeded `MAX_SWEEP_POINTS`.
    SweepTooLarge,
    /// Underlying MZI noise model or mesh validation failed.
    Photonic(PhotonicError),
}

impl From<PhotonicError> for OpticalBudgetError {
    fn from(err: PhotonicError) -> Self {
        Self::Photonic(err)
    }
}

impl fmt::Display for OpticalBudgetError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::NonFiniteInput => f.write_str("non-finite optical budget parameter"),
            Self::NonPositiveParameter => {
                f.write_str("strictly positive optical budget parameter was <= 0")
            }
            Self::NegativeParameter => f.write_str("non-negative optical budget parameter was < 0"),
            Self::InvalidWallPlugEfficiency => {
                f.write_str("laser wall-plug efficiency must lie in (0.0, 1.0]")
            }
            Self::InvalidModeCount => {
                f.write_str("optical mode count must lie in 2..=MAX_PHOTONIC_MODES")
            }
            Self::InvalidDepth => f.write_str("optical depth must lie in 1..=MAX_PHOTONIC_STAGES"),
            Self::SymbolRateOutOfRange => {
                f.write_str("symbol rate must be positive and <= MAX_SYMBOL_RATE_HZ")
            }
            Self::IntegerOverflow => f.write_str("optical mesh geometry arithmetic overflowed"),
            Self::LossBudgetOverflow => {
                f.write_str("total optical insertion loss exceeded physical budget bound")
            }
            Self::NumericOverflow => {
                f.write_str("optical budget calculation overflowed finite floating-point range")
            }
            Self::EmptySweep => f.write_str("optical budget sweep slice must not be empty"),
            Self::SweepTooLarge => f.write_str("optical budget sweep exceeds MAX_SWEEP_POINTS"),
            Self::Photonic(err) => write!(f, "photonic model error: {err}"),
        }
    }
}

impl std::error::Error for OpticalBudgetError {}

/// Full physical configuration for a Clements MZI optical compute link budget `[I]`.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct OpticalBudgetConfig {
    /// Number of optical waveguide modes `N` (`2..=MAX_PHOTONIC_MODES`).
    pub num_modes: usize,
    /// Cascaded MZI optical depth `D` (`1..=MAX_PHOTONIC_STAGES`; `D = N` for universal Clements).
    pub optical_depth: usize,
    /// Worst-case number of passive waveguide crossings traversed per optical path.
    pub crossings_per_path: usize,
    /// Phase-shifter modulator technology family.
    pub tech: ModulatorTech,
    /// Underlying physical MZI noise, loss, coupler, DAC, and thermal drift parameters.
    pub noise: MziNoiseModel,
    /// Fiber-to-chip input/output edge or grating coupler loss per facet, dB (`>= 0`).
    pub edge_coupler_loss_db: f64,
    /// Straight waveguide propagation loss, dB/cm (`>= 0`).
    pub waveguide_loss_db_per_cm: f64,
    /// Physical optical path length per Clements stage, cm (`> 0`).
    pub stage_pitch_cm: f64,
    /// Photodetector sensitivity floor per output mode, watts (`> 0`).
    pub p_rx_min_w: f64,
    /// Laser wall-plug conversion efficiency `(0, 1]`.
    pub laser_wpe: f64,
    /// Steady-state thermal or bias tuning power per MZI, watts (`>= 0`).
    pub p_heater_per_mzi_w: f64,
    /// Electrical E/O + O/E transceiver energy per mode per symbol, joules (`>= 0`).
    pub transceiver_energy_per_mode_j: f64,
    /// Optical symbol / clock rate `f_sym`, hertz (`> 0`).
    pub f_sym_hz: f64,
    /// Uncorrelated RMS phase noise per MZI arm, radians (`>= 0`).
    pub phase_noise_rms_rad: f64,
    /// Fixed E/O modulator plus O/E receiver electronic latency, seconds (`>= 0`).
    pub eo_oe_latency_s: f64,
    /// Waveguide group refractive index `n_g` (`> 0`).
    pub group_index: f64,
    /// Die area proxy per programmable MZI cell, mm² (`> 0`).
    pub area_per_mzi_mm2: f64,
}

impl OpticalBudgetConfig {
    /// Construct an analytical C-band (1550 nm) Clements MZI budget preset `[I]`.
    pub fn preset(
        tech: ModulatorTech,
        num_modes: usize,
        optical_depth: usize,
        f_sym_hz: f64,
    ) -> Self {
        let mut noise = MziNoiseModel::silicon_photonics_1550nm();
        noise.mzi_insertion_loss_db = tech.default_mzi_loss_db();
        noise.d_phi_d_t_rad_per_k = tech.default_d_phi_d_t_rad_per_k();
        Self {
            num_modes,
            optical_depth,
            crossings_per_path: 0,
            tech,
            noise,
            edge_coupler_loss_db: 1.5,
            waveguide_loss_db_per_cm: match tech {
                ModulatorTech::ThermoOpticSi => 1.5,
                ModulatorTech::ElectroOpticLiNbO3 => 0.3,
            },
            stage_pitch_cm: tech.default_stage_pitch_cm(),
            p_rx_min_w: 10.0e-6,
            laser_wpe: 0.25,
            p_heater_per_mzi_w: tech.default_heater_power_per_mzi_w(),
            transceiver_energy_per_mode_j: 80.0e-15,
            f_sym_hz,
            phase_noise_rms_rad: 0.005,
            eo_oe_latency_s: 0.15e-9,
            group_index: tech.default_group_index(),
            area_per_mzi_mm2: tech.default_area_per_mzi_mm2(),
        }
    }

    /// Construct a universal `N x N` Clements unitary preset with `optical_depth == num_modes`.
    pub fn clements_unitary(tech: ModulatorTech, num_modes: usize, f_sym_hz: f64) -> Self {
        Self::preset(tech, num_modes, num_modes, f_sym_hz)
    }

    /// Return a copy re-targeted to `tech` while preserving geometry, rate, and temperature excursion.
    pub fn with_tech(mut self, tech: ModulatorTech) -> Self {
        self.tech = tech;
        self.noise.mzi_insertion_loss_db = tech.default_mzi_loss_db();
        self.noise.d_phi_d_t_rad_per_k = tech.default_d_phi_d_t_rad_per_k();
        self.waveguide_loss_db_per_cm = match tech {
            ModulatorTech::ThermoOpticSi => 1.5,
            ModulatorTech::ElectroOpticLiNbO3 => 0.3,
        };
        self.stage_pitch_cm = tech.default_stage_pitch_cm();
        self.p_heater_per_mzi_w = tech.default_heater_power_per_mzi_w();
        self.group_index = tech.default_group_index();
        self.area_per_mzi_mm2 = tech.default_area_per_mzi_mm2();
        self
    }

    /// Validate all physical bounds, finiteness, and geometry overflow guards.
    pub fn validate(&self) -> Result<(), OpticalBudgetError> {
        if !(2..=MAX_PHOTONIC_MODES).contains(&self.num_modes) {
            return Err(OpticalBudgetError::InvalidModeCount);
        }
        if !(1..=MAX_PHOTONIC_STAGES).contains(&self.optical_depth) {
            return Err(OpticalBudgetError::InvalidDepth);
        }
        self.noise.validate()?;
        let all_floats = [
            self.edge_coupler_loss_db,
            self.waveguide_loss_db_per_cm,
            self.stage_pitch_cm,
            self.p_rx_min_w,
            self.laser_wpe,
            self.p_heater_per_mzi_w,
            self.transceiver_energy_per_mode_j,
            self.f_sym_hz,
            self.phase_noise_rms_rad,
            self.eo_oe_latency_s,
            self.group_index,
            self.area_per_mzi_mm2,
        ];
        if all_floats.iter().any(|v| !v.is_finite()) {
            return Err(OpticalBudgetError::NonFiniteInput);
        }
        if self.stage_pitch_cm <= 0.0
            || self.p_rx_min_w <= 0.0
            || self.f_sym_hz <= 0.0
            || self.group_index <= 0.0
            || self.area_per_mzi_mm2 <= 0.0
        {
            return Err(OpticalBudgetError::NonPositiveParameter);
        }
        if self.f_sym_hz > MAX_SYMBOL_RATE_HZ {
            return Err(OpticalBudgetError::SymbolRateOutOfRange);
        }
        if self.edge_coupler_loss_db < 0.0
            || self.waveguide_loss_db_per_cm < 0.0
            || self.p_heater_per_mzi_w < 0.0
            || self.transceiver_energy_per_mode_j < 0.0
            || self.phase_noise_rms_rad < 0.0
            || self.eo_oe_latency_s < 0.0
        {
            return Err(OpticalBudgetError::NegativeParameter);
        }
        if !(self.laser_wpe > 0.0 && self.laser_wpe <= 1.0) {
            return Err(OpticalBudgetError::InvalidWallPlugEfficiency);
        }
        let _ = crate::optical_budget::clements_mzi_count(self.num_modes, self.optical_depth)?;
        Ok(())
    }
}

/// Evaluated end-to-end photonic Clements MZI power, loss, energy, latency, and fidelity metrics.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct OpticalBudgetMetrics {
    /// Optical waveguide mode count `N`.
    pub num_modes: usize,
    /// Cascaded MZI optical depth `D`.
    pub optical_depth: usize,
    /// Active programmable 2x2 MZI count in the Clements mesh.
    pub mzi_count: usize,
    /// Modulator technology evaluated.
    pub tech: ModulatorTech,
    /// Cumulative MZI stage insertion loss along the optical depth, dB.
    pub mesh_loss_db: f64,
    /// Input/output edge couplers plus waveguide propagation loss, dB.
    pub coupler_waveguide_loss_db: f64,
    /// Cumulative passive waveguide crossing loss along the optical path, dB.
    pub crossing_loss_db: f64,
    /// Total end-to-end optical insertion loss, dB.
    pub total_loss_db: f64,
    /// Aggregate minimum received optical power across all `N` photodetectors, watts.
    pub p_rx_total_w: f64,
    /// Required laser optical output power before input coupling, watts.
    pub p_laser_optical_w: f64,
    /// Required wall-plug electrical power drawn by the laser source, watts.
    pub p_laser_wallplug_w: f64,
    /// Steady-state thermal/bias phase-shifter tuning power across all MZIs, watts.
    pub p_tuning_w: f64,
    /// High-speed E/O + O/E transceiver electrical power across all modes, watts.
    pub p_transceiver_w: f64,
    /// Total electrical power (`p_laser_wallplug_w + p_tuning_w + p_transceiver_w`), watts.
    pub p_total_w: f64,
    /// Symbol / clock rate, hertz.
    pub f_sym_hz: f64,
    /// Reversible 2x2 MZI unitary operation throughput (`mzi_count * f_sym_hz`), ops/s.
    pub throughput_ops_per_s: f64,
    /// Effective electrical energy per reversible 2x2 MZI operation, joules.
    pub e_op_j: f64,
    /// Waveguide optical time-of-flight latency across the mesh, seconds.
    pub tof_latency_s: f64,
    /// End-to-end compute latency (`tof_latency_s + 1 / f_sym_hz + eo_oe_latency_s`), seconds.
    pub latency_s: f64,
    /// Single-MZI 2x2 Hilbert-Schmidt gate fidelity evaluated via [`crate::photonic::MziMatrix2x2`] in `[0, 1]`.
    pub gate_fidelity_2x2: f64,
    /// End-to-end multi-stage unitary fidelity under phase noise, DAC quantization, and thermal drift in `[0, 1]`.
    pub unitary_fidelity: f64,
    /// Finite receiver optical signal-to-noise ratio including crosstalk, detector noise, and shot noise, dB.
    pub snr_db: f64,
    /// Photonic mesh silicon/LN die area proxy (`mzi_count * area_per_mzi_mm2`), mm².
    pub area_proxy_mm2: f64,
}

/// One sample point produced by a deterministic 1-D photonic budget sweep.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct OpticalBudgetPoint {
    /// Swept parameter value (optical depth, symbol rate in Hz, or temperature drift in K).
    pub parameter_value: f64,
    /// Evaluated optical link budget at `parameter_value`.
    pub metrics: OpticalBudgetMetrics,
}
