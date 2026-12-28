#![doc = "Validated GF180MCU R4LAL-Q2 and matched CMOS control specifications."]

use super::identity::expected_check_count;
use super::pdk::DeviceSyntax;
use super::tank::{PhaseTank, TankSpec, synthesize_tanks};
use super::{Gf180Error, MAX_CYCLES, MAX_IDEAL_CYCLES, MAX_RINGS, MAX_TRAN_SAMPLES};

#[doc = "GF180MCU process corners available in sm141064.ngspice."]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Corner {
    #[doc = "Nominal typical silicon."]
    Typical,
    #[doc = "Slow NMOS and slow PMOS."]
    Ss,
    #[doc = "Fast NMOS and fast PMOS."]
    Ff,
    #[doc = "Slow NMOS and fast PMOS."]
    Sf,
    #[doc = "Fast NMOS and slow PMOS."]
    Fs,
}

impl Corner {
    #[doc = "All five process corners."]
    pub const ALL: [Self; 5] = [Self::Typical, Self::Ss, Self::Ff, Self::Sf, Self::Fs];

    #[doc = "Exact library section token used in .lib sm141064.ngspice."]
    pub fn lib_name(self) -> &'static str {
        match self {
            Self::Typical => "typical",
            Self::Ss => "ss",
            Self::Ff => "ff",
            Self::Sf => "sf",
            Self::Fs => "fs",
        }
    }
}

#[doc = "Four-phase quad-rail static reversible ring topology."]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum R4lalTopology {
    #[doc = "One Fredkin stage (Stage 1) and three pipeline buffer stages (432 FETs, 56 nodes, 1 op/cycle)."]
    SingleFredkin,
    #[doc = "Two non-commuting Fredkin stages (Stages 1 and 3) with zero idle buffer stages (544 FETs, 64 nodes, 2 ops/cycle)."]
    DualFredkin,
}

impl R4lalTopology {
    #[doc = "Stable identifier used in deck titles and JSON reports."]
    pub fn id(self) -> &'static str {
        match self {
            Self::SingleFredkin => "r4lal_q1",
            Self::DualFredkin => "r4lal_q2",
        }
    }

    #[doc = "Nominal reversible Fredkin evaluations completed per ring per clock cycle."]
    pub fn ops_per_cycle(self) -> usize {
        match self {
            Self::SingleFredkin => 1,
            Self::DualFredkin => 2,
        }
    }

    #[doc = "Transistor count per ring including reset launch transmission gates."]
    pub fn fets_per_ring(self) -> usize {
        match self {
            Self::SingleFredkin => 432,
            Self::DualFredkin => 544,
        }
    }

    #[doc = "Internal signal node count per ring."]
    pub fn nodes_per_ring(self) -> usize {
        match self {
            Self::SingleFredkin => 56,
            Self::DualFredkin => 64,
        }
    }

    #[doc = "Number of complementary signal pairs in a given stage 0..4."]
    pub fn stage_pair_count(self, stage: usize) -> usize {
        match (stage, self) {
            (1, _) | (3, Self::DualFredkin) => 10,
            (0..=3, _) => 6,
            _ => 0,
        }
    }

    #[doc = "Calibrated 1x fundamental and third-harmonic phase capacitances in farads at 5 fF wire_cap_ff; other wire loads act as intentional capacitive detuning."]
    pub fn calibrated_phase_caps_f(self) -> ([f64; 4], [f64; 4]) {
        match self {
            Self::SingleFredkin => (
                [170.7e-15, 137.9e-15, 170.7e-15, 137.9e-15],
                [192.4e-15, 159.5e-15, 192.2e-15, 159.4e-15],
            ),
            Self::DualFredkin => (
                [203.54e-15, 137.89e-15, 203.54e-15, 137.89e-15],
                [225.02e-15, 159.36e-15, 225.02e-15, 159.36e-15],
            ),
        }
    }
}

#[doc = "Power-clock drive architecture for an R4LAL simulation."]
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum DriveKind {
    #[doc = "Ideal two-harmonic flat-top (w + 3w) PWL sources for 1x characterization, reversal, PVT, pause, and Monte Carlo checks."]
    IdealFlatTop {
        #[doc = "Optional paired phase-spacing skew as a fraction of one quarter-period tick in [-0.15, 0.15]."]
        paired_skew_frac: f64,
        #[doc = "Optional cycle boundary at which clock time physically reverses."]
        reverse_at_cycle: Option<usize>,
        #[doc = "Optional 50 us clock-pause current injection in nA applied to all nodes."]
        pause_injection_na: Option<f64>,
    },
    #[doc = "Single-battery zero-.ic coupled Series-Foster LC tank with split capacitor-resistor star divider and real GF180MCU sustainer MOSFETs."]
    SingleBatterySplitDivider(TankSpec),
}

#[doc = "Complete validated configuration for one GF180MCU R4LAL simulation case."]
#[derive(Clone, Debug, PartialEq)]
pub struct R4lalSpec {
    #[doc = "Unique deterministic case identifier."]
    pub name: String,
    #[doc = "Ring topology (1-Fredkin or 2-Fredkin full utilization)."]
    pub topology: R4lalTopology,
    #[doc = "Supply voltage in volts (1.9 V recommended experimental point)."]
    pub vdd_v: f64,
    #[doc = "Operating clock frequency in Hz."]
    pub freq_hz: f64,
    #[doc = "Process corner."]
    pub corner: Corner,
    #[doc = "Junction temperature in degrees Celsius."]
    pub temp_c: f64,
    #[doc = "Parallel ring count M."]
    pub rings: usize,
    #[doc = "Initial 3-bit input word in 0..=7."]
    pub init_word: u8,
    #[doc = "Wire capacitance attached to every signal node in fF."]
    pub wire_cap_ff: f64,
    #[doc = "Total simulated clock cycles."]
    pub total_cycles: usize,
    #[doc = "Start cycle of steady measurement window."]
    pub measure_start_cycle: usize,
    #[doc = "End cycle (exclusive) of steady measurement window."]
    pub measure_end_cycle: usize,
    #[doc = "Optional per-transistor Monte Carlo seed in 1..=i32::MAX (forces unit multiplicity and X... subckt syntax)."]
    pub mc_seed: Option<u32>,
    #[doc = "Clock drive mode."]
    pub drive: DriveKind,
}

impl R4lalSpec {
    #[doc = "Recommended experimental 1.9 V Q=80 single-battery split-divider zero-.ic R4LAL-Q2 configuration."]
    pub fn nominal_1p9v_q80() -> Self {
        Self {
            name: "r4lal_q2_1p9v_q80".into(),
            topology: R4lalTopology::DualFredkin,
            vdd_v: 1.9,
            freq_hz: 1.0e6,
            corner: Corner::Typical,
            temp_c: 27.0,
            rings: 128,
            init_word: 5,
            wire_cap_ff: 5.0,
            total_cycles: 42,
            measure_start_cycle: 30,
            measure_end_cycle: 40,
            mc_seed: None,
            drive: DriveKind::SingleBatterySplitDivider(TankSpec::nominal_q80()),
        }
    }

    #[doc = "Baseline 1.8 V Q=80 single-battery split-divider R4LAL-Q2 configuration."]
    pub fn nominal_1p8v_q80() -> Self {
        Self {
            name: "r4lal_q2_1p8v_q80".into(),
            vdd_v: 1.8,
            ..Self::nominal_1p9v_q80()
        }
    }

    #[doc = "Fast 1x ideal two-harmonic flat-top characterization preset for corners, reversal, retention, and MC."]
    pub fn ideal_1x(name: &str, vdd_v: f64, corner: Corner, temp_c: f64, init_word: u8) -> Self {
        Self {
            name: name.into(),
            topology: R4lalTopology::DualFredkin,
            vdd_v,
            freq_hz: 1.0e6,
            corner,
            temp_c,
            rings: 1,
            init_word,
            wire_cap_ff: 5.0,
            total_cycles: 6,
            measure_start_cycle: 2,
            measure_end_cycle: 5,
            mc_seed: None,
            drive: DriveKind::IdealFlatTop {
                paired_skew_frac: 0.0,
                reverse_at_cycle: None,
                pause_injection_na: None,
            },
        }
    }

    #[doc = "Effective MOSFET instantiation syntax enforced against the GF180MCU subckt m=1 bug."]
    pub fn device_syntax(&self) -> Result<DeviceSyntax, Gf180Error> {
        DeviceSyntax::select(self.rings, self.mc_seed.is_some())
    }

    #[doc = "Synthesize the four per-phase Series-Foster passive tanks for this spec."]
    pub fn synthesize_tanks(&self, tank: TankSpec) -> Result<[PhaseTank; 4], Gf180Error> {
        synthesize_tanks(self, tank)
    }

    pub(super) fn has_pause(&self) -> bool {
        matches!(
            self.drive,
            DriveKind::IdealFlatTop {
                pause_injection_na: Some(_),
                ..
            }
        )
    }

    pub(super) fn tran_steps_s(&self) -> (f64, f64) {
        let period = 1.0 / self.freq_hz;
        match self.drive {
            DriveKind::IdealFlatTop {
                pause_injection_na: Some(_),
                ..
            } => (10.0e-9, 50.0e-9),
            DriveKind::IdealFlatTop { .. } => {
                let s = (period / 250.0).clamp(1.0e-9, 5.0e-9);
                (s, s)
            }
            DriveKind::SingleBatterySplitDivider(tank) => {
                let s = (period / 250.0)
                    .min(0.5 * tank.pulse_width_s)
                    .clamp(1.0e-9, 25.0e-9);
                (s, s)
            }
        }
    }

    pub(super) fn expected_stop_s(&self) -> f64 {
        let period = 1.0 / self.freq_hz;
        (self.total_cycles as f64) * period + if self.has_pause() { 50.0e-6 } else { 0.0 }
    }

    pub(super) fn measurement_window_s(&self) -> (f64, f64) {
        let period = 1.0 / self.freq_hz;
        let shift = if self.has_pause() { 50.0e-6 } else { 0.0 };
        (
            (self.measure_start_cycle as f64) * period + shift,
            (self.measure_end_cycle as f64) * period + shift,
        )
    }

    pub(super) fn check_cycles(&self) -> Vec<usize> {
        let mut out = vec![self.measure_start_cycle];
        if self.measure_start_cycle + 1 < self.measure_end_cycle {
            out.push(self.measure_start_cycle + 1);
        }
        if self.measure_end_cycle > 0 && self.measure_end_cycle - 1 > *out.last().unwrap_or(&0) {
            out.push(self.measure_end_cycle - 1);
        }
        out
    }

    #[doc = "Validate all electrical, topological, scheduling, and sample-budget bounds, failing closed."]
    pub fn validate(&self) -> Result<(), Gf180Error> {
        if self.name.is_empty()
            || self.name.len() > 64
            || !self
                .name
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || b == b'_' || b == b'-')
        {
            return Err(Gf180Error::InvalidParameter("name"));
        }
        if !self.vdd_v.is_finite() || !(1.5..=3.3).contains(&self.vdd_v) {
            return Err(Gf180Error::InvalidParameter("vdd_v"));
        }
        let freq_range = match self.drive {
            DriveKind::SingleBatterySplitDivider(_) => 250.0e3..=3.5e6,
            DriveKind::IdealFlatTop { .. } => 100.0e3..=5.0e6,
        };
        if !self.freq_hz.is_finite() || !freq_range.contains(&self.freq_hz) {
            return Err(Gf180Error::InvalidParameter("freq_hz"));
        }
        if !self.temp_c.is_finite() || !(-55.0..=150.0).contains(&self.temp_c) {
            return Err(Gf180Error::InvalidParameter("temp_c"));
        }
        if !(1..=MAX_RINGS).contains(&self.rings) {
            return Err(Gf180Error::InvalidParameter("rings"));
        }
        if self.init_word > 7 {
            return Err(Gf180Error::InvalidParameter("init_word"));
        }
        if !self.wire_cap_ff.is_finite() || !(0.5..=20.0).contains(&self.wire_cap_ff) {
            return Err(Gf180Error::InvalidParameter("wire_cap_ff"));
        }
        if let Some(seed) = self.mc_seed
            && (seed == 0 || seed > i32::MAX as u32)
        {
            return Err(Gf180Error::InvalidParameter("mc_seed"));
        }
        let max_cycles = match self.drive {
            DriveKind::IdealFlatTop { .. } => MAX_IDEAL_CYCLES,
            DriveKind::SingleBatterySplitDivider(_) => MAX_CYCLES,
        };
        if !(4..=max_cycles).contains(&self.total_cycles) {
            return Err(Gf180Error::InvalidParameter("total_cycles"));
        }
        if self.measure_start_cycle < 1
            || self.measure_end_cycle <= self.measure_start_cycle
            || self.measure_end_cycle >= self.total_cycles
        {
            return Err(Gf180Error::InvalidParameter("measurement window"));
        }
        let _ = self.device_syntax()?;
        match self.drive {
            DriveKind::IdealFlatTop {
                paired_skew_frac,
                reverse_at_cycle,
                pause_injection_na,
            } => {
                if !paired_skew_frac.is_finite() || paired_skew_frac.abs() > 0.15 {
                    return Err(Gf180Error::InvalidParameter("paired_skew_frac"));
                }
                if let Some(inj) = pause_injection_na {
                    if !inj.is_finite() || inj.abs() > 500.0 {
                        return Err(Gf180Error::InvalidParameter("pause_injection_na"));
                    }
                    if reverse_at_cycle.is_some() {
                        return Err(Gf180Error::InvalidParameter("reverse_at_cycle"));
                    }
                    if self.measure_start_cycle < 3 {
                        return Err(Gf180Error::InvalidParameter("pause measurement window"));
                    }
                }
                if let Some(rev) = reverse_at_cycle
                    && (rev <= self.measure_end_cycle || self.total_cycles < rev.saturating_add(2))
                {
                    return Err(Gf180Error::InvalidParameter("reverse_at_cycle"));
                }
            }
            DriveKind::SingleBatterySplitDivider(tank) => {
                tank.validate(self.freq_hz)?;
                if self.rings < 16 {
                    return Err(Gf180Error::InvalidParameter(
                        "coupled tank requires rings >= 16",
                    ));
                }
                if self.measure_start_cycle < 2 {
                    return Err(Gf180Error::InvalidParameter(
                        "tank measurement start requires cycle >= 2",
                    ));
                }
            }
        }
        let (step, max_step) = self.tran_steps_s();
        let est_samples = (self.expected_stop_s() / max_step.min(step)).ceil();
        if !est_samples.is_finite() || est_samples > MAX_TRAN_SAMPLES as f64 {
            return Err(Gf180Error::InvalidParameter("transient sample budget"));
        }
        if expected_check_count(self) == 0 {
            return Err(Gf180Error::InvalidParameter("empty check schedule"));
        }
        Ok(())
    }
}

#[doc = "Matched two-Fredkin pipelined GF180MCU static CMOS reference specification."]
#[derive(Clone, Debug, PartialEq)]
pub struct CmosControlSpec {
    #[doc = "Unique case identifier."]
    pub name: String,
    #[doc = "Supply voltage in volts (1.2 V, 1.8 V, 1.9 V, or 2.5 V)."]
    pub vdd_v: f64,
    #[doc = "Clock frequency in Hz."]
    pub freq_hz: f64,
    #[doc = "Process corner."]
    pub corner: Corner,
    #[doc = "Junction temperature in degrees Celsius."]
    pub temp_c: f64,
    #[doc = "Wire capacitance per internal/output net in fF (5 fF nominal)."]
    pub wire_cap_ff: f64,
}

impl CmosControlSpec {
    #[doc = "Nominal matched two-Fredkin pipelined CMOS control at the requested supply voltage."]
    pub fn nominal(name: &str, vdd_v: f64) -> Self {
        Self {
            name: name.into(),
            vdd_v,
            freq_hz: 1.0e6,
            corner: Corner::Typical,
            temp_c: 27.0,
            wire_cap_ff: 5.0,
        }
    }

    pub(super) fn tran_step_s(&self) -> f64 {
        (2.0e-9 / (self.freq_hz / 1.0e6)).clamp(0.5e-9, 10.0e-9)
    }

    #[doc = "Validate CMOS reference parameters."]
    pub fn validate(&self) -> Result<(), Gf180Error> {
        if self.name.is_empty()
            || self.name.len() > 64
            || !self
                .name
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || b == b'_' || b == b'-')
        {
            return Err(Gf180Error::InvalidParameter("cmos name"));
        }
        if !self.vdd_v.is_finite() || !(1.0..=3.3).contains(&self.vdd_v) {
            return Err(Gf180Error::InvalidParameter("cmos vdd_v"));
        }
        if !self.freq_hz.is_finite() || !(100.0e3..=5.0e6).contains(&self.freq_hz) {
            return Err(Gf180Error::InvalidParameter("cmos freq_hz"));
        }
        if !self.temp_c.is_finite() || !(-55.0..=150.0).contains(&self.temp_c) {
            return Err(Gf180Error::InvalidParameter("cmos temp_c"));
        }
        if !self.wire_cap_ff.is_finite() || !(0.5..=20.0).contains(&self.wire_cap_ff) {
            return Err(Gf180Error::InvalidParameter("cmos wire_cap_ff"));
        }
        Ok(())
    }
}
