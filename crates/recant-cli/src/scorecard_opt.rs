//! Certified `--opt` figures for the Beachhead Scorecard (#714).
//!
//! With `recant-scorecard --opt`, each lifted kernel is also run under
//! `--lift F --opt` (`crate::profile_opt`): optimized under the lifter's
//! entry contract (the wrapped program's own contract for data memory,
//! #705) and checked by its `lift` / `lift-mem-opt` certificate.
//!
//! **Soundness.** An optimized figure is kept ONLY when the verdict is
//! [`Proof::Proved`]. For [`Proof::Unproved`] (no Z3: sampled check only),
//! [`Proof::Refused`] and [`Proof::Unchanged`], [`KernelOpt::certified`] is
//! `None`, the optimized counts are dropped, and the outputs show the
//! verdict and the lifted figures only. Without `--opt` no solver runs.
//!
//! **Loops.** Neither the `lift` nor the `lift-mem-opt` certificate encodes
//! a procedure that holds a loop (`recant_smt::rmir::EncodeError::Loop`,
//! #355), so a kernel whose program to optimize reaches a loop from `main`
//! is [`Proof::Refused`] at once, without running the optimizer
//! ([`looped_proc`]): no optimized figure of it could be proved.

use crate::analyze;
use crate::profile_opt::Proof;
use crate::scorecard::{BuildCtx, level_report};
use crate::scorecard_types::LevelReport;
use recant_mir::ir::{Instr, Link, Module, Region};
use recant_smt::rmir::EncodeError;

/// Figures of an optimized kernel that its certificate proves.
#[derive(Clone, Debug)]
pub struct ProvedOpt {
    /// The most rlimit one solver check spent.
    pub rlimit: u64,
    /// Optimized R-MIR counts (and measured profitability when `--cmos-rv32`).
    pub rmir: LevelReport,
    /// Optimized PISA-T counts (and measured profitability when `--cmos-rv32`).
    pub pisa: LevelReport,
    /// Distinct source lines with dynamic `burn` steps in the optimized run.
    pub erasure_sites: usize,
}

/// What `--opt` gave for one kernel.
#[derive(Clone, Debug)]
pub struct KernelOpt {
    proof: Proof,
    proved: Option<ProvedOpt>,
}

impl KernelOpt {
    /// The verdict `proof` with the optimized run's figures, which are kept
    /// only when `proof` is [`Proof::Proved`] (module doc).
    pub fn new(proof: Proof, rmir: LevelReport, pisa: LevelReport, erasure_sites: usize) -> Self {
        let proved = match proof {
            Proof::Proved { rlimit } => Some(ProvedOpt {
                rlimit,
                rmir,
                pisa,
                erasure_sites,
            }),
            Proof::Unproved(_) | Proof::Refused(_) | Proof::Unchanged => None,
        };
        KernelOpt { proof, proved }
    }

    /// A refusal with no optimized run behind it.
    pub fn refused(why: String) -> Self {
        KernelOpt {
            proof: Proof::Refused(why),
            proved: None,
        }
    }

    /// The certificate's verdict.
    pub fn proof(&self) -> &Proof {
        &self.proof
    }

    /// The certified optimized figures: `Some` only for [`Proof::Proved`].
    pub fn certified(&self) -> Option<&ProvedOpt> {
        match self.proof {
            Proof::Proved { .. } => self.proved.as_ref(),
            Proof::Unproved(_) | Proof::Refused(_) | Proof::Unchanged => None,
        }
    }
}

/// PISA-T step reduction of `opt` against `lifted`, in percent.
pub fn reduction_pct(lifted: u64, opt: u64) -> f64 {
    match lifted {
        0 => 0.0,
        n => 100.0 * (n as f64 - opt as f64) / n as f64,
    }
}

/// The name of the first procedure that `m`'s `main`, or a procedure it
/// calls, holds a loop in (`None`: loop-free, as the certificates encode).
pub fn looped_proc(m: &Module) -> Option<String> {
    let looped = |l: &Link| matches!(l, Link::Fork(f) if f.region == Region::Loop);
    let mut seen = vec![false; m.procs.len()];
    let mut todo = vec![&m.main];
    while let Some(p) = todo.pop() {
        if p.blocks.iter().any(|b| looped(&b.head) || looped(&b.tail)) {
            return Some(p.name.clone());
        }
        for i in p.blocks.iter().flat_map(|b| &b.body) {
            if let Instr::Call { proc, .. } = i
                && let Some(false) = seen.get(*proc).copied()
            {
                seen[*proc] = true;
                todo.push(&m.procs[*proc]);
            }
        }
    }
    None
}

/// Run the lifted kernel `ksym` (`kdisplay`) under `--opt` and keep its
/// figures only when its certificate proves it.
pub(crate) fn kernel_opt(
    ctx: &BuildCtx<'_>,
    ksym: &str,
    kdisplay: &str,
    lifted: &recant_lift::Lifted,
    measured_cmos: Option<u64>,
) -> Result<KernelOpt, String> {
    let module = lifted.memory.as_ref().map_or(&lifted.module, |w| &w.module);
    if let Some(proc) = looped_proc(module) {
        return Ok(KernelOpt::refused(EncodeError::Loop { proc }.to_string()));
    }
    let (an, _) = crate::analyze_lifted::analyze_lifted(
        ctx.ir_str,
        ctx.ir_text,
        ksym,
        lifted,
        true,
        ctx.run_opts,
    )
    .map_err(|_| format!("analyze --opt failed on beachhead kernel `{kdisplay}`"))?;
    let proof = an
        .profile
        .opt
        .clone()
        .ok_or_else(|| format!("`{kdisplay}`: --opt gave no verdict"))?;
    let (rmir_lvl, pisa_lvl) = (&an.profile.rmir, &an.profile.pisa);
    if !rmir_lvl.finished() || !pisa_lvl.finished() {
        return Err(format!(
            "beachhead kernel `{kdisplay}` under --opt did not finish cleanly"
        ));
    }
    let rmir = level_report(rmir_lvl, ctx.params, measured_cmos)?;
    let pisa = level_report(pisa_lvl, ctx.params, measured_cmos)?;
    let sites = analyze::erasure_sites(&an).len();
    Ok(KernelOpt::new(proof, rmir, pisa, sites))
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;

    pub(crate) fn level(steps: u64) -> LevelReport {
        LevelReport {
            steps,
            counts: std::array::from_fn(|k| if k == 0 { steps } else { 0 }),
            finished: true,
            profitability: None,
        }
    }

    #[test]
    fn only_a_proved_verdict_keeps_optimized_figures() {
        let proved = KernelOpt::new(Proof::Proved { rlimit: 7 }, level(30), level(17), 0);
        let got = proved.certified().expect("proved keeps figures");
        assert_eq!((got.rlimit, got.rmir.steps, got.pisa.steps), (7, 30, 17));
        for p in [
            Proof::Unproved("no Z3".into()),
            Proof::Refused("not proved".into()),
            Proof::Unchanged,
        ] {
            let k = KernelOpt::new(p.clone(), level(30), level(17), 0);
            assert!(k.certified().is_none(), "{p:?} must not keep figures");
            assert_eq!(k.proof(), &p);
        }
    }

    #[test]
    fn a_kernel_that_reaches_a_loop_is_refused_without_figures() {
        let lowered = |main: &str| {
            let src = format!(
                "i n x\n\nprocedure main\n  {main}\n\nprocedure spin\n  from i == 0 do\n    i += 1\n  loop\n    skip\n  until i == n\n\nprocedure flat\n  x += 1\n"
            );
            let p = recant_syntax::parse(&src).expect("parses");
            recant_mir::lower::lower(&p).expect("lowers")
        };
        // A loop in an uncalled procedure is not reached; one called is.
        assert_eq!(looped_proc(&lowered("call flat")), None);
        let proc = looped_proc(&lowered("call flat;\n  call spin")).expect("a loop reached");
        assert_eq!(proc, "spin");
        let k = KernelOpt::refused(EncodeError::Loop { proc }.to_string());
        assert!(k.certified().is_none());
        let Proof::Refused(why) = k.proof() else {
            panic!("{:?}", k.proof());
        };
        assert!(why.contains("holds a loop"), "{why}");
    }

    #[test]
    fn reduction_is_percent_of_lifted() {
        assert!((reduction_pct(42, 17) - 59.523_809).abs() < 1e-4);
        assert_eq!(reduction_pct(0, 0), 0.0);
    }
}
