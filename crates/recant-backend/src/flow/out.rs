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
use crate::rules::asm::{count_flow_piece, push_u32, write_flow_piece};
use crate::rules::flows::FlowInst;
use crate::{At, Error, FlowStep, Step, Target};

#[derive(Default)]
pub(super) struct Written {
    pub(super) text: String,
    pub(super) steps: Vec<Step>,
    pub(super) flows: Vec<FlowStep>,
}

pub(super) struct Out {
    len: u32,
    labels: Vec<(String, u32)>,
    written: Option<Written>,
}

impl Out {
    pub(super) fn new(write: bool) -> Out {
        Out {
            len: 0,
            labels: Vec::new(),
            written: write.then(Written::default),
        }
    }

    pub(super) fn body_label(&mut self, prefix: &str, block: usize) {
        if let Some(w) = &mut self.written {
            w.text.push_str(prefix);
            w.text.push_str("_b");
            push_u32(&mut w.text, block as u32);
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
            let len = write_flow_piece(&inst, i, &mut w.text, at, Some(&mut self.labels))
                .ok_or_else(|| Error::TooFar {
                    msg: format!("invalid flow piece {}[{i}]", inst.flow),
                })?;
            self.len += len;
            if i == 0 {
                w.flows.push(FlowStep { target, inst });
            }
        } else {
            let len =
                count_flow_piece(&mut inst, i, at, &mut self.labels, true).ok_or_else(|| {
                    Error::TooFar {
                        msg: format!("invalid flow piece {}[{i}]", inst.flow),
                    }
                })?;
            self.len += len;
        }
        Ok(())
    }

    pub(super) fn step_ops(
        &mut self,
        prefix: &str,
        block: usize,
        at: At,
        ops: &[Op],
        len: u32,
        step: impl FnOnce() -> Step,
    ) {
        self.len += len;
        if let Some(w) = &mut self.written {
            w.text.push_str(prefix);
            w.text.push_str("_b");
            push_u32(&mut w.text, block as u32);
            match at {
                At::Stmt(j) => {
                    w.text.push_str("_s");
                    push_u32(&mut w.text, j as u32);
                }
                At::Head => w.text.push_str("_h"),
                At::Tail => w.text.push_str("_t"),
            }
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
