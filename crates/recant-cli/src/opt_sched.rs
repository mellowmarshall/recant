#![doc = "`--opt-sched` (#2227, #2423): Pass 3 opt-in reversible R-MIR DAG scheduler (`recant_opt::sched::schedule`), gated by live Z3 equivalence certification (`recant_smt::sched_cert`)."]

use recant_mir::ir::{Expr, Module};
use recant_mir::{park, wf};
use recant_opt::sched;
use recant_smt::sched_cert;
use recant_smt::solver::{ATTEMPT_RLIMIT, Z3};

#[doc = "Why `profile --opt-sched` is refused with `--lift`."]
pub const NOT_LIFTED: &str = "--opt-sched takes a Recant source file, not --lift: a lifted program has the lifter's contract";

#[doc = "The warning emitted when `--opt-sched` skips a module with a division or remainder that can assert."]
pub const SKIP_ASSERT: &str = "recant: warning: --opt-sched: the module has a division or remainder that can assert, so it is left unchanged";

#[doc = "The warning emitted when `--opt-sched` skips a module that fails well-formedness or park checking."]
pub const SKIP_FAULT: &str = "recant: warning: --opt-sched: the module is not well formed or its park-flag check finds a fault, so it is left unchanged";

#[doc = "The warning prefix emitted when `--opt-sched` rejects a schedule whose live Z3 certificate fails or cannot run."]
pub const NO_SCHED: &str = "recant: warning: --opt-sched: no schedule: ";

#[doc = "Verify `after` against `before` with live Z3 (`recant_smt::sched_cert::prove`)."]
pub fn proves(z3: &Z3, before: &Module, after: &Module) -> Result<(), String> {
    sched_cert::prove(z3, before, after, &[], "--opt-sched", ATTEMPT_RLIMIT)
}

#[doc = "Apply Pass 3 reversible DAG scheduling to `m` when `enabled` is true, certifying every changed module live in Z3 and failing closed on missing Z3 or refutation."]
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
    let (out, rep) = sched::schedule(&m);
    if rep.blocks_changed == 0 || out == m {
        return m;
    }
    let kept = match Z3::from_env() {
        Ok(z3) => proves(&z3, &m, &out),
        Err(why) => Err(format!(
            "scheduling needs its certificate, and there is no Z3 ({why})"
        )),
    };
    if let Err(why) = &kept {
        warn!("{NO_SCHED}{why}");
        return m;
    }
    out
}
