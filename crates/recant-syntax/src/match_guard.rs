use super::{Effects, Table, WithBlock};
use crate::arrays::Param;
use crate::borrow::is_shared;
use crate::match_indexed::Guard;
use recant_ast::ast::{Expr, ExprKind, MemOp, Name, UpdateOp};
use recant_ast::diag::{Code, Diagnostic};

const ELEMENT_SLOT: &str = "$indexed_record";

pub(super) struct Exchange {
    slot: String,
    index: Vec<String>,
    since: usize,
}

pub(super) fn scope_mark(op: UpdateOp, x: &Name, e: &Expr) -> bool {
    op == UpdateOp::Xor && x.text.starts_with(ELEMENT_SLOT) && matches!(e.kind, ExprKind::Lit(0))
}

impl Effects {
    pub(super) fn exchange(&mut self, op: MemOp, x: &Name, array: &Name, index: &Expr) -> bool {
        if op != MemOp::Exch || !x.text.starts_with(ELEMENT_SLOT) {
            return false;
        }
        self.reads.insert(&x.text);
        self.reads.insert(&array.text);
        let Some(at) = self.exchanges.iter().position(|o| o.slot == x.text) else {
            let mut at = Effects::default();
            at.expr(index);
            self.exchanges.push(Exchange {
                slot: x.text.clone(),
                index: at.reads.order,
                since: self.writes.clock,
            });
            return true;
        };
        let open = self.exchanges.swap_remove(at);
        let mut held = std::iter::once(&open.slot).chain(&open.index);
        if held.any(|n| self.writes.since(n, open.since)) {
            self.writes.insert(&array.text);
        }
        true
    }
}

impl Table<'_> {
    pub(super) fn check_match(
        &self,
        block: &WithBlock,
        guard: &Guard,
        params: &[Param],
        errors: &mut Vec<Diagnostic>,
    ) {
        let mut body = Effects::default();
        self.walk(&block.body, &mut body);
        let mut refuse = |code, message: &str| {
            errors.push(Diagnostic::new(code, block.span, message));
        };
        match guard {
            Guard::Condition { expr, reads } => {
                let mut entry = Effects::default();
                self.walk(reads, &mut entry);
                entry.expr(expr);
                let slots = crate::record_array_ops::read_slots(reads);
                if entry
                    .reads
                    .order
                    .iter()
                    .any(|n| !slots.iter().any(|slot| &slot.text == n) && body.writes.contains(n))
                {
                    refuse(
                        Code::IfConditionWrite,
                        "a match or if without fi must preserve every array and variable read by its condition",
                    );
                }
            }
            Guard::ArrayRead => {
                let mut setup = Effects::default();
                self.walk(&block.setup, &mut setup);
                if body.writes.order.iter().any(|n| {
                    !block.inner.contains(n)
                        && (setup.reads.contains(n) || setup.writes.contains(n))
                }) {
                    refuse(
                        Code::SelfUpdate,
                        "the update writes an array or index read by its expression (L2)",
                    );
                }
            }
            Guard::Tag(tag) => {
                if body.writes.contains(&tag.text) {
                    refuse(
                        Code::IfConditionWrite,
                        "a pattern branch must not change its enum tag",
                    );
                }
            }
            Guard::Indexed { subject, slots } => {
                let indexed = subject.indexed.as_ref().expect("indexed subject");
                let mut index = Effects::default();
                index.expr(&indexed.index);
                if index.reads.order.iter().any(|n| body.writes.contains(n)) {
                    refuse(
                        Code::SelfUpdate,
                        "a pattern branch must not change its array index (L2)",
                    );
                }
                let array = self.structs.arg_footprint(&indexed.array);
                if array.iter().any(|n| {
                    body.reads.contains(n) || body.writes.contains(n) || body.accesses.contains(n)
                }) {
                    refuse(
                        Code::BorrowConflict,
                        "a pattern branch must not access the matched array (L2)",
                    );
                }
                if is_shared(params, &indexed.array.name.text)
                    && slots.iter().any(|n| body.writes.contains(&n.text))
                {
                    refuse(
                        Code::BorrowMutation,
                        "cannot write a pattern payload through a shared array borrow",
                    );
                }
            }
        }
    }
}
