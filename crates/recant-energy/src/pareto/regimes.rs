//! Operating-regime evaluation sweeps and global multi-regime Pareto report assembly.

use recant_sim::optical_budget::{ModulatorTech, OpticalBudgetConfig};
use recant_sim::presets::ASAP7;
use recant_sim::tank_sweep::ResonantClockConfig;

use crate::pareto::models::{
    AdiabaticPointSpec, RegimeBreakevenCtx, build_adiabatic_point, build_cmos_point,
    build_photonic_point, build_regime_breakevens, load_calibrated_ref,
};
use crate::pareto::{
    Architecture, OperatingRegime, PARETO_SCHEMA_VERSION, ParetoError, ParetoObjective,
    ParetoReport, RegimeReport, canonical_point_cmp, pareto_frontier,
};

/// Evaluate all architectures, frontiers, and breakevens for one [`OperatingRegime`].
pub fn evaluate_regime(regime: OperatingRegime) -> Result<RegimeReport, ParetoError> {
    let r = load_calibrated_ref()?;
    let (mut candidates, tank_cfg, phot_ln, ref_2lal_e, be_ctx) = match regime {
        OperatingRegime::EdgeMicroWatt => {
            let mut phot_si =
                OpticalBudgetConfig::clements_unitary(ModulatorTech::ThermoOpticSi, 4, 1.0e8);
            phot_si.noise.delta_temp_k = 0.5;
            let mut phot_ln =
                OpticalBudgetConfig::clements_unitary(ModulatorTech::ElectroOpticLiNbO3, 4, 1.0e8);
            phot_ln.noise.delta_temp_k = 0.5;
            let p_2lal_1m = build_adiabatic_point(
                AdiabaticPointSpec {
                    id: "edge_2lal_1mhz",
                    arch: Architecture::Adiabatic2Lal,
                    regime,
                    label: "2LAL 1 MHz Q=150",
                    freq_hz: 1.0e6,
                    q_tank: 150.0,
                    vdd_scale: 0.85,
                    leak_scale: 1.0,
                    is_stage2_pick: false,
                },
                &r,
            )?;
            let ref_e = p_2lal_1m.energy_per_op_j;
            let pts = vec![
                build_adiabatic_point(
                    AdiabaticPointSpec {
                        id: "edge_2lal_250khz",
                        arch: Architecture::Adiabatic2Lal,
                        regime,
                        label: "2LAL 250 kHz Q=180",
                        freq_hz: 2.5e5,
                        q_tank: 180.0,
                        vdd_scale: 0.85,
                        leak_scale: 1.0,
                        is_stage2_pick: false,
                    },
                    &r,
                )?,
                p_2lal_1m,
                build_adiabatic_point(
                    AdiabaticPointSpec {
                        id: "edge_s2lal_1mhz",
                        arch: Architecture::AdiabaticS2lal,
                        regime,
                        label: "S2LAL 1 MHz Q=150",
                        freq_hz: 1.0e6,
                        q_tank: 150.0,
                        vdd_scale: 0.85,
                        leak_scale: 1.0,
                        is_stage2_pick: false,
                    },
                    &r,
                )?,
                build_cmos_point(
                    "edge_cmos_5mhz",
                    regime,
                    "RV32I CMOS 5 MHz proxy",
                    0.05,
                    0.85,
                    &r,
                ),
                build_photonic_point(
                    "edge_phot_si_n4",
                    regime,
                    "Clements Si N=4 100 MHz",
                    &phot_si,
                )?,
                build_photonic_point(
                    "edge_phot_ln_n4",
                    regime,
                    "Clements LN N=4 100 MHz",
                    &phot_ln,
                )?,
            ];
            let mut tc = ResonantClockConfig::s2lal_asap7_nominal(1.0e6);
            tc.q_tank = 150.0;
            tc.vdd_v = ASAP7.vdd_nominal_v * 0.85;
            (
                pts,
                tc,
                phot_ln,
                ref_e,
                RegimeBreakevenCtx {
                    vdd_scale: 0.85,
                    leak_scale: 1.0,
                    res_scale: 1.0,
                },
            )
        }
        OperatingRegime::RoomTempBalanced => {
            let phot_si =
                OpticalBudgetConfig::clements_unitary(ModulatorTech::ThermoOpticSi, 8, 5.0e9);
            let phot_ln =
                OpticalBudgetConfig::clements_unitary(ModulatorTech::ElectroOpticLiNbO3, 8, 5.0e9);
            let p_2lal_10m = build_adiabatic_point(
                AdiabaticPointSpec {
                    id: "room_2lal_10mhz",
                    arch: Architecture::Adiabatic2Lal,
                    regime,
                    label: "2LAL 10 MHz stage2",
                    freq_hz: 10.0e6,
                    q_tank: 120.0,
                    vdd_scale: 1.0,
                    leak_scale: 1.0,
                    is_stage2_pick: true,
                },
                &r,
            )?;
            let ref_e = p_2lal_10m.energy_per_op_j;
            let pts = vec![
                p_2lal_10m,
                build_adiabatic_point(
                    AdiabaticPointSpec {
                        id: "room_2lal_25mhz",
                        arch: Architecture::Adiabatic2Lal,
                        regime,
                        label: "2LAL 25 MHz Q=120",
                        freq_hz: 25.0e6,
                        q_tank: 120.0,
                        vdd_scale: 1.0,
                        leak_scale: 1.0,
                        is_stage2_pick: false,
                    },
                    &r,
                )?,
                build_adiabatic_point(
                    AdiabaticPointSpec {
                        id: "room_s2lal_10mhz",
                        arch: Architecture::AdiabaticS2lal,
                        regime,
                        label: "S2LAL 10 MHz Q=120",
                        freq_hz: 10.0e6,
                        q_tank: 120.0,
                        vdd_scale: 1.0,
                        leak_scale: 1.0,
                        is_stage2_pick: false,
                    },
                    &r,
                )?,
                build_cmos_point(
                    "room_cmos_500mhz",
                    regime,
                    "RV32I CMOS 500 MHz",
                    1.0,
                    1.0,
                    &r,
                ),
                build_photonic_point("room_phot_si_n8", regime, "Clements Si N=8 5 GHz", &phot_si)?,
                build_photonic_point("room_phot_ln_n8", regime, "Clements LN N=8 5 GHz", &phot_ln)?,
            ];
            let tc = ResonantClockConfig::s2lal_asap7_nominal(10.0e6);
            (
                pts,
                tc,
                phot_ln,
                ref_e,
                RegimeBreakevenCtx {
                    vdd_scale: 1.0,
                    leak_scale: 1.0,
                    res_scale: 1.0,
                },
            )
        }
        OperatingRegime::Cryo77K => {
            let mut phot_si =
                OpticalBudgetConfig::clements_unitary(ModulatorTech::ThermoOpticSi, 8, 10.0e9);
            phot_si.p_heater_per_mzi_w *= 2.5;
            phot_si.noise.delta_temp_k = 0.2;
            let mut phot_ln =
                OpticalBudgetConfig::clements_unitary(ModulatorTech::ElectroOpticLiNbO3, 8, 10.0e9);
            phot_ln.noise.delta_temp_k = 0.2;
            let p_2lal_cryo = build_adiabatic_point(
                AdiabaticPointSpec {
                    id: "cryo_2lal_10mhz",
                    arch: Architecture::Adiabatic2Lal,
                    regime,
                    label: "2LAL 10 MHz 77 K Q=250",
                    freq_hz: 10.0e6,
                    q_tank: 250.0,
                    vdd_scale: 0.78,
                    leak_scale: 1.0e-3,
                    is_stage2_pick: false,
                },
                &r,
            )?;
            let ref_e = p_2lal_cryo.energy_per_op_j;
            let pts = vec![
                build_adiabatic_point(
                    AdiabaticPointSpec {
                        id: "cryo_2lal_1mhz",
                        arch: Architecture::Adiabatic2Lal,
                        regime,
                        label: "2LAL 1 MHz 77 K Q=300",
                        freq_hz: 1.0e6,
                        q_tank: 300.0,
                        vdd_scale: 0.78,
                        leak_scale: 1.0e-3,
                        is_stage2_pick: false,
                    },
                    &r,
                )?,
                p_2lal_cryo,
                build_adiabatic_point(
                    AdiabaticPointSpec {
                        id: "cryo_s2lal_10mhz",
                        arch: Architecture::AdiabaticS2lal,
                        regime,
                        label: "S2LAL 10 MHz 77 K Q=250",
                        freq_hz: 10.0e6,
                        q_tank: 250.0,
                        vdd_scale: 0.78,
                        leak_scale: 1.0e-3,
                        is_stage2_pick: false,
                    },
                    &r,
                )?,
                build_cmos_point(
                    "cryo_cmos_600mhz",
                    regime,
                    "RV32I CMOS 77 K proxy",
                    1.2,
                    0.78,
                    &r,
                ),
                build_photonic_point(
                    "cryo_phot_si_n8",
                    regime,
                    "Clements Si N=8 10 GHz 77 K",
                    &phot_si,
                )?,
                build_photonic_point(
                    "cryo_phot_ln_n8",
                    regime,
                    "Clements LN N=8 10 GHz 77 K",
                    &phot_ln,
                )?,
            ];
            let mut tc = ResonantClockConfig::s2lal_asap7_nominal(10.0e6);
            tc.q_tank = 250.0;
            tc.vdd_v = ASAP7.vdd_nominal_v * 0.78;
            tc.channel_ohm *= 0.70;
            (
                pts,
                tc,
                phot_ln,
                ref_e,
                RegimeBreakevenCtx {
                    vdd_scale: 0.78,
                    leak_scale: 1.0e-3,
                    res_scale: 0.70,
                },
            )
        }
        OperatingRegime::HighThroughputOptical => {
            let phot_si_n8 =
                OpticalBudgetConfig::clements_unitary(ModulatorTech::ThermoOpticSi, 8, 25.0e9);
            let phot_ln_n8 =
                OpticalBudgetConfig::clements_unitary(ModulatorTech::ElectroOpticLiNbO3, 8, 25.0e9);
            let phot_ln_n16 = OpticalBudgetConfig::clements_unitary(
                ModulatorTech::ElectroOpticLiNbO3,
                16,
                40.0e9,
            );
            let p_2lal_50m = build_adiabatic_point(
                AdiabaticPointSpec {
                    id: "opt_2lal_50mhz",
                    arch: Architecture::Adiabatic2Lal,
                    regime,
                    label: "2LAL 50 MHz Q=100",
                    freq_hz: 50.0e6,
                    q_tank: 100.0,
                    vdd_scale: 1.0,
                    leak_scale: 1.0,
                    is_stage2_pick: false,
                },
                &r,
            )?;
            let ref_e = p_2lal_50m.energy_per_op_j;
            let pts = vec![
                p_2lal_50m,
                build_adiabatic_point(
                    AdiabaticPointSpec {
                        id: "opt_s2lal_50mhz",
                        arch: Architecture::AdiabaticS2lal,
                        regime,
                        label: "S2LAL 50 MHz Q=100",
                        freq_hz: 50.0e6,
                        q_tank: 100.0,
                        vdd_scale: 1.0,
                        leak_scale: 1.0,
                        is_stage2_pick: false,
                    },
                    &r,
                )?,
                build_cmos_point(
                    "opt_cmos_500mhz",
                    regime,
                    "RV32I CMOS 500 MHz",
                    1.0,
                    1.0,
                    &r,
                ),
                build_photonic_point(
                    "opt_phot_si_n8_25g",
                    regime,
                    "Clements Si N=8 25 GHz",
                    &phot_si_n8,
                )?,
                build_photonic_point(
                    "opt_phot_ln_n8_25g",
                    regime,
                    "Clements LN N=8 25 GHz",
                    &phot_ln_n8,
                )?,
                build_photonic_point(
                    "opt_phot_ln_n16_40g",
                    regime,
                    "Clements LN N=16 40 GHz",
                    &phot_ln_n16,
                )?,
            ];
            let mut tc = ResonantClockConfig::s2lal_asap7_nominal(50.0e6);
            tc.q_tank = 100.0;
            (
                pts,
                tc,
                phot_ln_n16,
                ref_e,
                RegimeBreakevenCtx {
                    vdd_scale: 1.0,
                    leak_scale: 1.0,
                    res_scale: 1.0,
                },
            )
        }
    };

    candidates.sort_by(canonical_point_cmp);
    let frontier_2d = pareto_frontier(&candidates, ParetoObjective::EnergyLatency2D)?;
    let frontier_3d_fidelity =
        pareto_frontier(&candidates, ParetoObjective::EnergyLatencyFidelity3D)?;
    let frontier_3d_area = pareto_frontier(&candidates, ParetoObjective::EnergyLatencyArea3D)?;
    let breakevens = build_regime_breakevens(regime, &r, be_ctx, &tank_cfg, &phot_ln, ref_2lal_e)?;

    Ok(RegimeReport {
        regime,
        candidates,
        frontier_2d,
        frontier_3d_fidelity,
        frontier_3d_area,
        breakevens,
    })
}

/// Evaluate all four operating regimes and compute global multi-architecture Pareto frontiers.
pub fn evaluate_all_regimes() -> Result<ParetoReport, ParetoError> {
    let mut regimes = Vec::with_capacity(OperatingRegime::ALL.len());
    let mut pooled = Vec::new();
    for regime in OperatingRegime::ALL {
        let rep = evaluate_regime(regime)?;
        pooled.extend(rep.candidates.iter().cloned());
        regimes.push(rep);
    }
    let global_frontier_2d = pareto_frontier(&pooled, ParetoObjective::EnergyLatency2D)?;
    let global_frontier_3d_fidelity =
        pareto_frontier(&pooled, ParetoObjective::EnergyLatencyFidelity3D)?;
    let global_frontier_3d_area = pareto_frontier(&pooled, ParetoObjective::EnergyLatencyArea3D)?;
    Ok(ParetoReport {
        schema_version: PARETO_SCHEMA_VERSION,
        provenance_banner: "Multi-architecture Pareto co-design report: stage2-10MHz 2LAL TT 25 C is CALIBRATED [SIM on I] (gate closed, with [I] composition assumptions); Baseline A RV32I CMOS is post-route gate-level simulation [S]; ALL photonic Clements MZI, off-pick resonant sweep, and Cryo 77 K projections are UNCALIBRATED analytical models [I]. No measured silicon hardware claims are made.".into(),
        regimes,
        global_frontier_2d,
        global_frontier_3d_fidelity,
        global_frontier_3d_area,
    })
}
