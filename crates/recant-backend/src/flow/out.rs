//! Where a block's code goes ([`super::ProcCode::block`]): its count, and,
//! in a writing emitter, its text, rule instances and flow template
//! instances (issue #185).
//!
//! **The count** is a block's instructions and the labels its flow pieces
//! define, each at its instruction index from the block's start: what
//! [`recant_emu::asm::extent`] gives for the block's text, without
//! reading the text again. The text is a sequence of whole lines put in
//! one by one, and `extent` reads each line on its own, adding to the
//! instruction index only; so the extent of the text is each part's
//! extent, shifted by the instructions before it. Each part's extent is
//! the assembler's: a flow piece is measured as it is put in, a
//! statement's lines once, when its code is kept (`super::stmt`).
//!
//! The step and body labels (`Target::step`, `Target::body`) are put in
//! the text but not counted: a label line has no instruction, and no pair
//! or offset names a step or body label (the labels the far fixpoint and
//! the offsets read are the flow pieces' own: `P_sL`, `P_tL`, the far
//! forms' labels, the entries, the exits and the call sites). The test
//! `count::a_block_count_is_its_texts_extent` holds this against the
//! assembler on every real program.

use crate::{Error, FlowStep, Step};
use recant_emu::asm::extent;

/// What a writing emitter keeps besides the count.
#[derive(Default)]
pub(super) struct Written {
    /// The assembly text.
    pub(super) text: String,
    /// The rule instances of every statement and condition code.
    pub(super) steps: Vec<Step>,
    /// The flow template instances.
    pub(super) flows: Vec<FlowStep>,
}

/// A block's code so far (module docs).
pub(super) struct Out {
    /// Its instructions.
    len: u32,
    /// The labels its flow pieces define, at their instruction index.
    labels: Vec<(String, u32)>,
    /// The rest, in a writing emitter.
    written: Option<Written>,
}

/// The extent of `text`, a part of a block's code (module docs).
pub(super) fn measure(text: &str) -> Result<(recant_emu::asm_operand::Labels, u32), Error> {
    extent(text).map_err(|e| Error::TooFar { msg: e.to_string() })
}

impl Out {
    /// An empty block's code; `write`: with its text.
    pub(super) fn new(write: bool) -> Out {
        Out {
            len: 0,
            labels: Vec::new(),
            written: write.then(Written::default),
        }
    }

    /// A step or body label `name` (not counted: module docs).
    pub(super) fn label(&mut self, name: impl FnOnce() -> String) {
        if let Some(w) = &mut self.written {
            w.text += &name();
            w.text += ":\n";
        }
    }

    /// A flow piece `piece`, the instance `flow` recorded with it.
    pub(super) fn piece(&mut self, piece: &str, flow: Option<FlowStep>) -> Result<(), Error> {
        let (labels, len) = measure(piece)?;
        let at = self.len;
        self.labels
            .extend(labels.into_iter().map(|(l, o)| (l, at + o)));
        self.len += len;
        if let Some(w) = &mut self.written {
            w.text += piece;
            w.flows.extend(flow);
        }
        Ok(())
    }

    /// A step: its label `name`, its lines `lines` of `len` instructions
    /// (their extent, no labels), and its rule instances `insts`.
    pub(super) fn step(
        &mut self,
        name: impl FnOnce() -> String,
        (lines, len): (&str, u32),
        step: impl FnOnce() -> Step,
    ) {
        self.len += len;
        if let Some(w) = &mut self.written {
            w.text += &name();
            w.text += ":\n";
            w.text += lines;
            w.steps.push(step());
        }
    }

    /// The count and the rest, and an empty code for the next block.
    pub(super) fn take(&mut self) -> (u32, Vec<(String, u32)>, Written) {
        let w = self
            .written
            .as_mut()
            .map(std::mem::take)
            .unwrap_or_default();
        (
            std::mem::take(&mut self.len),
            std::mem::take(&mut self.labels),
            w,
        )
    }
}
