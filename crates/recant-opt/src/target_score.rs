//! Static instruction prices used by extraction, resynthesis and acceptance.
//! The legacy path and the PISA-T profile retain backend selection and the
//! whole-module two-count acceptance rule. Other profiles are additive, so
//! comparing the changed slice is equivalent to comparing whole modules.

use crate::cost::{self, Cost};
use crate::pipeline_flags;
use crate::synth::Step;
use recant_mir::ir::{BinOp, Block, Expr, FlagOp, Instr, Module, UpdateOp, Value};
use recant_mir::target::{TargetArch, TargetCostModel};

#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub(crate) struct Rank {
    pub rejected: bool,
    price: u64,
    length: usize,
}

#[derive(Clone, Copy, Default)]
pub(crate) struct Strategy<'a> {
    pub workers: Option<usize>,
    pub weights: Option<Weights<'a>>,
    pub segmented: bool,
}

impl<'a> Strategy<'a> {
    pub fn legacy(workers: Option<usize>) -> Self {
        Self {
            workers,
            ..Self::default()
        }
    }

    pub fn target(workers: Option<usize>, model: &'a dyn TargetCostModel) -> Self {
        Self {
            workers,
            weights: (model.arch() != TargetArch::PisaT).then(|| Weights::new(model)),
            segmented: true,
        }
    }

    pub fn skips(self, b: &Block) -> bool {
        !self.segmented && pipeline_flags::block_skips(b)
    }

    pub fn estimate(self, step: &Step) -> u32 {
        match self.weights {
            None => cost::estimate(step),
            Some(w) => cost::estimate_with(step, |i| narrow(w.instr(i))),
        }
    }

    pub fn rank(self, before: Cost, after: Cost, old: &[Instr], new: &[Instr]) -> Rank {
        if let Some(w) = self.weights {
            let price = w.code(new);
            Rank {
                rejected: price >= w.code(old),
                price,
                length: new.len(),
            }
        } else {
            pisa_rank(before, after)
        }
    }
}

pub(crate) fn pisa_rank(before: Cost, after: Cost) -> Rank {
    Rank {
        rejected: !after.improves(&before),
        price: after.pisa.unwrap_or(usize::MAX) as u64,
        length: after.rmir,
    }
}

fn narrow(n: u64) -> u32 {
    u32::try_from(n).unwrap_or(u32::MAX)
}

#[derive(Clone, Copy)]
pub(crate) struct Weights<'a> {
    model: &'a dyn TargetCostModel,
    unit: u64,
}

fn update(op: UpdateOp, e: Expr) -> Instr {
    Instr::Update {
        op,
        src: Value(0),
        dst: Value(1),
        e,
    }
}

impl<'a> Weights<'a> {
    pub(crate) fn new(model: &'a dyn TargetCostModel) -> Self {
        let unit = model.instr_cost(&update(UpdateOp::Xor, Expr::Val(Value(2))));
        Self { model, unit }
    }

    /// Extra scalar work inside one R-MIR operand, in linear ALU units.
    fn units(self, e: &Expr) -> u64 {
        let (nonlinear, shift, multiply) = match self.model.arch() {
            TargetArch::Adiabatic2Lal => (2, 1, 4),
            TargetArch::OpticalMzi => (4, 3, 8),
            TargetArch::NativeHost => (1, 1, 1),
            TargetArch::PisaT => unreachable!(),
        };
        match e {
            Expr::Val(_) | Expr::Lit(_) => 0,
            Expr::Not(a) => self.units(a).saturating_add(nonlinear),
            Expr::Shift(_, a, _) => self.units(a).saturating_add(shift),
            Expr::Wide(_, args) => args
                .iter()
                .fold(2 * multiply, |s: u64, a| s.saturating_add(self.units(a))),
            Expr::Bin(op, a, b) => {
                let op = match op {
                    BinOp::Xor => 1,
                    BinOp::Shl | BinOp::Shr => shift,
                    BinOp::Mul => multiply,
                    _ => nonlinear,
                };
                self.units(a)
                    .saturating_add(self.units(b))
                    .saturating_add(op)
            }
        }
    }

    pub fn expr(self, e: &Expr) -> u32 {
        narrow(self.unit.saturating_mul(self.units(e)))
    }

    pub fn operand(self, op: UpdateOp, e: &Expr) -> u32 {
        narrow(self.instr(&update(op, e.clone())))
    }

    fn instr(self, i: &Instr) -> u64 {
        let w = self.model.park_weights();
        let extra = match i {
            Instr::Update { op, e, .. } => {
                let carry = self.model.arch() == TargetArch::Adiabatic2Lal
                    && matches!(op, UpdateOp::Add | UpdateOp::Sub);
                self.units(e)
                    .saturating_add(u64::from(carry))
                    .saturating_mul(self.unit)
            }
            Instr::Flag { op, .. } if w.idle_step > 0 => match op {
                FlagOp::Park { z: false } => w.park_cost,
                FlagOp::Park { z: true } => w.parkz_cost,
                FlagOp::Wake { z: false } => w.wake_cost,
                FlagOp::Wake { z: true } => w.wakez_cost,
                _ => 0,
            },
            _ => 0,
        };
        self.model.instr_cost(i).saturating_add(extra)
    }

    pub fn code(self, code: &[Instr]) -> u64 {
        code.iter().fold(0, |s, i| s.saturating_add(self.instr(i)))
    }

    pub fn module(self, m: &Module) -> u64 {
        m.procs
            .iter()
            .chain([&m.main])
            .flat_map(|p| &p.blocks)
            .fold(0, |s, b| {
                s.saturating_add(self.code(&b.body))
                    .saturating_add(self.model.block_end_cost())
            })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use recant_mir::target::OpticalMziCostModel;

    #[test]
    fn passive_crossing_has_no_active_depth_or_surcharge() {
        let model = OpticalMziCostModel::default();
        let w = Weights::new(&model);
        let crossing = Instr::Swap {
            src: (Value(0), Value(1)),
            dst: (Value(2), Value(3)),
        };
        let xor = update(UpdateOp::Xor, Expr::Val(Value(2)));
        let active = 3 * w.instr(&xor);
        assert_eq!(model.instr_depth(&crossing), 0);
        assert_eq!(w.instr(&crossing), model.passive_swap);
        assert_eq!((w.instr(&crossing), active), (2, 72));
        assert!(w.instr(&crossing) < active);
    }
}
