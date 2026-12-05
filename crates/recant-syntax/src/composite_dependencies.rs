use super::{Effects, Table, WithBlock, span_of};
use recant_ast::diag::{Code, Diagnostic};

impl Table<'_> {
    pub(super) fn check_initializers(&self, block: &WithBlock, errors: &mut Vec<Diagnostic>) {
        for init in &block.initializers {
            let mut reads = Effects::default();
            for stmt in &block.setup {
                let span = span_of(stmt);
                if span.start >= init.start && span.end <= init.end {
                    self.walk(std::slice::from_ref(stmt), &mut reads);
                }
            }
            for stmt in &block.setup {
                if span_of(stmt).start < init.end {
                    continue;
                }
                let mut later = Effects::default();
                self.walk(std::slice::from_ref(stmt), &mut later);
                for name in &later.writes.order {
                    if reads.reads.contains(name) {
                        errors.push(Diagnostic::new(
                            Code::SelfUpdate,
                            span_of(stmt),
                            format!(
                                "later with setup mutates initializer dependency {} (L2)",
                                self.display(block, name)
                            ),
                        ));
                    }
                }
            }
        }
    }
}
