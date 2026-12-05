use super::{Effects, Table, WithBlock};
use crate::arrays::Param;
use crate::borrow::is_shared;
use crate::match_indexed::Guard;
use recant_ast::diag::{Code, Diagnostic};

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
