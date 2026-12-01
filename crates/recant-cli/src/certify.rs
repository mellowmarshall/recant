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
//! and a warning on stderr says that they are not certified.

use recant_mir::ir::Module;
use recant_mir::wf;
use recant_opt::pipeline::{optimize, optimize_checked};
use recant_smt::cert::{self, Outcome};
use recant_smt::rewrite_cert::rewrite;
use recant_smt::solver::Z3;

/// How the warning starts when `--opt` runs without Z3.
pub const NO_Z3: &str = "recant: warning: --opt: no Z3";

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

/// `m` optimized: each kept rewrite proved when Z3 is there, else
/// sampled only (with a warning).
pub fn optimized(m: &Module) -> Module {
    match Z3::from_env() {
        Ok(z3) => {
            optimize_checked(m, &mut |before, after| match proves(&z3, before, after) {
                Ok(()) => true,
                Err(why) => {
                    warn!(
                        "recant: --opt: a rewrite is refused, its certificate does not prove: {why}"
                    );
                    false
                }
            })
            .0
        }
        Err(why) => {
            warn!("{NO_Z3} ({why}); the rewrites are checked by sampling only, not certified");
            optimize(m).0
        }
    }
}
