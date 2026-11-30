//! Node presets: the device and wiring numbers the model takes from a process
//! node, each with its source. The stage time constant and k_C of ASAP7 are
//! generated from our SPICE runs and Baseline A's routed nets (#94, #17);
//! the energy figures are recant-energy's stage-2 sets (CALIBRATED at 10 MHz,
//! gate closed; UNCALIBRATED at 1 MHz, gate open; #23, crates/recant-energy/src/calibrate.rs). The Liberty-derived values
//! describe standard CMOS cells. Some values are the pre-SPICE estimates of
//! #2, and each one's doc says so; a value with neither a source nor an
//! estimate in #2 is `None`, to come from a foundry PDK (under NDA) or our
//! own SPICE runs.

use crate::presets_asap7 as liberty;
use crate::presets_tgate as tgate;

/// The process-node numbers the model uses.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct NodePreset {
    /// Node name.
    pub name: &'static str,
    /// Nominal supply, volts.
    pub vdd_nominal_v: f64,
    /// Supply range swept for the adiabatic domain, volts (up to nominal).
    pub vdd_sweep_v: (f64, f64),
    /// Time constant of one transmission-gate stage from its devices and
    /// the cell-level load only (low, high), seconds: NO interconnect
    /// between stages. A consumer takes the stage time constant from
    /// [`NodePreset::tau_stage_s`], never from this field alone.
    pub tau_stage_device_s: Option<(f64, f64)>,
    /// The time constant the wiring between stages adds (low, high),
    /// seconds. A consumer takes the stage time constant from
    /// [`NodePreset::tau_stage_s`], never from this field alone.
    pub tau_stage_wire_s: Option<(f64, f64)>,
    /// Adiabatic-to-CMOS switched capacitance per logical bit (low, high),
    /// the `k_c` of [`crate::advantage::AdvantageInputs`]: gates, devices,
    /// in-cell wiring and routed wire, the clocks left out (they are the
    /// tank load and the CMOS activity).
    pub k_c_total: Option<(f64, f64)>,
    /// Capacitance of a parked storage node, farads.
    pub park_node_f: Option<f64>,
    /// Gate overlap capacitance of a park/wake isolation switch, farads.
    pub switch_overlap_f: Option<f64>,
    /// Input capacitance of the minimum inverter, farads.
    pub inverter_input_f: Option<f64>,
    /// Off-state supply current of the minimum inverter with its input low
    /// (the NMOS off), amperes.
    pub inverter_off_a: Option<f64>,
    /// Saturation current and off current of the standard-Vt NMOS per metre
    /// of width as published (A/m; the normalization, footprint or effective
    /// fin width, is the source's, which may differ by 2–3× for FinFETs), and
    /// the supply they were measured at (V).
    pub nmos_ion_ioff_per_m: Option<(f64, f64, f64)>,
}

impl NodePreset {
    /// The stage time constant (low, high), seconds: the device part plus
    /// the wire part, low with low and high with high. `None` while either
    /// is unknown, so a model where wiring matters cannot run on the device
    /// part alone (it must refuse `None`, not substitute the device value).
    pub fn tau_stage_s(&self) -> Option<(f64, f64)> {
        let (lo, hi) = self.tau_stage_device_s?;
        let (wlo, whi) = self.tau_stage_wire_s?;
        Some((lo + wlo, hi + whi))
    }
}

/// ASAP7 (7 nm predictive PDK), LVT, TT corner, 25 °C.
///
/// The Liberty values are generated from
/// `crates/recant-spice/tests/data/invx1_lvt_tt.lib` (an extract of
/// `asap7sc7p5t_INVBUF_LVT_TT_nldm_220122.lib`) into [`crate::presets_asap7`].
///
/// - `vdd_nominal_v`: `nom_voltage` of the ASAP7 7.5-track TT Liberty.
/// - `vdd_sweep_v`: 0.4 V up to nominal, the Phase 2 sweep of #2 §4.4.
/// - `tau_stage_device_s`: R_on · C_load from the T-gate sweep (#94),
///   generated from `crates/recant-spice/tests/data/tgate_tau.tsv` into
///   [`crate::presets_tgate`]: the 1-fin cell TG with its extracted
///   contacts on the fitted LVT TT cards at 25 °C and the nominal supply,
///   lowest and highest R_on over the signal swing; C_load is one S2LAL
///   buffer (three 1-fin gates), the TG's own capacitance at its output and
///   the extracted capacitance of that node inside its cell. No wiring
///   between stages.
/// - `tau_stage_wire_s`: the wire part (#17), generated into
///   [`crate::presets_tgate`] from the same T-gate row and
///   `crates/recant-spice/tests/data/wire_nets.tsv` (Baseline A's routed,
///   OpenRCX-extracted PicoRV32: the fan-out-1 data nets' median and
///   90th-percentile wire C and R, times the 2LAL buffer's length scale):
///   the Elmore term the wire adds with the stage's gates at its far end,
///   low = lowest R_on with the median net, high = highest R_on with the
///   90th-percentile net. The ngspice lag of the wired 2LAL buffer at this
///   point falls inside the range (`recant-s2lal --wires`, #17).
/// - `k_c_total`: generated into [`crate::presets_tgate`] (#17): the 2LAL
///   buffer and AND against BUFx2 and AND2x2 (their Liberty input pin and
///   their output capacitance measured on the PEX cell,
///   `crates/recant-spice/tests/data/cmos_caps.tsv`), both with the same
///   median and 90th-percentile routed nets; lowest and highest of the four.
/// - `park_node_f`, `switch_overlap_f`: 1.0 fF and 0.15 fF, a pre-SPICE
///   ESTIMATE (#2 §4.2).
/// - `inverter_input_f`: pin A capacitance of `INVx1_ASAP7_75t_L`.
/// - `inverter_off_a`: the `(!A * Y)` VDD leakage power of the same cell
///   divided by the nominal supply (matched by the calibrated SPICE model,
///   #14).
pub const ASAP7: NodePreset = NodePreset {
    name: "ASAP7 LVT TT 25 °C",
    vdd_nominal_v: liberty::NOM_VOLTAGE_V,
    vdd_sweep_v: (0.4, liberty::NOM_VOLTAGE_V),
    tau_stage_device_s: Some((tgate::TAU_STAGE_LOW_S, tgate::TAU_STAGE_HIGH_S)),
    tau_stage_wire_s: Some((tgate::TAU_STAGE_WIRE_LOW_S, tgate::TAU_STAGE_WIRE_HIGH_S)),
    k_c_total: Some((tgate::K_C_TOTAL_LOW, tgate::K_C_TOTAL_HIGH)),
    park_node_f: Some(1.0e-15),
    switch_overlap_f: Some(0.15e-15),
    inverter_input_f: Some(liberty::INVX1_INPUT_F),
    inverter_off_a: Some(liberty::INVX1_LEAKAGE_W / liberty::NOM_VOLTAGE_V),
    nmos_ion_ioff_per_m: None,
};

// The sweep must run upward from its floor to the generated nominal supply.
const _: () = assert!(ASAP7.vdd_sweep_v.0 < ASAP7.vdd_sweep_v.1);
// The generated T-gate values were taken at the preset's nominal supply.
const _: () = assert!(tgate::VDD_V == liberty::NOM_VOLTAGE_V);
// The generated τ_stage ranges must be ordered and positive.
const _: () =
    assert!(0.0 < tgate::TAU_STAGE_LOW_S && tgate::TAU_STAGE_LOW_S < tgate::TAU_STAGE_HIGH_S);
const _: () = assert!(
    0.0 < tgate::TAU_STAGE_WIRE_LOW_S && tgate::TAU_STAGE_WIRE_LOW_S < tgate::TAU_STAGE_WIRE_HIGH_S
);
const _: () = assert!(0.0 < tgate::K_C_TOTAL_LOW && tgate::K_C_TOTAL_LOW < tgate::K_C_TOTAL_HIGH);
/// The 16/12 nm FinFET class (TSMC 16FF/16FFC/12FFC, GlobalFoundries
/// 14LPP/12LP), from public data only (#13 research, 2026-11-02).
///
/// - `vdd_nominal_v`: 0.80 V: TSMC 16/12 (Aragio Solutions, "TSMC 16/12 RF
///   Product Brief", Rev 1A, 2018, recommended operating conditions,
///   0.72–0.88 V); GlobalFoundries 14LPP (product brief PB14LPP-1.3, 2018)
///   and 12LP (CMC Microsystems; Europractice) also 0.8 V nominal.
/// - `vdd_sweep_v`: 0.4–0.8 V, our choice: the ASAP7 sweep floor of #2 §4.4
///   up to this node's nominal supply.
/// - `nmos_ion_ioff_per_m`: 520 µA/µm and 30 pA/µm at 0.75 V, TSMC 16FF SVt
///   NMOS, measured; the abstract does not state the width normalization
///   (S.-Y. Wu et al., "A 16nm FinFET CMOS technology for
///   mobile SoC and computing applications", IEDM 2013, paper 9.1).
/// - Not public, so `None`: per-flavour thresholds, gate and overlap
///   capacitance, stage time constant (no measured FO4 or wire RC is
///   published), and the minimum inverter's capacitance and leakage. They
///   need a foundry PDK or SPICE; predictive models (PTM-MG 16/14 nm,
///   FreePDK15) exist but are not this node.
pub const FINFET_16_12: NodePreset = NodePreset {
    name: "16/12 nm FinFET class (public data)",
    vdd_nominal_v: 0.80,
    vdd_sweep_v: (0.4, 0.80),
    tau_stage_device_s: None,
    tau_stage_wire_s: None,
    k_c_total: None,
    park_node_f: None,
    switch_overlap_f: None,
    inverter_input_f: None,
    inverter_off_a: None,
    nmos_ion_ioff_per_m: Some((520.0, 30e-12 / 1e-6, 0.75)),
};

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn stage_time_constant_adds_the_wire_part() {
        let (lo, hi) = ASAP7.tau_stage_s().expect("both parts are generated");
        assert_eq!(lo, tgate::TAU_STAGE_LOW_S + tgate::TAU_STAGE_WIRE_LOW_S);
        assert_eq!(hi, tgate::TAU_STAGE_HIGH_S + tgate::TAU_STAGE_WIRE_HIGH_S);
        let wired = NodePreset {
            tau_stage_device_s: Some((0.25, 0.75)),
            tau_stage_wire_s: Some((2.0, 4.0)),
            ..ASAP7
        };
        // binary-exact values, so the sums compare exactly
        assert_eq!(wired.tau_stage_s(), Some((2.25, 4.75)));
        let no_wire = NodePreset {
            tau_stage_wire_s: None,
            ..ASAP7
        };
        assert_eq!(no_wire.tau_stage_s(), None);
        assert_eq!(FINFET_16_12.tau_stage_s(), None);
    }
}
