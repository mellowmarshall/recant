//! Dynamic attribution at the same pick as the tank recovery diagnostic.

use recant_emu::encoding::decode;
use recant_emu::isa::Instr;
use recant_emu::machine::Dir;
use recant_energy::Tag;

use crate::energy::{Gating, Prices};
use crate::events::{Bits, Events};
use crate::front::{Lines, READ_SE};
use crate::pipeline::CycleView;
use crate::uop::{Class, Fetched, Stage, Uop};

/// Trace labels describe the source of the charge. A measured row is a
/// circuit simulation measurement, never a silicon measurement.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Provenance {
    /// Measured EXCH bank word from the characterization table.
    Measured,
    /// Datapath pass composed from the simulated prefix slice.
    Simulated,
    /// Modelled operation or substitute charge.
    Inferred,
}

impl Provenance {
    /// Exact wire label.
    pub fn label(self) -> &'static str {
        match self {
            Self::Measured => "[M]",
            Self::Simulated => "[S]",
            Self::Inferred => "[I]",
        }
    }
}

/// Stage charge for this cycle. EX charges a pass once, on completion.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Attribution {
    /// Joules at the low wire end.
    pub joules: f64,
    /// Origin of the dynamic price.
    pub provenance: Provenance,
}

/// A fetched word or an instruction in a stage latch.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Operation {
    /// Owning barrel slot.
    pub thread: usize,
    /// Direction at issue.
    pub dir: Dir,
    /// Instruction word address.
    pub pc: u32,
    /// Decoded control, with operands.
    pub instr: Instr,
}

impl From<&Uop> for Operation {
    fn from(u: &Uop) -> Self {
        Self {
            thread: u.thread,
            dir: if u.back { Dir::Backward } else { Dir::Forward },
            pc: u.pc,
            instr: u.ctrl,
        }
    }
}

/// The two physical lanes of a stage, in issue order. IF includes lookahead
/// and ID includes decoded traps. EX through WB hold issued members only.
#[derive(Clone, Debug, PartialEq)]
pub struct Occupancy {
    /// Physical latch position.
    pub stage: Stage,
    /// Empty, single or paired.
    pub lanes: [Option<Operation>; 2],
    /// Charge of both lanes together.
    pub energy: Attribution,
}

impl Occupancy {
    /// Number of occupied lanes.
    pub fn lane_count(&self) -> usize {
        self.lanes.iter().flatten().count()
    }
}

pub(super) fn capture(view: &CycleView<'_>, prices: &Prices, bits: &Bits) -> Vec<Occupancy> {
    use Provenance::{Inferred, Measured, Simulated};
    let (core, snap) = (view.core, view.snap);
    let eta = prices.etas()[0];
    let word = |f: Fetched| Operation {
        thread: f.thread,
        dir: core.threads[f.thread].m.dir,
        pc: f.pc,
        instr: decode(f.word),
    };
    let mut out = Vec::with_capacity(core.timing.depth() as usize);
    let mut push = |stage, lanes, joules, provenance| {
        out.push(Occupancy {
            stage,
            lanes,
            energy: Attribution { joules, provenance },
        });
    };
    let fetch = [core.fetch, core.fetch2].map(|f| f.map(word));
    push(
        Stage::If,
        fetch,
        f64::from(snap.if_fetches) * prices.memory_class().0,
        Inferred,
    );
    let id = view.decoded.map(|f| f.map(word));
    let ev = Events {
        decodes: id.iter().flatten().count() as u64,
        bundles: u64::from(snap.id_ops[1].is_some()),
        id_reads: u64::from(snap.id_reads),
        ..Events::default()
    };
    let front = Lines::of(&ev, bits, prices, eta, Gating::Ideal);
    push(Stage::Id, id, front.added().0, Inferred);
    let at = |k: usize| {
        [core.stages[k].as_ref(), core.lane2[k].as_ref()].map(|u| u.map(Operation::from))
    };
    for k in 0..core.timing.ex {
        let lanes = at(1 + k as usize);
        let passes = lanes
            .iter()
            .flatten()
            .filter(|op| Class::of(op.instr) != Class::Control && k + 1 == core.timing.ex)
            .count();
        let source = if passes > 0
            && lanes
                .iter()
                .flatten()
                .all(|op| Class::of(op.instr) == Class::Add)
        {
            Simulated
        } else {
            Inferred
        };
        push(
            Stage::Ex(k),
            lanes,
            passes as f64 * prices.pass_at(eta).0,
            source,
        );
    }
    for k in 0..core.timing.mem {
        let lanes = at(1 + (core.timing.ex + k) as usize);
        let access = k == 0 && snap.mem_ticks != 0;
        let measured = access
            && matches!(prices.memory_tag, Tag::Sim | Tag::SimOnI)
            && lanes
                .iter()
                .flatten()
                .any(|op| matches!(op.instr, Instr::Exch { .. }));
        push(
            Stage::Mem(k),
            lanes,
            if access { prices.memory_class().0 } else { 0.0 },
            if measured { Measured } else { Inferred },
        );
    }
    let uncomputes = f64::from(snap.wb_uncomputes) * READ_SE as f64;
    push(
        Stage::Wb,
        view.wb.map(|u| u.map(Operation::from)),
        uncomputes * prices.stage_at(eta).0,
        Inferred,
    );
    out
}
