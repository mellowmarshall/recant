use std::convert::Infallible;

use crate::debug::{RunReport, Session, Stop};
use crate::debug_cond::Cond;
use crate::family::Family;
use crate::isa::Instr;
use crate::machine::{Dir, Machine, Trap};

#[doc = "Whether `instr` is an irreversible PISA-T horizon (`BURN`, `IN_EXCH` or `OUT_COMMIT`)."]
pub(crate) fn is_horizon(instr: Instr) -> bool {
    matches!(Family::of(instr), Family::Burn | Family::Io)
}

#[doc = "What a continue command runs to, besides the stops every command shares."]
#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum Goal<'a> {
    Any,
    Burn,
    Park,
    Branch,
    Memory,
    Swap,
    Shift,
    Alu,
    Horizon,
    In,
    Out,
    Until(u32),
    Cond(&'a Cond),
}

impl Goal<'_> {
    #[doc = "The goal stop reported when backward execution traps on a matching irreversible horizon."]
    pub(super) fn horizon_stop(self, trap: Trap, instr: Instr, pc: u32) -> Option<Stop> {
        if trap != Trap::THorizon {
            return None;
        }
        match self {
            Self::Burn if matches!(instr, Instr::Burn { .. }) => Some(Stop::Burn(pc)),
            Self::Horizon if is_horizon(instr) => Some(Stop::Horizon(pc)),
            Self::In if matches!(instr, Instr::In { .. }) => Some(Stop::In(pc)),
            Self::Out if matches!(instr, Instr::Out { .. }) => Some(Stop::Out(pc)),
            _ => None,
        }
    }

    #[doc = "The stop this goal reports for a completed step of `instr` fetched at `pc`, if the step reached the goal."]
    pub(super) fn reached(self, instr: Instr, pc: u32, machine: &Machine) -> Option<Stop> {
        let at = machine.pc;
        match (self, instr) {
            (Self::Burn, Instr::Burn { .. }) => Some(Stop::Burn(pc)),
            (
                Self::Park,
                Instr::Park { .. } | Instr::Wake { .. } | Instr::Parkz { .. } | Instr::Wakez { .. },
            ) => Some(Stop::Park(pc)),
            (
                Self::Branch,
                Instr::Bnz { .. }
                | Instr::Cbnz { .. }
                | Instr::Bgtz { .. }
                | Instr::Cbgtz { .. }
                | Instr::Bra { .. }
                | Instr::Cbra { .. }
                | Instr::Swapbr { .. },
            ) => Some(Stop::Branch(pc)),
            (Self::Memory, Instr::Exch { .. } | Instr::Mxor { .. }) => Some(Stop::Memory(pc)),
            (Self::Swap, Instr::Swap { .. } | Instr::Cswap { .. }) => Some(Stop::Swap(pc)),
            (
                Self::Shift,
                Instr::Sllx { .. } | Instr::Srlx { .. } | Instr::Rotl { .. } | Instr::Rotr { .. },
            ) => Some(Stop::Shift(pc)),
            (Self::Alu, instr) if Family::of(instr) == Family::Alu => Some(Stop::Alu(pc)),
            (Self::Horizon, instr) if is_horizon(instr) => Some(Stop::Horizon(pc)),
            (Self::In, Instr::In { .. }) => Some(Stop::In(pc)),
            (Self::Out, Instr::Out { .. }) => Some(Stop::Out(pc)),
            (Self::Until(target), _) if at == target => Some(Stop::Until(target)),
            (Self::Cond(cond), _) if cond.holds(machine) => Some(Stop::UntilCond(cond.to_string())),
            _ => None,
        }
    }
}

impl Session {
    #[doc = "Continue forward until a `BURN` completes. A watchpoint or breakpoint hit by the same step wins, as in `cont`."]
    pub fn run_to_burn(&mut self) -> RunReport {
        self.go(Dir::Forward, Goal::Burn)
    }

    #[doc = "Continue backward until the `BURN` horizon, where PISA-T cannot invert the erasure. Stop earlier like `rcont`."]
    pub fn run_to_rburn(&mut self) -> RunReport {
        self.go(Dir::Backward, Goal::Burn)
    }

    #[doc = "Continue forward until a `PARK`, `WAKE`, `PARKZ` or `WAKEZ` completes. A watchpoint or breakpoint hit by the same step wins."]
    pub fn run_to_park(&mut self) -> RunReport {
        self.go(Dir::Forward, Goal::Park)
    }

    #[doc = "Continue backward until a `PARK`, `WAKE`, `PARKZ` or `WAKEZ` is undone. Stop earlier like `rcont`."]
    pub fn run_to_rpark(&mut self) -> RunReport {
        self.go(Dir::Backward, Goal::Park)
    }

    #[doc = "Continue forward until a `BNZ`, `CBNZ`, `BGTZ`, `CBGTZ`, `BRA`, `CBRA` or `SWAPBR` completes, taken or not. A watchpoint or breakpoint hit by the same step wins."]
    pub fn run_to_branch(&mut self) -> RunReport {
        self.go(Dir::Forward, Goal::Branch)
    }

    #[doc = "Continue backward until a `BNZ`, `CBNZ`, `BGTZ`, `CBGTZ`, `BRA`, `CBRA` or `SWAPBR` is undone. Stop earlier like `rcont`."]
    pub fn run_to_rbranch(&mut self) -> RunReport {
        self.go(Dir::Backward, Goal::Branch)
    }

    #[doc = "Continue forward until an `EXCH` or `MXOR` completes. A watchpoint or breakpoint hit by the same step wins."]
    pub fn run_to_memory(&mut self) -> RunReport {
        self.go(Dir::Forward, Goal::Memory)
    }

    #[doc = "Continue backward until an `EXCH` or `MXOR` is undone. Stop earlier like `rcont`."]
    pub fn run_to_rmemory(&mut self) -> RunReport {
        self.go(Dir::Backward, Goal::Memory)
    }

    #[doc = "Continue forward until a `SWAP` or `CSWAP` completes, taken or not. A watchpoint or breakpoint hit by the same step wins."]
    pub fn run_to_swap(&mut self) -> RunReport {
        self.go(Dir::Forward, Goal::Swap)
    }

    #[doc = "Continue backward until a `SWAP` or `CSWAP` is undone. Stop earlier like `rcont`."]
    pub fn run_to_rswap(&mut self) -> RunReport {
        self.go(Dir::Backward, Goal::Swap)
    }

    #[doc = "Continue forward until a `SLLX`, `SRLX`, `ROTL` or `ROTR` completes. A watchpoint or breakpoint hit by the same step wins."]
    pub fn run_to_shift(&mut self) -> RunReport {
        self.go(Dir::Forward, Goal::Shift)
    }

    #[doc = "Continue backward until a `SLLX`, `SRLX`, `ROTL` or `ROTR` is undone. Stop earlier like `rcont`."]
    pub fn run_to_rshift(&mut self) -> RunReport {
        self.go(Dir::Backward, Goal::Shift)
    }

    #[doc = "Continue forward until an ALU word (`ADD`, `SUB`, `XOR`, `NEG`, `ADDI`, `XORI`, `ANDX`, `ORX`, `MAC` or `SLTUX`) completes. A watchpoint or breakpoint hit by the same step wins."]
    pub fn run_to_alu(&mut self) -> RunReport {
        self.go(Dir::Forward, Goal::Alu)
    }

    #[doc = "Continue backward until an ALU word (`ADD`, `SUB`, `XOR`, `NEG`, `ADDI`, `XORI`, `ANDX`, `ORX`, `MAC` or `SLTUX`) is undone. Stop earlier like `rcont`."]
    pub fn run_to_ralu(&mut self) -> RunReport {
        self.go(Dir::Backward, Goal::Alu)
    }

    #[doc = "Continue forward until an irreversible horizon (`BURN`, `IN_EXCH` or `OUT_COMMIT`) completes. A watchpoint or breakpoint hit by the same step wins."]
    pub fn run_to_horizon(&mut self) -> RunReport {
        self.go(Dir::Forward, Goal::Horizon)
    }

    #[doc = "Continue backward until a `BURN`, `IN_EXCH` or `OUT_COMMIT` horizon blocks the step with `THorizon`. Stop earlier like `rcont`."]
    pub fn run_to_rhorizon(&mut self) -> RunReport {
        self.go(Dir::Backward, Goal::Horizon)
    }

    #[doc = "Continue forward until an `IN_EXCH` completes. A watchpoint or breakpoint hit by the same step wins."]
    pub fn run_to_in(&mut self) -> RunReport {
        self.go(Dir::Forward, Goal::In)
    }

    #[doc = "Continue backward until an `IN_EXCH` horizon blocks the step with `THorizon`. Stop earlier like `rcont`."]
    pub fn run_to_rin(&mut self) -> RunReport {
        self.go(Dir::Backward, Goal::In)
    }

    #[doc = "Continue forward until an `OUT_COMMIT` completes. A watchpoint or breakpoint hit by the same step wins."]
    pub fn run_to_out(&mut self) -> RunReport {
        self.go(Dir::Forward, Goal::Out)
    }

    #[doc = "Continue backward until an `OUT_COMMIT` horizon blocks the step with `THorizon`. Stop earlier like `rcont`."]
    pub fn run_to_rout(&mut self) -> RunReport {
        self.go(Dir::Backward, Goal::Out)
    }

    #[doc = "Continue forward until a step lands at `target`, without a permanent breakpoint. The starting PC does not match."]
    pub fn run_until(&mut self, target: u32) -> RunReport {
        self.go(Dir::Forward, Goal::Until(target))
    }

    #[doc = "Continue backward until a step lands at `target`. Stop earlier like `rcont`."]
    pub fn run_runtil(&mut self, target: u32) -> RunReport {
        self.go(Dir::Backward, Goal::Until(target))
    }

    #[doc = "Continue forward until a step makes `cond` hold. Other stops win on the same step, as in `run_until`."]
    pub fn run_until_cond(&mut self, cond: &Cond) -> RunReport {
        self.go(Dir::Forward, Goal::Cond(cond))
    }

    #[doc = "Continue backward until a step makes `cond` hold. Stop earlier like `rcont`."]
    pub fn run_runtil_cond(&mut self, cond: &Cond) -> RunReport {
        self.go(Dir::Backward, Goal::Cond(cond))
    }

    #[doc = "Continue in `direction` to `goal` with no step count, so only the session's step limit bounds the command."]
    pub(super) fn go(&mut self, direction: Dir, goal: Goal) -> RunReport {
        self.run(direction, None, goal, |_| Ok::<_, Infallible>(()))
            .unwrap()
    }
}
