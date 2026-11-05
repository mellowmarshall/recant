//! The emitted code of a procedure or of one of its blocks
//! ([`crate::flow::ProcCode`]), and its parts that the far fixpoint
//! ([`crate::far`]) and the program checks read.

use crate::{FlowStep, Step};

/// The emitted code of one procedure, or of one of its blocks
/// ([`crate::flow::ProcCode::block`]).
#[derive(Default)]
pub struct Emitted {
    /// The assembly text.
    pub text: String,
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
}

impl Emitted {
    /// `e`'s code after this code.
    pub fn push(&mut self, e: Emitted) {
        self.text += &e.text;
        self.links.extend(e.links);
        self.calls.extend(e.calls);
        self.slots = self.slots.max(e.slots);
        self.shorts.extend(e.shorts);
        self.steps.extend(e.steps);
        self.flows.extend(e.flows);
    }
}
