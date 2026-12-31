use crate::Result;
use crate::osc_screen::{CornerKind, OscNode};

#[doc = "Supported semiconductor technology nodes accepted from recant.asta.v1 reports."]
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum AstaNode {
    #[doc = "GlobalFoundries GF180MCU 180 nm 5LM 9K node."]
    Gf180Mcu5Lm9k,
    #[doc = "GlobalFoundries 22FDX 22 nm FD-SOI node."]
    Gf22Fdx,
    #[doc = "ASAP7 7 nm FinFET predictive node."]
    Asap7,
}

impl AstaNode {
    #[doc = "Canonical A-STA node identifier matching recant-netlist."]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Gf180Mcu5Lm9k => "gf180mcu_5lm_9k",
            Self::Gf22Fdx => "gf22fdx",
            Self::Asap7 => "asap7_7nm",
        }
    }

    #[doc = "Canonical short PDK identifier for recant-lab records."]
    pub const fn pdk_str(self) -> &'static str {
        match self {
            Self::Gf180Mcu5Lm9k => "gf180",
            Self::Gf22Fdx => "gf22fdx",
            Self::Asap7 => "asap7",
        }
    }

    #[doc = "Corresponding osc_screen technology node classification."]
    pub const fn osc_node(self) -> OscNode {
        match self {
            Self::Gf180Mcu5Lm9k => OscNode::Gf180,
            Self::Gf22Fdx => OscNode::Gf22Fdx,
            Self::Asap7 => OscNode::Custom,
        }
    }

    #[doc = "Nominal A-STA reference clock frequency f_ref in hertz."]
    pub const fn ref_freq_hz(self) -> u64 {
        match self {
            Self::Gf180Mcu5Lm9k => 1_000_000,
            Self::Gf22Fdx => 50_000_000,
            Self::Asap7 => 1_000_000_000,
        }
    }

    #[doc = "Nominal A-STA reference supply voltage V_ref in volts."]
    pub const fn ref_vdd_v(self) -> f64 {
        match self {
            Self::Gf180Mcu5Lm9k => 1.9,
            Self::Gf22Fdx => 0.80,
            Self::Asap7 => 0.70,
        }
    }

    #[doc = "Matched static CMOS reference energy per useful logic op in joules."]
    pub const fn cmos_ref_j_per_op(self) -> f64 {
        match self {
            Self::Gf180Mcu5Lm9k => 220.0e-15,
            Self::Gf22Fdx => 18.0e-15,
            Self::Asap7 => 4.5e-15,
        }
    }

    #[doc = "Minimum supra-threshold operating supply voltage in volts."]
    pub const fn vdd_min_v(self) -> f64 {
        match self {
            Self::Gf180Mcu5Lm9k => 0.85,
            Self::Gf22Fdx => 0.50,
            Self::Asap7 => 0.45,
        }
    }

    #[doc = "Maximum oxide-safe operating supply voltage in volts."]
    pub const fn vdd_max_v(self) -> f64 {
        match self {
            Self::Gf180Mcu5Lm9k => 3.60,
            Self::Gf22Fdx => 1.00,
            Self::Asap7 => 0.90,
        }
    }

    #[doc = "Validate operating clock voltage swing against node physical bounds."]
    pub fn validate_vdd(self, vdd_v: f64) -> Result<()> {
        if !vdd_v.is_finite() || vdd_v < self.vdd_min_v() || vdd_v > self.vdd_max_v() {
            return Err(format!(
                "v_swing_v {vdd_v} V outside valid supra-threshold range [{:.2}, {:.2}] V for {}",
                self.vdd_min_v(),
                self.vdd_max_v(),
                self.as_str()
            ));
        }
        Ok(())
    }

    #[doc = "Parse a supported A-STA node identifier strictly."]
    pub fn parse(s: &str) -> Result<Self> {
        match s.trim().to_ascii_lowercase().as_str() {
            "gf180mcu_5lm_9k" | "gf180" | "gf180mcu" => Ok(Self::Gf180Mcu5Lm9k),
            "gf22fdx" | "22nm" | "22fdx" => Ok(Self::Gf22Fdx),
            "asap7_7nm" | "asap7" => Ok(Self::Asap7),
            _ => Err(format!(
                "unsupported A-STA node {s:?}, expected gf180mcu_5lm_9k, gf22fdx or asap7_7nm"
            )),
        }
    }
}

#[doc = "Validated per-phase capacitive balance metrics from recant.asta.v1."]
#[derive(Clone, Debug, PartialEq)]
pub struct AstaBalance {
    #[doc = "Pre-trim worst-case capacitive imbalance fraction."]
    pub raw_delta_c_over_c: f64,
    #[doc = "Post-trim worst-case capacitive imbalance fraction."]
    pub post_trim_delta_c_over_c: f64,
    #[doc = "A-STA Q-coupled lock limit recorded during signoff."]
    pub q_coupled_lock_margin_frac: f64,
    #[doc = "Data-pattern capacitance modulation fraction."]
    pub data_modulation_frac: f64,
    #[doc = "Synthesized per-phase trim codes."]
    pub trim_codes: [u32; 4],
    #[doc = "Post-trim total capacitance per phase in farads."]
    pub trimmed_cap_f: [f64; 4],
}

#[doc = "Validated resonant-Q summary metrics from recant.asta.v1."]
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct AstaResonantQ {
    #[doc = "Total 4-phase tank capacitance in farads."]
    pub total_tank_cap_f: f64,
    #[doc = "Dynamic plus worst-corner leakage energy per useful op in joules."]
    pub logic_energy_j_per_op: f64,
    #[doc = "Worst-corner static leakage energy per useful op in joules."]
    pub worst_corner_leakage_j_per_op: f64,
    #[doc = "A-STA passive tank loss per useful op in joules."]
    pub tank_loss_j_per_op: f64,
    #[doc = "A-STA active sustainer overhead per useful op in joules."]
    pub sustainer_overhead_j_per_op: f64,
    #[doc = "A-STA total energy per useful op in joules."]
    pub total_energy_j_per_op: f64,
    #[doc = "A-STA break-even quality factor Q_min."]
    pub q_breakeven: f64,
    #[doc = "A-STA reported CMOS advantage ratio."]
    pub cmos_advantage_x: f64,
    #[doc = "Optional loaded per-phase LC resonant frequencies in hertz."]
    pub loaded_resonance_hz: Option<[f64; 4]>,
}

#[doc = "Validated single-corner timing and dissipation metrics from recant.asta.v1."]
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct AstaCorner {
    #[doc = "Process corner identifier (TT, SS or FF)."]
    pub corner: CornerKind,
    #[doc = "Junction temperature in degrees Celsius."]
    pub temp_c: f64,
    #[doc = "Worst node RC time constant in seconds."]
    pub worst_tau_node_s: f64,
    #[doc = "Worst adiabatic completion ratio tau_node / T_ramp."]
    pub worst_rc_to_tramp: f64,
    #[doc = "Worst ramp voltage tracking error fraction."]
    pub worst_voltage_err_frac: f64,
    #[doc = "Worst hold timing slack in seconds."]
    pub worst_hold_slack_s: f64,
    #[doc = "Worst recovery timing slack in seconds."]
    pub worst_recovery_slack_s: f64,
    #[doc = "Critical wire identifier."]
    pub critical_wire_id: usize,
    #[doc = "Total per-macro dynamic energy per cycle at (f_ref, V_ref) in joules."]
    pub dynamic_energy_j_per_cycle: f64,
    #[doc = "Total per-macro static leakage energy over 1/f_ref in joules."]
    pub leakage_energy_j_per_cycle: f64,
}

#[doc = "Validated GALS CDC link check record from recant.asta.v1."]
#[derive(Clone, Debug, PartialEq)]
pub struct AstaGalsCdc {
    #[doc = "CDC link name."]
    pub name: String,
    #[doc = "Synchronizer settling slack in seconds."]
    pub sync_slack_s: f64,
    #[doc = "Minimum required elastic FIFO depth."]
    pub required_fifo_depth: usize,
    #[doc = "Configured elastic FIFO depth."]
    pub configured_fifo_depth: usize,
    #[doc = "Whether the CDC link passed signoff."]
    pub passed: bool,
}

#[doc = "Validated post-layout recant.asta.v1 report ready for EM3D/oscillator coupling."]
#[derive(Clone, Debug, PartialEq)]
pub struct AstaInput {
    #[doc = "Macro or design identifier."]
    pub name: String,
    #[doc = "Normalized semiconductor technology node."]
    pub node: AstaNode,
    #[doc = "Characterization provenance label."]
    pub provenance: String,
    #[doc = "Optional arithmetic contract tag."]
    pub arithmetic: Option<String>,
    #[doc = "Per-phase capacitive balance metrics."]
    pub balance: AstaBalance,
    #[doc = "Maximum inter-phase clock skew in seconds."]
    pub phase_skew_s: f64,
    #[doc = "Worst anti-phase crosstalk ratio."]
    pub worst_crosstalk_ratio: f64,
    #[doc = "A-STA resonant-Q and CMOS reference summary."]
    pub resonant_q: AstaResonantQ,
    #[doc = "Validated PVT corners in deterministic [TT, SS, FF] order."]
    pub corners: [AstaCorner; 3],
    #[doc = "Optional validated GALS CDC boundary link checks."]
    pub gals_cdc: Vec<AstaGalsCdc>,
}

impl AstaInput {
    #[doc = "Maximum post-trim per-phase macro capacitance max(trimmed_cap_f[0..4]) in farads."]
    pub fn c_macro_phase_f(&self) -> f64 {
        self.balance
            .trimmed_cap_f
            .into_iter()
            .fold(0.0_f64, f64::max)
    }

    #[doc = "Sustainer overhead fraction extracted from A-STA resonant_q summary."]
    pub fn sustainer_overhead_frac(&self) -> f64 {
        if self.resonant_q.tank_loss_j_per_op > 0.0 {
            self.resonant_q.sustainer_overhead_j_per_op / self.resonant_q.tank_loss_j_per_op
        } else {
            0.0
        }
    }
}
