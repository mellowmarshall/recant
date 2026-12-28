#![doc = "Validated specifications and canonical dual-node presets for the R4LAL-v2 signoff harness."]

use crate::gf180_r4lal::sha256_hex;

use super::{MAX_COPIES, MAX_CYCLES, MAX_STEPS_PER_CYCLE, MAX_TRAN_SAMPLES, R4lalV2Error};

pub(super) fn norm_bits(v: f64) -> u64 {
    if v == 0.0 {
        0.0_f64.to_bits()
    } else {
        v.to_bits()
    }
}

#[doc = "Target semiconductor process node."]
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum ProcessNode {
    #[doc = "GlobalFoundries GF180MCU 180 nm 3.3 V BSIM4 PDK."]
    Gf180mcu,
    #[doc = "ASAP7 7 nm FinFET BSIM-CMG OSDI predictive PDK."]
    Asap7,
}

impl ProcessNode {
    #[doc = "Stable short slug for reports and run IDs."]
    pub const fn slug(self) -> &'static str {
        match self {
            Self::Gf180mcu => "gf180",
            Self::Asap7 => "asap7",
        }
    }

    #[doc = "Default operating supply voltage in volts for R4LAL-v2."]
    pub const fn default_vdd_v(self) -> f64 {
        match self {
            Self::Gf180mcu => 1.9,
            Self::Asap7 => 0.70,
        }
    }

    #[doc = "Default per-net wiring capacitance in femtofarads."]
    pub const fn default_c_wire_ff(self) -> f64 {
        match self {
            Self::Gf180mcu => 5.0,
            Self::Asap7 => 0.5,
        }
    }
}

#[doc = "Reversible ALU / datapath primitive under test."]
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum AluCell {
    #[doc = "Dual-Fredkin 3-bit reversible ring (2 Fredkin ops per cycle)."]
    Q2Fredkin,
    #[doc = "Native reversible 2-bit dual-CNOT ring (2 XOR2 ops per cycle)."]
    Xor2Cnot,
    #[doc = "2-TG-depth joint-symbol Cuccaro MAJ reversible primitive (`(a, b, c) -> (a^b, a^c, MAJ(a, b, c))`, 1 MAJ step per cycle)."]
    CuccaroMaj,
}

impl AluCell {
    #[doc = "Stable short slug for reports and run IDs."]
    pub const fn slug(self) -> &'static str {
        match self {
            Self::Q2Fredkin => "q2",
            Self::Xor2Cnot => "xor2",
            Self::CuccaroMaj => "maj",
        }
    }

    #[doc = "Useful primitive operations completed per copy per clock cycle."]
    pub const fn ops_per_cycle(self) -> f64 {
        match self {
            Self::Q2Fredkin => 2.0,
            Self::Xor2Cnot => 2.0,
            Self::CuccaroMaj => 1.0,
        }
    }

    #[doc = "Unit label for energy per operation (`op` or `MAJ`)."]
    pub const fn op_unit(self) -> &'static str {
        match self {
            Self::Q2Fredkin | Self::Xor2Cnot => "op",
            Self::CuccaroMaj => "MAJ",
        }
    }

    #[doc = "Total number of dual-rail symbol pairs across all four pipeline stages."]
    pub const fn symbol_count(self) -> usize {
        match self {
            Self::Q2Fredkin => 32,
            Self::Xor2Cnot => 20,
            Self::CuccaroMaj => 34,
        }
    }

    #[doc = "Number of distinct input words (`2^bits`)."]
    pub const fn word_limit(self) -> u8 {
        match self {
            Self::Q2Fredkin | Self::CuccaroMaj => 8,
            Self::Xor2Cnot => 4,
        }
    }

    #[doc = "Non-trivial cycling orbit period in full cycles."]
    pub const fn orbit_period(self) -> usize {
        match self {
            Self::Q2Fredkin | Self::Xor2Cnot => 3,
            Self::CuccaroMaj => 6,
        }
    }

    #[doc = "Canonical non-trivial starting word for the full orbit."]
    pub const fn default_word(self) -> u8 {
        match self {
            Self::Q2Fredkin => 5,
            Self::Xor2Cnot => 2,
            Self::CuccaroMaj => 6,
        }
    }

    #[doc = "Measured nominal (even, odd) single-copy phase capacitances in fF."]
    pub const fn nominal_phase_cap_ff(self, node: ProcessNode) -> (f64, f64) {
        match (node, self) {
            (ProcessNode::Gf180mcu, Self::Q2Fredkin) => (234.0, 161.0),
            (ProcessNode::Gf180mcu, Self::Xor2Cnot) => (140.0, 108.0),
            (ProcessNode::Gf180mcu, Self::CuccaroMaj) => (210.0, 238.0),
            (ProcessNode::Asap7, Self::Q2Fredkin) => (9.9, 7.2),
            (ProcessNode::Asap7, Self::Xor2Cnot) => (6.2, 4.8),
            (ProcessNode::Asap7, Self::CuccaroMaj) => (9.6, 9.6),
        }
    }
}

#[doc = "Process, voltage, and temperature corner."]
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Corner {
    #[doc = "Typical corner (27 C on GF180MCU, 25 C on ASAP7)."]
    Typical,
    #[doc = "Slow-slow cold corner (-40 C)."]
    SlowSlow,
    #[doc = "Fast-fast hot corner (125 C)."]
    FastFast,
}

impl Corner {
    #[doc = "Short slug used in run IDs and reports."]
    pub const fn slug(self) -> &'static str {
        match self {
            Self::Typical => "tt",
            Self::SlowSlow => "ss",
            Self::FastFast => "ff",
        }
    }

    #[doc = "GF180MCU `.lib` corner name."]
    pub const fn gf180_lib(self) -> &'static str {
        match self {
            Self::Typical => "typical",
            Self::SlowSlow => "ss",
            Self::FastFast => "ff",
        }
    }

    #[doc = "ASAP7 `.pm` model file suffix."]
    pub const fn asap7_code(self) -> &'static str {
        match self {
            Self::Typical => "TT",
            Self::SlowSlow => "SS",
            Self::FastFast => "FF",
        }
    }

    #[doc = "Corner simulation temperature in degrees Celsius."]
    pub const fn temp_c(self, node: ProcessNode) -> i32 {
        match (node, self) {
            (ProcessNode::Gf180mcu, Self::Typical) => 27,
            (ProcessNode::Asap7, Self::Typical) => 25,
            (_, Self::SlowSlow) => -40,
            (_, Self::FastFast) => 125,
        }
    }
}

#[doc = "Clocking architecture under test."]
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum ClockArchitecture {
    #[doc = "Ideal four-phase pure sinusoidal sources (zero third-harmonic branch)."]
    IdealPureSine,
    #[doc = "Single-battery, zero-.ic autonomous 4-inductor star tank + 1-bit toggling pilot + RC launch."]
    AutonomousStar {
        #[doc = "Inductor quality factor Q at target frequency."]
        tank_q: f64,
        #[doc = "Self-resonant frequency in Hz (Some(25e6) on GF180MCU; None for lumped GHz spirals)."]
        srf_hz: Option<f64>,
        #[doc = "Number of parallel 1-bit toggling pilot copies."]
        pilot_copies: usize,
        #[doc = "PMOS keeper strength multiplier inside the pilot ring (1..=4)."]
        pilot_pmos_scale: u32,
        #[doc = "Optional opposite-phase cross-coupled assist width/fin count (0 = unassisted free)."]
        assist_units: u32,
        #[doc = "Normalized inductor detuning `[dL0, dL1, dL2, dL3]` in fractional units (e.g., ±0.01)."]
        inductor_mismatch: [f64; 4],
        #[doc = "RC launch `init` release fraction of period T."]
        boot_frac: f64,
        #[doc = "RC launch `ld` release fraction of period T."]
        toff_frac: f64,
    },
}

#[doc = "Validated simulation specification for one R4LAL-v2 run."]
#[derive(Clone, Debug, PartialEq)]
pub struct V2Spec {
    #[doc = "Human-readable preset or case label."]
    pub label: String,
    #[doc = "Semiconductor process node."]
    pub node: ProcessNode,
    #[doc = "Reversible ALU primitive."]
    pub cell: AluCell,
    #[doc = "PVT corner."]
    pub corner: Corner,
    #[doc = "Clocking architecture."]
    pub clock: ClockArchitecture,
    #[doc = "Supply voltage in volts."]
    pub vdd_v: f64,
    #[doc = "Target operating frequency in Hz."]
    pub freq_hz: f64,
    #[doc = "Number of parallel copies sharing the clock."]
    pub copies: usize,
    #[doc = "Starting data word."]
    pub init_word: u8,
    #[doc = "Per-net wire capacitance in fF per copy."]
    pub c_wire_ff: f64,
    #[doc = "Total simulated nominal periods."]
    pub total_cycles: usize,
    #[doc = "Settled measurement start cycle index."]
    pub measure_start_cycle: usize,
    #[doc = "Settled measurement end cycle index (exclusive)."]
    pub measure_end_cycle: usize,
    #[doc = "Maximum fixed solver step divisor (`dt_max = T / steps_per_cycle`)."]
    pub steps_per_cycle: usize,
}

impl V2Spec {
    #[doc = "Validate all electrical, topological, and runtime-budget bounds."]
    pub fn validate(&self) -> Result<(), R4lalV2Error> {
        use R4lalV2Error::InvalidParameter;
        if self.label.is_empty()
            || self.label.len() > 64
            || !self
                .label
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || b == b'_' || b == b'-')
        {
            return Err(InvalidParameter("label"));
        }
        let (v_lo, v_hi) = match self.node {
            ProcessNode::Gf180mcu => (1.5, 3.3),
            ProcessNode::Asap7 => (0.55, 0.90),
        };
        if !self.vdd_v.is_finite() || self.vdd_v < v_lo || self.vdd_v > v_hi {
            return Err(InvalidParameter("vdd_v"));
        }
        let (f_lo, f_hi) = match self.node {
            ProcessNode::Gf180mcu => (1.0e5, 5.0e6),
            ProcessNode::Asap7 => (5.0e7, 2.5e9),
        };
        if !self.freq_hz.is_finite() || self.freq_hz < f_lo || self.freq_hz > f_hi {
            return Err(InvalidParameter("freq_hz"));
        }
        if self.copies == 0 || self.copies > MAX_COPIES {
            return Err(InvalidParameter("copies"));
        }
        if self.init_word >= self.cell.word_limit() {
            return Err(InvalidParameter("init_word"));
        }
        if !self.c_wire_ff.is_finite() || self.c_wire_ff < 0.0 || self.c_wire_ff > 50.0 {
            return Err(InvalidParameter("c_wire_ff"));
        }
        if self.total_cycles < 4 || self.total_cycles > MAX_CYCLES {
            return Err(InvalidParameter("total_cycles"));
        }
        if self.measure_start_cycle < 1
            || self.measure_end_cycle <= self.measure_start_cycle
            || self.measure_end_cycle >= self.total_cycles
        {
            return Err(InvalidParameter("measure_window"));
        }
        if self.steps_per_cycle < 40 || self.steps_per_cycle > MAX_STEPS_PER_CYCLE {
            return Err(InvalidParameter("steps_per_cycle"));
        }
        let est_samples = self
            .total_cycles
            .checked_mul(self.steps_per_cycle)
            .ok_or(InvalidParameter("tran_samples"))?;
        if est_samples > MAX_TRAN_SAMPLES {
            return Err(InvalidParameter("tran_samples"));
        }
        if let ClockArchitecture::AutonomousStar {
            tank_q,
            srf_hz,
            pilot_copies,
            pilot_pmos_scale,
            assist_units,
            inductor_mismatch,
            boot_frac,
            toff_frac,
        } = self.clock
        {
            if !tank_q.is_finite() || tank_q < 10.0 || tank_q > 5_000.0 {
                return Err(InvalidParameter("tank_q"));
            }
            if let Some(srf) = srf_hz
                && (!srf.is_finite() || srf <= self.freq_hz * 2.0 || srf > 1.0e12)
            {
                return Err(InvalidParameter("srf_hz"));
            }
            if pilot_copies > MAX_COPIES {
                return Err(InvalidParameter("pilot_copies"));
            }
            if pilot_pmos_scale == 0 || pilot_pmos_scale > 6 {
                return Err(InvalidParameter("pilot_pmos_scale"));
            }
            if assist_units > 1_000 {
                return Err(InvalidParameter("assist_units"));
            }
            for dm in inductor_mismatch {
                if !dm.is_finite() || dm.abs() > 0.10 {
                    return Err(InvalidParameter("inductor_mismatch"));
                }
            }
            if !boot_frac.is_finite() || boot_frac <= 0.05 || boot_frac >= 0.45 {
                return Err(InvalidParameter("boot_frac"));
            }
            if !toff_frac.is_finite() || toff_frac <= boot_frac || toff_frac >= 0.50 {
                return Err(InvalidParameter("toff_frac"));
            }
        }
        Ok(())
    }

    #[doc = "Stable 16-hex-character SHA-256 fingerprint covering every validated parameter of this specification."]
    pub fn spec_fingerprint(&self) -> String {
        let mut p = format!(
            "v2|{}|{}|{}|{}|{:x}|{:x}|{}|{}|{:x}|{}|{}|{}|{}",
            self.label,
            self.node.slug(),
            self.cell.slug(),
            self.corner.slug(),
            norm_bits(self.vdd_v),
            norm_bits(self.freq_hz),
            self.copies,
            self.init_word,
            norm_bits(self.c_wire_ff),
            self.total_cycles,
            self.measure_start_cycle,
            self.measure_end_cycle,
            self.steps_per_cycle,
        );
        match self.clock {
            ClockArchitecture::IdealPureSine => p.push_str("|ideal"),
            ClockArchitecture::AutonomousStar {
                tank_q,
                srf_hz,
                pilot_copies,
                pilot_pmos_scale,
                assist_units,
                inductor_mismatch: m,
                boot_frac,
                toff_frac,
            } => p.push_str(&format!(
                "|auto|{:x}|{}|{:x}|{}|{}|{}|{:x},{:x},{:x},{:x}|{:x}|{:x}",
                norm_bits(tank_q),
                u8::from(srf_hz.is_some()),
                srf_hz.map_or(0u64, norm_bits),
                pilot_copies,
                pilot_pmos_scale,
                assist_units,
                norm_bits(m[0]),
                norm_bits(m[1]),
                norm_bits(m[2]),
                norm_bits(m[3]),
                norm_bits(boot_frac),
                norm_bits(toff_frac),
            )),
        }
        sha256_hex(p.as_bytes())[..16].to_string()
    }

    #[doc = "Deterministic run identifier encoding all electrical and simulation parameters."]
    pub fn run_id(&self) -> String {
        let mode = match self.clock {
            ClockArchitecture::IdealPureSine => "ideal_sine".to_string(),
            ClockArchitecture::AutonomousStar {
                tank_q,
                pilot_copies,
                assist_units,
                ..
            } => format!("auto_q{tank_q:.0}_p{pilot_copies}_a{assist_units}"),
        };
        format!(
            "r4lal_v2_{}_{}_{}_{}_m{}_w{}_{}_h{}",
            self.node.slug(),
            self.cell.slug(),
            self.corner.slug(),
            self.label,
            self.copies,
            self.init_word,
            mode,
            self.spec_fingerprint()
        )
    }

    #[doc = "Deterministic SPICE title line matched strictly by log verification."]
    pub fn deck_title(&self) -> String {
        format!("recant_r4lal_v2 {}", self.run_id())
    }
}
