//! Hybrid adiabatic + photonic mapping data structures and Pareto point projections.

use recant_energy::pareto::{Architecture, OperatingRegime, ParetoPoint};
use recant_sim::optical_budget::ModulatorTech;

/// Recommended hybrid execution target for a mapped reversible kernel.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum HybridTarget {
    /// Execute on the 2LAL/S2LAL adiabatic PE tile array (preferred for nonlinear/bitwise or low-rate kernels).
    Adiabatic2Lal,
    /// Offload linear-unitary transform onto a thin-film LiNbO3 electro-optic Clements mesh `[I]`.
    PhotonicElectroOptic,
    /// Offload linear-unitary transform onto a thermo-optic Si Clements mesh `[I]`.
    PhotonicThermoOptic,
    /// Partition linear inner transforms onto photonic Clements MZI and nonlinear control/framing onto 2LAL tiles.
    HybridPartition,
}

impl HybridTarget {
    /// Canonical lowercase key for JSON output.
    pub const fn key(self) -> &'static str {
        match self {
            Self::Adiabatic2Lal => "adiabatic_2lal",
            Self::PhotonicElectroOptic => "photonic_electro_optic",
            Self::PhotonicThermoOptic => "photonic_thermo_optic",
            Self::HybridPartition => "hybrid_partition",
        }
    }

    /// Human-readable label for Markdown reports.
    pub const fn label(self) -> &'static str {
        match self {
            Self::Adiabatic2Lal => "Adiabatic 2LAL Tiles",
            Self::PhotonicElectroOptic => "Photonic Clements (LiNbO3)",
            Self::PhotonicThermoOptic => "Photonic Clements (Si)",
            Self::HybridPartition => "Hybrid 2LAL + Photonic",
        }
    }
}

/// Adiabatic 2LAL/S2LAL tile-array mapping metrics for one reversible kernel.
#[derive(Debug, Clone, PartialEq)]
pub struct AdiabaticTileMapping {
    /// Number of active adiabatic PE tiles allocated.
    pub tile_count: u64,
    /// Total routed word-hops across inter-PE mesh links.
    pub mesh_wirelength_hops: u128,
    /// Maximum word-hops on any single directed mesh channel.
    pub max_channel_congestion: u128,
    /// Total issued word-level reversible operations (forward + backward).
    pub issued_ops: u64,
    /// Total issued 2LAL stage equivalents (forward + backward).
    pub issued_stage_equivalents: u64,
    /// Total power-clock cycles (forward + backward).
    pub cycles: u64,
    /// Power-clock frequency, hertz.
    pub clock_hz: f64,
    /// Resonant tank recovery efficiency `eta` from the stage-2 pick.
    pub tank_recovery_eta: f64,
    /// Clocked-mode total ledger energy low end, joules.
    pub clocked_energy_j_lo: f64,
    /// Clocked-mode total ledger energy high end, joules.
    pub clocked_energy_j_hi: f64,
    /// Gated-mode total ledger energy low end, joules.
    pub gated_energy_j_lo: f64,
    /// Gated-mode total ledger energy high end, joules.
    pub gated_energy_j_hi: f64,
    /// Midpoint clocked-mode energy per issued reversible operation, joules.
    pub energy_per_op_j: f64,
    /// Total kernel execution latency (`cycles / clock_hz`), seconds.
    pub cycle_latency_s: f64,
    /// Die area proxy for the allocated adiabatic tiles, mm².
    pub area_proxy_mm2: f64,
    /// Stage-2 calibration label from [`crate::prices::Prices::label`].
    pub provenance_label: String,
    /// Whether the underlying stage-2 pick is gate-closed calibrated.
    pub calibrated: bool,
}

/// Photonic Clements MZI mesh mapping metrics for one reversible kernel `[I]`.
#[derive(Debug, Clone, PartialEq)]
pub struct PhotonicMeshMapping {
    /// Mapped optical waveguide mode count `N`.
    pub mode_count: usize,
    /// Total programmable 2x2 MZIs (`N * (N - 1) / 2` for full Clements depth `N`).
    pub mzi_count: usize,
    /// Optical stage depth (`N`).
    pub optical_depth: usize,
    /// Phase-shifter modulator technology.
    pub modulator_tech: ModulatorTech,
    /// Total optical insertion loss through couplers, waveguides, and mesh depth, dB.
    pub insertion_loss_db: f64,
    /// Wall-plug laser electrical power, watts.
    pub laser_wallplug_w: f64,
    /// Steady-state thermal/bias phase-shifter tuning power, watts.
    pub heater_tuning_w: f64,
    /// Total electrical power draw (laser + heater + transceiver), watts.
    pub total_power_w: f64,
    /// Effective electrical energy per reversible 2x2 MZI operation, joules.
    pub energy_per_op_j: f64,
    /// Single-pass end-to-end optical latency (`tof + 1/f_sym + eo_oe`), seconds.
    pub latency_s: f64,
    /// Number of pipelined optical passes (`ceil(issued_ops / mzi_count)`) to complete the kernel.
    pub kernel_passes: u64,
    /// Full-kernel pipelined wall-clock latency (`latency_s + (kernel_passes - 1) / f_sym`), seconds.
    pub kernel_latency_s: f64,
    /// End-to-end Clements unitary fidelity in `[0.0, 1.0]`.
    pub unitary_fidelity: f64,
    /// Receiver optical SNR, dB.
    pub snr_db: f64,
    /// Reversible 2x2 MZI operation throughput, ops/s.
    pub throughput_ops_per_s: f64,
    /// Photonic mesh die area proxy, mm².
    pub area_proxy_mm2: f64,
    /// Whether this kernel's core math is a linear/unitary transform natively suited to Clements optics.
    pub linear_reversible_fit: bool,
    /// Provenance tag (always `"[I]"` uncalibrated analytical model).
    pub provenance_tag: &'static str,
}

/// Conventional RV32I CMOS reference row from Baseline A (`[S]`).
#[derive(Debug, Clone, PartialEq)]
pub struct CmosReferenceMetrics {
    /// Baseline A workload name.
    pub workload: String,
    /// Total workload energy, joules.
    pub energy_j: f64,
    /// Total workload latency, seconds.
    pub latency_s: f64,
    /// Effective CMOS energy normalized per reversible engine op, joules.
    pub energy_per_op_j: f64,
    /// Provenance tag (`"[S]"` gate-level post-route simulation).
    pub provenance_tag: &'static str,
}

/// Unified adiabatic + photonic + CMOS mapping record for a single reversible kernel.
#[derive(Debug, Clone, PartialEq)]
pub struct HybridKernelMapping {
    /// Short stable kernel identifier.
    pub kernel_key: String,
    /// Human-readable kernel name.
    pub kernel_name: String,
    /// 2LAL adiabatic tile-array mapping.
    pub adiabatic_2lal: AdiabaticTileMapping,
    /// Thermo-optic silicon Clements MZI mapping `[I]`.
    pub photonic_si: PhotonicMeshMapping,
    /// Electro-optic thin-film LiNbO3 Clements MZI mapping `[I]`.
    pub photonic_ln: PhotonicMeshMapping,
    /// Optional matched Baseline A RV32I CMOS reference.
    pub cmos_reference: Option<CmosReferenceMetrics>,
    /// Deterministic hybrid co-design placement recommendation.
    pub recommended_target: HybridTarget,
    /// Short physical rationale for [`Self::recommended_target`].
    pub recommendation_reason: String,
}

impl HybridKernelMapping {
    /// Project this kernel's architecture mappings into full-kernel [`ParetoPoint`] candidates.
    ///
    /// Every architecture uses consistent full-kernel execution latency (`cycle_latency_s`,
    /// `kernel_latency_s`, and Baseline A `latency_s`) and per-operation energy.
    pub fn to_pareto_points(&self) -> Vec<ParetoPoint> {
        let mut pts = Vec::with_capacity(4);
        let ad = &self.adiabatic_2lal;
        let ad_power = if ad.cycle_latency_s > 0.0 {
            0.5 * (ad.clocked_energy_j_lo + ad.clocked_energy_j_hi) / ad.cycle_latency_s
        } else {
            ad.energy_per_op_j * ad.clock_hz
        };
        pts.push(ParetoPoint {
            id: format!("{}_2lal", self.kernel_key),
            architecture: Architecture::Adiabatic2Lal,
            regime: OperatingRegime::RoomTempBalanced,
            label: format!("{} 2LAL ({} tiles)", self.kernel_name, ad.tile_count),
            frequency_hz: ad.clock_hz,
            energy_per_op_j: ad.energy_per_op_j,
            latency_s: ad.cycle_latency_s,
            power_w: ad_power,
            fidelity: 1.0,
            area_proxy_mm2: ad.area_proxy_mm2,
            calibrated: ad.calibrated,
            provenance_tag: "[SIM on I]",
            provenance_note: format!(
                "{}; engine ledger [SIM on I] with [I] unit assumptions",
                ad.provenance_label
            ),
        });
        for (suffix, arch, pm) in [
            (
                "phot_si",
                Architecture::PhotonicClementsSi,
                &self.photonic_si,
            ),
            (
                "phot_ln",
                Architecture::PhotonicClementsLn,
                &self.photonic_ln,
            ),
        ] {
            pts.push(ParetoPoint {
                id: format!("{}_{suffix}", self.kernel_key),
                architecture: arch,
                regime: OperatingRegime::HighThroughputOptical,
                label: format!(
                    "{} {} (N={}, {} passes)",
                    self.kernel_name,
                    pm.modulator_tech.label(),
                    pm.mode_count,
                    pm.kernel_passes
                ),
                frequency_hz: pm.throughput_ops_per_s / (pm.mzi_count as f64),
                energy_per_op_j: pm.energy_per_op_j,
                latency_s: pm.kernel_latency_s,
                power_w: pm.total_power_w,
                fidelity: pm.unitary_fidelity,
                area_proxy_mm2: pm.area_proxy_mm2,
                calibrated: false,
                provenance_tag: pm.provenance_tag,
                provenance_note: format!(
                    "UNCALIBRATED analytical photonic Clements mesh (N={}, MZI={}, passes={}, loss={:.2} dB); not measured silicon",
                    pm.mode_count, pm.mzi_count, pm.kernel_passes, pm.insertion_loss_db
                ),
            });
        }
        if let Some(cmos) = &self.cmos_reference {
            let cmos_power = cmos.energy_j / cmos.latency_s;
            pts.push(ParetoPoint {
                id: format!("{}_cmos", self.kernel_key),
                architecture: Architecture::Rv32iCmos,
                regime: OperatingRegime::RoomTempBalanced,
                label: format!("{} Baseline A ({})", self.kernel_name, cmos.workload),
                frequency_hz: 500.0e6,
                energy_per_op_j: cmos.energy_per_op_j,
                latency_s: cmos.latency_s,
                power_w: cmos_power,
                fidelity: 1.0,
                area_proxy_mm2: 0.003_354_129,
                calibrated: false,
                provenance_tag: cmos.provenance_tag,
                provenance_note:
                    "UNCALIBRATED Baseline A post-route gate-level simulation; not measured silicon"
                        .into(),
            });
        }
        pts
    }
}
