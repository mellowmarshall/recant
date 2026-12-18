//! `--opt`: the passes of `recant_opt::pipeline` (the e-graph pass over
//! update operands, then the linear-region pass) with a check of each
//! rewrite they keep. When the pinned Z3 is there
//! (`recant_smt::solver::Z3::from_env`: under `RECANT_TOOLS`, its SHA-256
//! and version checked), each rewrite must be proved by the `rewrite`
//! certificate (`recant_smt::rewrite_cert`), and one that is not is
//! refused, with a line on stderr. A module that parks, wakes or burns is
//! certified with its park flags and data memory, forward and backward,
//! once the park-flag check passes both modules (#1049). Without Z3, the
//! rewrites have only the passes' sampled check (`recant_opt::sample`),
//! and a warning on stderr says that they are not certified. When the
//! passes give the whole module back as it is (`recant_opt::pipeline::Skip`),
//! one more warning on stderr names the reason (#2208).

use recant_mir::ir::Module;
use recant_mir::wf;
use recant_opt::pipeline::{Skip, optimize, optimize_checked};
use recant_smt::cert::{self, Outcome};
use recant_smt::rewrite_cert::{self, StepError, rewrite};
use recant_smt::solver::Z3;

/// How the warning starts when `--opt` runs without Z3.
pub const NO_Z3: &str = "recant: warning: --opt: no Z3";

/// The warning when `--opt` leaves a module with a division or remainder
/// unchanged ([`Skip::CanAssert`]).
pub const SKIP_ASSERT: &str = "recant: warning: --opt: the module has a division or remainder that can assert, so it is left unchanged (#2198)";

/// The warning when `--opt` leaves a module with I/O unchanged
/// ([`Skip::Io`]).
pub const SKIP_IO: &str =
    "recant: warning: --opt: the module has I/O and tracks charge, so it is left unchanged (#2198)";

/// The warning when the module is not well formed or the park-flag check
/// finds a fault in it, for a module that tracks charge
/// ([`Skip::ParkCheck`]).
pub const SKIP_PARK: &str = "recant: warning: --opt: the module is not well formed or its park-flag check finds a fault, so it is left unchanged (#2198)";

/// The warning line for `why`.
pub fn skipped(why: Skip) -> &'static str {
    match why {
        Skip::CanAssert => SKIP_ASSERT,
        Skip::Io => SKIP_IO,
        Skip::ParkCheck => SKIP_PARK,
    }
}

/// Is `after` proved equal to `before` by the `rewrite` certificate of
/// every block that differs? `Err` says why not.
pub fn proves(z3: &Z3, before: &Module, after: &Module) -> Result<(), String> {
    let (a, b) = (
        wf::check(before).map_err(|e| format!("{e:?}"))?,
        wf::check(after).map_err(|e| format!("the rewrite is not well formed: {e:?}"))?,
    );
    for c in rewrite(&a, &b, "--opt").map_err(|e| e.to_string())? {
        match cert::prove(z3, &c)?.outcome {
            Outcome::Proved => {}
            other => return Err(format!("{}: {other:?}", c.name)),
        }
    }
    Ok(())
}

#[doc = "Session-scoped incremental `--opt` rewrite certifier backed by `wf::Kept`."]
#[derive(Default)]
pub struct Session {
    inner: rewrite_cert::Session,
}

impl Session {
    #[doc = "Create an empty incremental certification session."]
    pub fn new() -> Self {
        Self::default()
    }

    #[doc = "Verify `after` against `before` incrementally and advance session state only on `Outcome::Proved`."]
    pub fn proves(&mut self, z3: &Z3, before: &Module, after: &Module) -> Result<(), String> {
        let step = self
            .inner
            .prepare(before, after, "--opt")
            .map_err(|e| match e {
                StepError::BeforeWf(errs) => format!("{errs:?}"),
                StepError::AfterWf(errs) => format!("the rewrite is not well formed: {errs:?}"),
                StepError::Encode(err) => err.to_string(),
            })?;
        for c in step.certs() {
            match cert::prove(z3, c)?.outcome {
                Outcome::Proved => {}
                other => return Err(format!("{}: {other:?}", c.name)),
            }
        }
        self.inner.commit(step);
        Ok(())
    }
}

/// `m` optimized: each kept rewrite proved when Z3 is there, else
/// sampled only (with a warning); a warning names why when the passes
/// leave the whole module as it is.
pub fn optimized(m: &Module) -> Module {
    let (kept, report) = match Z3::from_env() {
        Ok(z3) => {
            let mut session = Session::new();
            optimize_checked(
                m,
                &mut |before, after| match session.proves(&z3, before, after) {
                    Ok(()) => true,
                    Err(why) => {
                        warn!(
                            "recant: --opt: a rewrite is refused, its certificate does not prove: {why}"
                        );
                        false
                    }
                },
            )
        }
        Err(why) => {
            warn!("{NO_Z3} ({why}); the rewrites are checked by sampling only, not certified");
            optimize(m)
        }
    };
    if let Some(why) = report.skipped {
        warn!("{}", skipped(why));
    }
    kept
}
