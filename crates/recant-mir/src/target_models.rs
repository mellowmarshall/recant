use crate::cost::{Events, WORD_BITS};
use crate::invert::Oriented;
use crate::ir::{BinOp, Dir, Expr, FlagOp, Instr, UpdateOp};
use crate::target::{ParkWeights, TargetArch, TargetCostModel};

#[doc = "Whether an update requires nonlinear or carry-propagating logic beyond GF(2) XOR and shifts."]
pub fn is_nonlinear_update(op: UpdateOp, e: &Expr) -> bool {
    matches!(op, UpdateOp::Add | UpdateOp::Sub)
        || e.any_bin(|b| !matches!(b, BinOp::Xor))
        || e.any_wide(|_| true)
}

#[doc = "Whether an expression contains high-latency integer multiply, divide, remainder, or 64-bit lane operations."]
pub fn is_heavy_cpu_expr(e: &Expr) -> bool {
    e.any_bin(|b| {
        matches!(
            b,
            BinOp::Mul | BinOp::Div | BinOp::Rem | BinOp::SDiv | BinOp::SRem
        )
    }) || e.any_wide(|_| true)
}

fn is_park_flag(op: FlagOp) -> bool {
    matches!(op, FlagOp::Park { .. } | FlagOp::Wake { .. })
}

#[doc = "Exact 32-bit PISA-T / S2LAL event-class cost model preserving baseline pebbling weights."]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct PisaTCostModel {
    #[doc = "Price per reversible data event (update or swap)."]
    pub op: u64,
    #[doc = "Price per irreversibly erased bit (one burn erases 32 bits)."]
    pub bit: u64,
    #[doc = "Price per memory event (EXCH or MXOR)."]
    pub memory: u64,
    #[doc = "Price per control event (call, uncall, or block end)."]
    pub control: u64,
    #[doc = "Idle-register parking weights for combined pebble-and-park runs."]
    pub park: ParkWeights,
}

impl Default for PisaTCostModel {
    fn default() -> Self {
        Self {
            op: 1,
            bit: 1,
            memory: 0,
            control: 0,
            park: ParkWeights::disabled(),
        }
    }
}

impl PisaTCostModel {
    #[doc = "Create a PISA-T cost model with explicit per-event weights."]
    pub const fn new(op: u64, bit: u64, memory: u64, control: u64) -> Self {
        Self {
            op,
            bit,
            memory,
            control,
            park: ParkWeights::disabled(),
        }
    }

    #[doc = "Create a PISA-T model where one 32-bit burn costs exactly `ratio` reversible data ops."]
    pub const fn burn_ratio(ratio: u64) -> Self {
        Self::new(WORD_BITS, ratio, 0, 0)
    }

    #[doc = "Attach explicit idle-register parking weights to this PISA-T model."]
    pub const fn with_park(mut self, park: ParkWeights) -> Self {
        self.park = park;
        self
    }
}

impl TargetCostModel for PisaTCostModel {
    fn arch(&self) -> TargetArch {
        TargetArch::PisaT
    }

    fn events_cost(&self, Events(e): Events) -> u64 {
        self.op
            .saturating_mul(e[0])
            .saturating_add(self.bit.saturating_mul(e[1]))
            .saturating_add(self.memory.saturating_mul(e[4]))
            .saturating_add(self.control.saturating_mul(e[5]))
    }

    fn instr_cost(&self, instr: &Instr) -> u64 {
        self.events_cost(Events::of(Oriented::of(instr, Dir::Forward)))
    }

    fn instr_depth(&self, instr: &Instr) -> u64 {
        match instr {
            Instr::Flag { op, .. } if is_park_flag(*op) => 0,
            _ => 1,
        }
    }

    fn burn_word_cost(&self) -> u64 {
        self.bit.saturating_mul(WORD_BITS)
    }

    fn block_end_cost(&self) -> u64 {
        self.control
    }

    fn block_end_depth(&self) -> u64 {
        1
    }

    fn park_weights(&self) -> ParkWeights {
        self.park
    }

    fn uses_event_callees(&self) -> bool {
        true
    }
}

#[doc = "Adiabatic 2LAL/S2LAL CMOS cost model balancing E_rev ~ (RC/T)*C*V^2 and rail pressure against non-adiabatic burn."]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Adiabatic2LalCostModel {
    #[doc = "Adiabatic reversible update energy E_rev per 32-bit datapath operation."]
    pub rev_op: u64,
    #[doc = "Adiabatic reversible swap energy per 32-bit register exchange."]
    pub swap_op: u64,
    #[doc = "Non-adiabatic discharge plus Landauer dissipation per erased bit."]
    pub bit_burn: u64,
    #[doc = "Adiabatic EXCH-RAM memory slice access energy."]
    pub memory_op: u64,
    #[doc = "Adiabatic control, branch, and call linkage overhead."]
    pub control_op: u64,
    #[doc = "Power-clock rail hold pressure per live register per clocked cycle."]
    pub rail_pressure: u64,
    #[doc = "Adiabatic domain peak park or wake transition energy."]
    pub park_switch: u64,
    #[doc = "Adiabatic domain NullZero parkz or wakez transition energy."]
    pub parkz_switch: u64,
}

impl Default for Adiabatic2LalCostModel {
    fn default() -> Self {
        Self::from_rc_ramp(40, 8)
    }
}

impl Adiabatic2LalCostModel {
    #[doc = "Derive 2LAL weights from ramp dissipation ratio `rc_over_t_milli` (RC/T * 1000) and per-bit non-adiabatic discharge `cv2_per_bit`."]
    pub fn from_rc_ramp(rc_over_t_milli: u64, cv2_per_bit: u64) -> Self {
        let bit_burn = cv2_per_bit.max(1);
        let word_cv2 = bit_burn.saturating_mul(WORD_BITS);
        let scaled = u128::from(word_cv2).saturating_mul(u128::from(rc_over_t_milli)) / 1000;
        let rev_op = u64::try_from(scaled).unwrap_or(u64::MAX).max(1);
        Self {
            rev_op,
            swap_op: rev_op,
            bit_burn,
            memory_op: rev_op.saturating_mul(4),
            control_op: rev_op.saturating_mul(2).saturating_add(5),
            rail_pressure: 1,
            park_switch: 4,
            parkz_switch: 2,
        }
    }
}

impl TargetCostModel for Adiabatic2LalCostModel {
    fn arch(&self) -> TargetArch {
        TargetArch::Adiabatic2Lal
    }

    fn events_cost(&self, Events(e): Events) -> u64 {
        self.rev_op
            .saturating_mul(e[0])
            .saturating_add(self.bit_burn.saturating_mul(e[1]))
            .saturating_add(self.memory_op.saturating_mul(e[4]))
            .saturating_add(self.control_op.saturating_mul(e[5]))
    }

    fn instr_cost(&self, instr: &Instr) -> u64 {
        match instr {
            Instr::Update { .. } => self.rev_op,
            Instr::Swap { .. } => self.swap_op,
            Instr::Mem { .. } => self.memory_op,
            Instr::Call { .. } => self.control_op,
            Instr::Flag {
                op: FlagOp::Burn | FlagOp::Unburn,
                ..
            } => self.burn_word_cost(),
            Instr::Flag { .. } => 0,
        }
    }

    fn instr_depth(&self, instr: &Instr) -> u64 {
        match instr {
            Instr::Flag { op, .. } if is_park_flag(*op) => 0,
            _ => 1,
        }
    }

    fn burn_word_cost(&self) -> u64 {
        self.bit_burn.saturating_mul(WORD_BITS)
    }

    fn hold_per_slot_step(&self) -> u64 {
        self.rail_pressure
    }

    fn block_end_cost(&self) -> u64 {
        self.control_op
    }

    fn block_end_depth(&self) -> u64 {
        1
    }

    fn park_weights(&self) -> ParkWeights {
        ParkWeights {
            idle_step: self.rail_pressure,
            park_cost: self.park_switch,
            wake_cost: self.park_switch,
            parkz_cost: self.parkz_switch,
            wakez_cost: self.parkz_switch,
        }
    }
}

#[doc = "Photonic Clements MZI mesh cost model with cheap passive swaps, optical depth insertion loss, and high O-E-O burn."]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct OpticalMziCostModel {
    #[doc = "Active MZI phase-shifter modulation cost for a linear update."]
    pub active_mzi_op: u64,
    #[doc = "Additional electro-optic modulation cost for nonlinear or carry-propagating updates."]
    pub nonlinear_op_extra: u64,
    #[doc = "Passive waveguide crossing cost for a linear register swap."]
    pub passive_swap: u64,
    #[doc = "O-E-O photodetection absorption and laser re-injection penalty per erased bit."]
    pub oeo_bit_burn: u64,
    #[doc = "Optical-electronic memory boundary conversion cost."]
    pub oeo_memory: u64,
    #[doc = "Reconfigurable photonic mesh switch routing cost for call control."]
    pub mesh_control: u64,
    #[doc = "Insertion-loss pressure per live ancilla waveguide per active optical depth layer."]
    pub waveguide_depth_loss: u64,
    #[doc = "Optical delay-line peak park or wake switch loss."]
    pub shutter_park: u64,
    #[doc = "Optical NullZero shutter parkz or wakez switch loss."]
    pub shutter_parkz: u64,
}

impl Default for OpticalMziCostModel {
    fn default() -> Self {
        Self {
            active_mzi_op: 24,
            nonlinear_op_extra: 24,
            passive_swap: 2,
            oeo_bit_burn: 20,
            oeo_memory: 120,
            mesh_control: 35,
            waveguide_depth_loss: 8,
            shutter_park: 36,
            shutter_parkz: 18,
        }
    }
}

impl TargetCostModel for OpticalMziCostModel {
    fn arch(&self) -> TargetArch {
        TargetArch::OpticalMzi
    }

    fn events_cost(&self, Events(e): Events) -> u64 {
        self.active_mzi_op
            .saturating_mul(e[0])
            .saturating_add(self.oeo_bit_burn.saturating_mul(e[1]))
            .saturating_add(self.oeo_memory.saturating_mul(e[4]))
            .saturating_add(self.mesh_control.saturating_mul(e[5]))
    }

    fn instr_cost(&self, instr: &Instr) -> u64 {
        match instr {
            Instr::Update { op, e, .. } => {
                if is_nonlinear_update(*op, e) {
                    self.active_mzi_op.saturating_add(self.nonlinear_op_extra)
                } else {
                    self.active_mzi_op
                }
            }
            Instr::Swap { .. } => self.passive_swap,
            Instr::Mem { .. } => self.oeo_memory,
            Instr::Call { .. } => self.mesh_control,
            Instr::Flag {
                op: FlagOp::Burn | FlagOp::Unburn,
                ..
            } => self.burn_word_cost(),
            Instr::Flag { .. } => 0,
        }
    }

    fn instr_depth(&self, instr: &Instr) -> u64 {
        match instr {
            Instr::Update { op, e, .. } => {
                if is_nonlinear_update(*op, e) {
                    2
                } else {
                    1
                }
            }
            Instr::Mem { .. } => 1,
            Instr::Swap { .. } | Instr::Call { .. } | Instr::Flag { .. } => 0,
        }
    }

    fn burn_word_cost(&self) -> u64 {
        self.oeo_bit_burn.saturating_mul(WORD_BITS)
    }

    fn burn_depth(&self) -> u64 {
        0
    }

    fn hold_per_slot_step(&self) -> u64 {
        self.waveguide_depth_loss
    }

    fn block_end_cost(&self) -> u64 {
        self.mesh_control
    }

    fn park_weights(&self) -> ParkWeights {
        ParkWeights {
            idle_step: self.waveguide_depth_loss,
            park_cost: self.shutter_park,
            wake_cost: self.shutter_park,
            parkz_cost: self.shutter_parkz,
            wakez_cost: self.shutter_parkz,
        }
    }
}

#[doc = "Irreversible native host CPU (x86-64/ARM64) cost model with cheap register burn and high recomputation latency."]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct NativeHostCostModel {
    #[doc = "Latency cost of a standard scalar ALU update instruction."]
    pub alu_op: u64,
    #[doc = "Extra latency cost for multiply, divide, remainder, or 64-bit lane expressions."]
    pub heavy_alu_extra: u64,
    #[doc = "Latency cost of an irreversible register swap."]
    pub swap_op: u64,
    #[doc = "Cost of zeroing/overwriting one 32-bit register (burn)."]
    pub reg_burn_word: u64,
    #[doc = "Latency cost of a memory load/store exchange."]
    pub memory_op: u64,
    #[doc = "Call/return frame latency overhead."]
    pub call_overhead: u64,
}

impl Default for NativeHostCostModel {
    fn default() -> Self {
        Self {
            alu_op: 10,
            heavy_alu_extra: 10,
            swap_op: 12,
            reg_burn_word: 1,
            memory_op: 30,
            call_overhead: 20,
        }
    }
}

impl TargetCostModel for NativeHostCostModel {
    fn arch(&self) -> TargetArch {
        TargetArch::NativeHost
    }

    fn events_cost(&self, Events(e): Events) -> u64 {
        let burned_words = e[1].div_ceil(WORD_BITS);
        self.alu_op
            .saturating_mul(e[0])
            .saturating_add(self.reg_burn_word.saturating_mul(burned_words))
            .saturating_add(self.memory_op.saturating_mul(e[4]))
            .saturating_add(self.call_overhead.saturating_mul(e[5]))
    }

    fn instr_cost(&self, instr: &Instr) -> u64 {
        match instr {
            Instr::Update { e, .. } => {
                if is_heavy_cpu_expr(e) {
                    self.alu_op.saturating_add(self.heavy_alu_extra)
                } else {
                    self.alu_op
                }
            }
            Instr::Swap { .. } => self.swap_op,
            Instr::Mem { .. } => self.memory_op,
            Instr::Call { .. } => self.call_overhead,
            Instr::Flag {
                op: FlagOp::Burn | FlagOp::Unburn,
                ..
            } => self.reg_burn_word,
            Instr::Flag { .. } => 0,
        }
    }

    fn instr_depth(&self, instr: &Instr) -> u64 {
        match instr {
            Instr::Flag { op, .. } if is_park_flag(*op) => 0,
            _ => 1,
        }
    }

    fn burn_word_cost(&self) -> u64 {
        self.reg_burn_word
    }
}
