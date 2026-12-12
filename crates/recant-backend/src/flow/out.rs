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
//! `count::a_block_count_is_its_texts_extent` (`tests/count.rs`) holds
//! this against the assembler.

use crate::op::Op;
use crate::rules::asm::{count_flow_piece, write_flow_piece};
use crate::rules::flows::FlowInst;
use crate::{Error, FlowStep, Step, Target};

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
            w.text.push_str(&name());
            w.text.push_str(":\n");
        }
    }

    pub(super) fn flow_piece(
        &mut self,
        mut inst: FlowInst,
        i: usize,
        target: Target,
    ) -> Result<(), Error> {
        let at = self.len;
        if let Some(w) = &mut self.written {
            let before_text = w.text.len();
            let before_labels = self.labels.len();
            let len = write_flow_piece(&inst, i, &mut w.text, at, Some(&mut self.labels))
                .unwrap_or_else(|| {
                    w.text.truncate(before_text);
                    self.labels.truncate(before_labels);
                    0
                });
            self.len += len;
            if i == 0 {
                w.flows.push(FlowStep { target, inst });
            }
        } else {
            let before_labels = self.labels.len();
            let len =
                count_flow_piece(&mut inst, i, at, &mut self.labels, true).unwrap_or_else(|| {
                    self.labels.truncate(before_labels);
                    0
                });
            self.len += len;
        }
        Ok(())
    }

    pub(super) fn step_ops(
        &mut self,
        name: impl FnOnce() -> String,
        ops: &[Op],
        len: u32,
        step: impl FnOnce() -> Step,
    ) {
        self.len += len;
        if let Some(w) = &mut self.written {
            w.text.push_str(&name());
            w.text.push_str(":\n");
            for &o in ops {
                o.write_asm(&mut w.text);
            }
            w.steps.push(step());
        }
    }

    pub(super) fn flush_into(&mut self, dst: &mut crate::emitted::Emitted) -> u32 {
        let len = std::mem::take(&mut self.len);
        let at = dst.len;
        dst.labels
            .extend(self.labels.drain(..).map(|(l, o)| (l, at + o)));
        dst.len += len;
        if let Some(w) = &mut self.written {
            dst.text.push_str(&w.text);
            w.text.clear();
            dst.steps.append(&mut w.steps);
            dst.flows.append(&mut w.flows);
        }
        len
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
