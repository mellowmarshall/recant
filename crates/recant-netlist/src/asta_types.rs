#![doc = "Typed network, configuration, and report structures for Adiabatic Static Timing Analysis (A-STA)."]

use std::collections::BTreeMap;

use crate::asta_char::{ClockWaveform, ProcessCorner, TechNode};
use crate::asta_ingest::{Em3dResonatorEntry, MAX_RESONATOR_Q};

#[doc = "Extracted wire RC and anti-phase coupling capacitance for one signal net."]
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct NetRc {
    #[doc = "Series interconnect resistance in ohms."]
    pub r_wire_ohm: f64,
    #[doc = "Total net interconnect capacitance in farads."]
    pub c_wire_f: f64,
    #[doc = "Coupling capacitance to anti-phase aggressors in farads."]
    pub c_anti_f: f64,
}

#[doc = "Extracted H-tree clock branch RC, pad/ballast cap, and crosstalk metrics for one phase."]
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct ClockPhaseRc {
    #[doc = "Phase index `0..4`."]
    pub phase: usize,
    #[doc = "Clock distribution resistance in ohms."]
    pub r_clk_ohm: f64,
    #[doc = "Clock distribution plus pad/ballast capacitance in farads."]
    pub c_clk_f: f64,
    #[doc = "Root-to-leaf Elmore delay in seconds."]
    pub tau_elmore_s: f64,
    #[doc = "Anti-phase clock-to-clock coupling capacitance in farads."]
    pub c_anti_f: f64,
}

#[doc = "Binary-weighted guard-ringed MIM trim capacitor bank parameters per phase."]
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct MimTrimBankSpec {
    #[doc = "Trim resolution in bits (`1..=12`)."]
    pub bits: u8,
    #[doc = "Unit LSB trim capacitance step in farads."]
    pub step_cap_f: f64,
    #[doc = "Baseline parasitic capacitance when trim code is zero, in farads."]
    pub base_cap_f: f64,
}

impl MimTrimBankSpec {
    #[doc = "Maximum digital trim code `(1 << bits) - 1`."]
    pub fn max_code(self) -> u32 {
        if self.bits == 0 || self.bits > 12 {
            0
        } else {
            (1u32 << self.bits) - 1
        }
    }

    #[doc = "Capacitance contributed at trim code `code` in farads."]
    pub fn cap_at_code(self, code: u32) -> f64 {
        self.base_cap_f + f64::from(code.min(self.max_code())) * self.step_cap_f
    }
}

#[doc = "GALS inter-island asynchronous/mesochronous CDC FIFO boundary link."]
#[derive(Clone, Debug, PartialEq)]
pub struct GalsCdcLink {
    #[doc = "Link identifier."]
    pub name: String,
    #[doc = "Source resonant island name."]
    pub src_island: String,
    #[doc = "Destination resonant island name."]
    pub dst_island: String,
    #[doc = "Source island resonant frequency in Hz."]
    pub src_freq_hz: f64,
    #[doc = "Destination island resonant frequency in Hz."]
    pub dst_freq_hz: f64,
    #[doc = "Worst-case frequency drift between independent tanks in ppm."]
    pub max_freq_drift_ppm: f64,
    #[doc = "Elastic FIFO depth in words."]
    pub fifo_depth: usize,
    #[doc = "Number of Gray-code pointer synchronizer stages (`>= 2`)."]
    pub sync_stages: usize,
    #[doc = "Inter-island routed wire flight time in seconds."]
    pub link_delay_s: f64,
    #[doc = "Maximum continuous transfer burst length in words."]
    pub burst_words: usize,
}

#[doc = "Complete extracted physical RC and boundary timing network ingested by A-STA."]
#[derive(Clone, Debug, PartialEq)]
pub struct ExtractedRcNetwork {
    #[doc = "Mandatory per-wire extracted RC keyed by `R4lalWire::id` (missing wires fail closed)."]
    pub net_rc: BTreeMap<usize, NetRc>,
    #[doc = "Per-phase H-tree clock RC for `phi0..phi3`."]
    pub clock_phases: [ClockPhaseRc; 4],
    #[doc = "Optional per-phase MIM trim bank available for static balance compensation."]
    pub mim_trim: Option<MimTrimBankSpec>,
    #[doc = "GALS inter-island CDC boundary links."]
    pub gals_links: Vec<GalsCdcLink>,
    #[doc = "Optional Engine 2 3D EM/thermal resonator entry (`recant.em3d_resonator.v1`)."]
    pub resonator: Option<Em3dResonatorEntry>,
    #[doc = "Parallel PE array copies sharing the island clock tree and tank (`>= 1`)."]
    pub array_copies: usize,
}

#[doc = "Fail-closed signoff constraints and electrical operating conditions for A-STA."]
#[derive(Clone, Debug, PartialEq)]
pub struct AstaConfig {
    #[doc = "4-phase power-clock waveform (`Trapezoid` or `Sine`; must match `AdiabaticCharLib::waveform`)."]
    pub waveform: ClockWaveform,
    #[doc = "Nominal supply voltage Vdd in volts."]
    pub vdd_v: f64,
    #[doc = "Resonant operating frequency in Hz."]
    pub freq_hz: f64,
    #[doc = "Adiabatic ramp duration T_ramp in seconds (`T / 4` nominal)."]
    pub t_ramp_s: f64,
    #[doc = "Flat-top hold duration T_hold in seconds (`T / 4` nominal)."]
    pub t_hold_s: f64,
    #[doc = "Charge-recovery ramp duration T_recover in seconds (`T / 4` nominal)."]
    pub t_recover_s: f64,
    #[doc = "TT corner junction temperature in degrees Celsius."]
    pub temp_tt_c: f64,
    #[doc = "SS corner junction temperature in degrees Celsius."]
    pub temp_ss_c: f64,
    #[doc = "FF corner junction temperature in degrees Celsius."]
    pub temp_ff_c: f64,
    #[doc = "Resonant tank quality factor Q (used when no Engine 2 resonator is attached)."]
    pub tank_q: f64,
    #[doc = "Fractional active sustainer and timing-loop overhead on top of passive LC tank loss."]
    pub sustainer_overhead_frac: f64,
    #[doc = "Maximum permitted loaded LC resonance detuning `|f_res - f_clk| / f_clk`."]
    pub max_resonance_detune_frac: f64,
    #[doc = "Maximum permitted post-trim per-phase capacitive imbalance `DeltaC / C`."]
    pub tank_lock_margin_frac: f64,
    #[doc = "Maximum permitted adiabatic ramp ratio `(R_on + R_wire) * C_node / T_ramp`."]
    pub max_rc_to_tramp_ratio: f64,
    #[doc = "Minimum required hold timing slack in seconds."]
    pub min_hold_margin_s: f64,
    #[doc = "Minimum required charge-recovery timing slack in seconds."]
    pub min_recovery_margin_s: f64,
    #[doc = "Maximum allowed clock phase skew as a fraction of `T_ramp`."]
    pub max_phase_skew_frac: f64,
    #[doc = "Maximum allowed anti-phase crosstalk ratio `C_anti / C_total`."]
    pub max_crosstalk_ratio: f64,
    #[doc = "Matched cliff static CMOS reference energy per useful logical gate op in joules."]
    pub cmos_ref_energy_j_per_op: f64,
    #[doc = "Minimum fractional margin above break-even `Q` (`effective_q >= Q_min * (1 + margin)`)."]
    pub min_q_breakeven_margin: f64,
}

impl AstaConfig {
    #[doc = "Default signoff configuration matched to `node` nominal operating points."]
    pub fn for_node(node: TechNode) -> Self {
        let freq_hz = node.nominal_freq_hz();
        let period = 1.0 / freq_hz;
        let q = period * 0.25;
        let (tank_q, cmos_ref) = match node {
            TechNode::Gf180Mcu5Lm9k => (150.0, 220.0e-15),
            TechNode::Gf22Fdx => (80.0, 18.0e-15),
            TechNode::Asap7 => (60.0, 4.5e-15),
        };
        Self {
            waveform: ClockWaveform::Trapezoid,
            vdd_v: node.nominal_vdd_v(),
            freq_hz,
            t_ramp_s: q,
            t_hold_s: q,
            t_recover_s: q,
            temp_tt_c: 27.0,
            temp_ss_c: -40.0,
            temp_ff_c: 125.0,
            tank_q,
            sustainer_overhead_frac: 0.15,
            max_resonance_detune_frac: 0.05,
            tank_lock_margin_frac: 0.05,
            max_rc_to_tramp_ratio: 0.12,
            min_hold_margin_s: 0.05 * q,
            min_recovery_margin_s: 0.05 * q,
            max_phase_skew_frac: 0.05,
            max_crosstalk_ratio: 0.10,
            cmos_ref_energy_j_per_op: cmos_ref,
            min_q_breakeven_margin: 0.10,
        }
    }

    #[doc = "Default 4-phase pure-sine signoff configuration (`t_ramp_s = 0.5 / f_clk`)."]
    pub fn for_node_sine(node: TechNode) -> Self {
        let mut cfg = Self::for_node(node);
        let period = 1.0 / cfg.freq_hz;
        cfg.waveform = ClockWaveform::Sine;
        cfg.t_ramp_s = 0.5 * period;
        cfg.t_hold_s = 0.25 * period;
        cfg.t_recover_s = 0.5 * period;
        cfg
    }

    #[doc = "Validate all signoff bounds against `node`, failing closed on invalid physics."]
    pub fn validate(&self, node: TechNode) -> Result<(), String> {
        node.validate_vdd(self.vdd_v)?;
        let pos = [
            ("freq_hz", self.freq_hz),
            ("t_ramp_s", self.t_ramp_s),
            ("t_hold_s", self.t_hold_s),
            ("t_recover_s", self.t_recover_s),
            ("tank_q", self.tank_q),
            ("max_resonance_detune_frac", self.max_resonance_detune_frac),
            ("tank_lock_margin_frac", self.tank_lock_margin_frac),
            ("max_rc_to_tramp_ratio", self.max_rc_to_tramp_ratio),
            ("max_phase_skew_frac", self.max_phase_skew_frac),
            ("max_crosstalk_ratio", self.max_crosstalk_ratio),
            ("cmos_ref_energy_j_per_op", self.cmos_ref_energy_j_per_op),
        ];
        for (k, v) in pos {
            if !v.is_finite() || v <= 0.0 {
                return Err(format!("invalid A-STA config {k}={v}"));
            }
        }
        if self.tank_q > MAX_RESONATOR_Q {
            return Err(format!(
                "A-STA config tank_q {:.1} exceeds physical ceiling {MAX_RESONATOR_Q}",
                self.tank_q
            ));
        }
        self.waveform.validate_ramp(self.freq_hz, self.t_ramp_s)?;
        let period = 1.0 / self.freq_hz;
        match self.waveform {
            ClockWaveform::Trapezoid => {
                if self.t_ramp_s + self.t_hold_s + self.t_recover_s > period * 1.000_001 {
                    return Err("t_ramp_s + t_hold_s + t_recover_s exceeds 1 / freq_hz".into());
                }
            }
            ClockWaveform::Sine => {
                self.waveform
                    .validate_ramp(self.freq_hz, self.t_recover_s)?;
                if self.t_hold_s > 0.30 * period {
                    return Err("sine t_hold_s exceeds 0.30 / freq_hz overlap window".into());
                }
            }
        }
        for (k, t) in [
            ("temp_tt_c", self.temp_tt_c),
            ("temp_ss_c", self.temp_ss_c),
            ("temp_ff_c", self.temp_ff_c),
        ] {
            if !t.is_finite() || !(-55.0..=175.0).contains(&t) {
                return Err(format!("invalid A-STA temperature {k}={t}"));
            }
        }
        if !self.sustainer_overhead_frac.is_finite()
            || self.sustainer_overhead_frac < 0.0
            || !self.min_hold_margin_s.is_finite()
            || !self.min_recovery_margin_s.is_finite()
            || !self.min_q_breakeven_margin.is_finite()
            || self.min_q_breakeven_margin < 0.0
        {
            return Err("invalid A-STA margin or overhead parameter".into());
        }
        Ok(())
    }
}

#[doc = "Single A-STA signoff violation category."]
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum AstaCheckKind {
    #[doc = "Per-phase capacitive balance `DeltaC / C` exceeded Q-coupled tank lock margin."]
    CapacitiveBalance,
    #[doc = "Adiabatic ramp completion `tau_node / T_ramp` exceeded budget."]
    RampCompletion,
    #[doc = "Hold timing slack fell below minimum margin."]
    HoldTiming,
    #[doc = "Charge-recovery timing slack fell below minimum margin."]
    RecoveryTiming,
    #[doc = "Clock phase skew exceeded budget."]
    PhaseSkew,
    #[doc = "Anti-phase crosstalk `C_anti / C_total` exceeded budget."]
    Crosstalk,
    #[doc = "Resonant tank Q, SRF guard, exact-PDE gate, or LC resonance detuning failed."]
    ResonantQBreakeven,
    #[doc = "GALS inter-island CDC timing or FIFO elasticity margin failed."]
    GalsCdc,
}

#[doc = "One typed A-STA signoff violation."]
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct AstaViolation {
    #[doc = "Failing check category."]
    pub kind: AstaCheckKind,
    #[doc = "Diagnostic detail."]
    pub detail: String,
}

#[doc = "Per-phase capacitive balance summary across all four phases and data patterns."]
#[derive(Clone, Debug, PartialEq)]
pub struct PhaseBalanceMetrics {
    #[doc = "Nominal total capacitance per phase before MIM trim, farads."]
    pub nominal_cap_f: [f64; 4],
    #[doc = "Raw pre-trim worst-case `DeltaC / C` across phases and data patterns."]
    pub raw_delta_c_over_c: f64,
    #[doc = "Data-pattern capacitance modulation fraction across 0/1/checkerboard patterns."]
    pub data_modulation_frac: f64,
    #[doc = "Synthesized per-phase MIM trim digital codes `[phi0..phi3]`."]
    pub trim_codes: [u32; 4],
    #[doc = "Post-trim total capacitance per phase, farads."]
    pub trimmed_cap_f: [f64; 4],
    #[doc = "Post-trim worst-case `DeltaC / C` across phases and data patterns."]
    pub post_trim_delta_c_over_c: f64,
    #[doc = "Effective Q-coupled lock limit `min(tank_lock_margin_frac, 2 / effective_q)`."]
    pub q_coupled_lock_margin_frac: f64,
}

#[doc = "Timing and dissipation summary for one PVT corner (`TT`, `SS`, or `FF`)."]
#[derive(Clone, Debug, PartialEq)]
pub struct CornerTimingMetrics {
    #[doc = "Evaluated process corner."]
    pub corner: ProcessCorner,
    #[doc = "Junction temperature in degrees Celsius."]
    pub temp_c: f64,
    #[doc = "Worst node RC time constant `tau_node` across all inputs and cell outputs in seconds."]
    pub worst_tau_node_s: f64,
    #[doc = "Worst adiabatic completion ratio `tau_node / T_ramp`."]
    pub worst_rc_to_tramp: f64,
    #[doc = "Worst final ramp tracking voltage error fraction `V_err / Vdd`."]
    pub worst_voltage_err_frac: f64,
    #[doc = "Worst hold timing slack in seconds."]
    pub worst_hold_slack_s: f64,
    #[doc = "Worst charge-recovery timing slack in seconds."]
    pub worst_recovery_slack_s: f64,
    #[doc = "Wire ID owning the worst-case RC node."]
    pub critical_wire_id: usize,
    #[doc = "Total dynamic adiabatic + non-adiabatic + wire energy per cycle in joules."]
    pub dynamic_energy_j_per_cycle: f64,
    #[doc = "Total static leakage energy over `1 / f_clk` in joules."]
    pub leakage_energy_j_per_cycle: f64,
}

#[doc = "Resonant tank quality factor Q break-even and LC resonance summary."]
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ResonantQMetrics {
    #[doc = "Total 4-phase switched capacitance driven by the tank in farads."]
    pub total_tank_cap_f: f64,
    #[doc = "Dynamic logic + worst-corner leakage energy per useful op in joules."]
    pub logic_energy_j_per_op: f64,
    #[doc = "Worst-corner (`FF`) static leakage energy per useful op in joules."]
    pub worst_corner_leakage_j_per_op: f64,
    #[doc = "Passive LC tank loss per useful op in joules."]
    pub tank_loss_j_per_op: f64,
    #[doc = "Active sustainer and timing-loop overhead energy per useful op in joules."]
    pub sustainer_overhead_j_per_op: f64,
    #[doc = "Total R4LAL-2W system energy per useful op in joules."]
    pub total_energy_j_per_op: f64,
    #[doc = "Minimum tank quality factor `Q_min` required to break even against CMOS."]
    pub q_breakeven: f64,
    #[doc = "Achieved CMOS-over-R4LAL energy advantage factor (`> 1.0` beats CMOS)."]
    pub cmos_advantage_x: f64,
    #[doc = "Loaded per-phase LC resonant frequencies `[phi0..phi3]` in Hz when resonator is attached."]
    pub loaded_resonance_hz: Option<[f64; 4]>,
}

#[doc = "Signoff metrics for one GALS island CDC FIFO boundary link."]
#[derive(Clone, Debug, PartialEq)]
pub struct GalsCdcMetrics {
    #[doc = "Link name."]
    pub name: String,
    #[doc = "First-stage capture settling slack in seconds."]
    pub sync_slack_s: f64,
    #[doc = "Minimum FIFO depth needed for nominal rate mismatch, drift, and pointer sync latency."]
    pub required_fifo_depth: usize,
    #[doc = "Configured FIFO depth."]
    pub configured_fifo_depth: usize,
    #[doc = "True when both synchronizer timing and FIFO depth checks pass."]
    pub passed: bool,
}

#[doc = "Complete Adiabatic Static Timing, Capacitance-Balance & Phase-Lock Signoff report."]
#[derive(Clone, Debug, PartialEq)]
pub struct AstaReport {
    #[doc = "Design or kernel name."]
    pub name: String,
    #[doc = "Semiconductor technology node."]
    pub node: TechNode,
    #[doc = "Characterization provenance tag."]
    pub provenance: String,
    #[doc = "Per-phase capacitive balance and MIM trim compensation results."]
    pub balance: PhaseBalanceMetrics,
    #[doc = "Per-corner timing and dissipation metrics (`TT`, `SS`, `FF`)."]
    pub corners: Vec<CornerTimingMetrics>,
    #[doc = "Maximum inter-phase clock skew in seconds."]
    pub phase_skew_s: f64,
    #[doc = "Worst anti-phase crosstalk ratio `C_anti / C_total` across clock and signal nets."]
    pub worst_crosstalk_ratio: f64,
    #[doc = "Resonant tank Q break-even and LC resonance analysis."]
    pub resonant_q: ResonantQMetrics,
    #[doc = "GALS inter-island CDC boundary timing checks."]
    pub gals_cdc: Vec<GalsCdcMetrics>,
    #[doc = "All signoff violations (empty when `passed` is true)."]
    pub violations: Vec<AstaViolation>,
    #[doc = "Fail-closed overall signoff status."]
    pub passed: bool,
    #[doc = "Optional arithmetic contract tag (`exact_no_overflow` or `modular_wrap`)."]
    pub arithmetic: Option<String>,
}
