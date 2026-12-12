//! The emitted code of a procedure or of one of its blocks
//! ([`crate::flow::ProcCode`]), and its parts that the far fixpoint
//! ([`crate::far`]) and the program checks read.

use crate::far::Far;
use crate::long::Long;
use crate::{BlockCode, FlowStep, Step};

/// The emitted code of one procedure, or of one of its blocks
/// ([`crate::flow::ProcCode::block`]).
#[derive(Default)]
pub struct Emitted {
    /// The assembly text (empty from a counting emitter,
    /// [`crate::flow::ProcCode::counting`]).
    pub text: String,
    /// Its instructions: the text's [`recant_emu::asm::extent`]
    /// (`crate::flow::out`).
    pub len: u32,
    /// The labels its flow pieces define, at their instruction index from
    /// its start: those of the text's extent that a pair or an offset can
    /// name (`crate::flow::out`).
    pub labels: Vec<(String, u32)>,
    /// The label pairs `(a, b)` of every `ADDI r31, a - b` (call and return
    /// offsets), whose distance must fit a signed 16-bit immediate.
    pub links: Vec<(String, String)>,
    /// Every call site, near or long ([`crate::long`]).
    pub calls: Vec<crate::long::Site>,
    /// The temporary slots its code uses ([`crate::spill::Assigned`]).
    pub slots: u32,
    /// The label pairs `(P_sL, P_tL)` of every near `BNZ` or `CBNZ`, whose
    /// distance must fit their offset field ([`crate::far::fixpoint`]).
    pub shorts: Vec<(String, String)>,
    /// The rule instances of every statement and condition code.
    pub steps: Vec<Step>,
    /// The flow template instances of its control flow.
    pub flows: Vec<FlowStep>,
    /// The far labels and long calls it read ([`Ask`]).
    pub reads: Reads,
    /// Each block's code, in order, its start from this code's start.
    pub blocks: Vec<BlockCode>,
    /// The cancels of `main` ([`crate::cancel`]): `(block, statement)`.
    pub cancels: Vec<(usize, usize)>,
}

impl Emitted {
    /// `e`'s code after this code.
    pub fn push(&mut self, e: Emitted) {
        self.text += &e.text;
        let at = self.len;
        self.labels
            .extend(e.labels.into_iter().map(|(l, o)| (l, at + o)));
        self.len += e.len;
        self.links.extend(e.links);
        self.calls.extend(e.calls);
        self.slots = self.slots.max(e.slots);
        self.shorts.extend(e.shorts);
        self.steps.extend(e.steps);
        self.flows.extend(e.flows);
        self.reads.far.extend(e.reads.far);
        self.reads.long.extend(e.reads.long);
        self.cancels.extend(e.cancels);
        self.blocks.extend(e.blocks.into_iter().map(|b| BlockCode {
            start: at + b.start,
            ..b
        }));
    }
}

/// The far labels and long calls of an emission ([`crate::flow::ProcCode`]),
/// read only through [`Ask::far`] and [`Ask::long`], which record each
/// read with its answer ([`Reads`]).
pub struct Ask<'a> {
    far: &'a Far,
    long: &'a Long,
    reads: Reads,
    record: bool,
}

impl<'a> Ask<'a> {
    /// The far labels `far` and the long calls `long`, none read yet.
    pub fn new(far: &'a Far, long: &'a Long) -> Ask<'a> {
        Ask {
            far,
            long,
            reads: Reads::default(),
            record: true,
        }
    }

    pub(crate) fn no_record(far: &'a Far, long: &'a Long) -> Ask<'a> {
        Ask {
            far,
            long,
            reads: Reads::default(),
            record: false,
        }
    }

    /// Whether `s` (`P_sL`) is a far label, recorded.
    pub fn far(&mut self, s: &str) -> bool {
        let r = self.far.contains(s);
        if self.record {
            self.reads.far.push((s.to_string(), r));
        }
        r
    }

    /// The chunks of the call at `site`, `None` when it is near, recorded.
    pub fn long(&mut self, site: &str) -> Option<i64> {
        let r = self.long.get(site).copied();
        if self.record {
            self.reads.long.push((site.to_string(), r));
        }
        r
    }

    /// The reads since the last `take`.
    pub fn take(&mut self) -> Reads {
        std::mem::take(&mut self.reads)
    }
}

/// What an emission read of its far labels and long calls, with each
/// answer (issue #208). A block's code depends on the far labels and long
/// calls only through these reads ([`Ask`] is the only way to them), so
/// its emission under other far labels and long calls that answer every
/// read the same ([`Reads::hold`]) is the same emission: the recount
/// emits a block once and reuses it in each far pass where it holds
/// ([`crate::size`]).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Reads {
    far: Vec<(String, bool)>,
    long: Vec<(String, Option<i64>)>,
}

impl Reads {
    pub(crate) fn extend(&mut self, other: Reads) {
        self.far.extend(other.far);
        self.long.extend(other.long);
    }

    /// Whether `far` and `long` answer every read as it was answered.
    pub fn hold(&self, far: &Far, long: &Long) -> bool {
        self.far.iter().all(|(s, r)| far.contains(s) == *r)
            && self.long.iter().all(|(s, k)| long.get(s) == k.as_ref())
    }
}
