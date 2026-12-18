#![doc = "`--opt-sched` (#2227): Pass 3 opt-in reversible R-MIR DAG scheduler (`recant_opt::sched::schedule`)."]

use recant_mir::ir::{Expr, Module};
use recant_mir::{park, wf};
use recant_opt::sched;

#[doc = "Why `profile --opt-sched` is refused with `--lift`."]
pub const NOT_LIFTED: &str = "--opt-sched takes a Recant source file, not --lift: a lifted program has the lifter's contract";

#[doc = "The warning emitted when `--opt-sched` skips a module with a division or remainder that can assert."]
pub const SKIP_ASSERT: &str = "recant: warning: --opt-sched: the module has a division or remainder that can assert, so it is left unchanged";

#[doc = "The warning emitted when `--opt-sched` skips a module that fails well-formedness or park checking."]
pub const SKIP_FAULT: &str = "recant: warning: --opt-sched: the module is not well formed or its park-flag check finds a fault, so it is left unchanged";

#[doc = "Apply Pass 3 reversible DAG scheduling to `m` when `enabled` is true, warning once on stderr when an early-return gate skips the module."]
pub(crate) fn apply(enabled: bool, m: Module) -> Module {
    if !enabled {
        return m;
    }
    let Ok(checked) = wf::check(&m) else {
        warn!("{SKIP_FAULT}");
        return m;
    };
    if m.any_expr(Expr::can_assert) {
        warn!("{SKIP_ASSERT}");
        return m;
    }
    if park::check(&checked).is_err() {
        warn!("{SKIP_FAULT}");
        return m;
    }
    sched::schedule(&m).0
}
