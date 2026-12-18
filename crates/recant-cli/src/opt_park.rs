#![doc = "`--opt-park` (#2229): Pass 2 opt-in break-even idle-register parking (`recant_opt::park_opt::park_idle`) with `ParkPrice::default()` (UNCALIBRATED `[I]`, pending #19), gated by declared budgets and Z3 `forward_equiv`."]

use crate::energy_budget::Budget;
use crate::exit::Exit;
use crate::opt_pebble::{
    self, Gate, Opt, check_admits, check_budgets, extract_budgets, extract_zero,
};
use recant_ast::contracts::Contracted;
use recant_mir::ir::Module;
use recant_mir::{park, wf};
use recant_opt::park_opt::{self, ParkPrice};
use recant_smt::solver::Z3;

#[doc = "Why `profile --opt-park` is refused with `--lift`."]
pub const NOT_LIFTED: &str =
    "--opt-park takes a Recant source file, not --lift: a lifted program has the lifter's contract";

#[doc = "The warning emitted when `--opt-park` skips a module that fails well-formedness or park checking."]
pub const SKIP_FAULT: &str = "recant: warning: --opt-park: the module is not well formed or its park-flag check finds a fault, so it is left unchanged";

pub(crate) struct Park {
    zero: Vec<u32>,
    id: String,
    budgets: Vec<Budget>,
}

impl Park {
    pub(crate) fn new(
        opt: Opt,
        file: &str,
        (src, c): (&str, &Contracted),
        m: &Module,
    ) -> Option<Park> {
        if !opt.park {
            return None;
        }
        Some(Park {
            zero: extract_zero(c, m),
            id: file.to_owned(),
            budgets: extract_budgets(file, src, c, m),
        })
    }

    pub(crate) fn gated(self, gate: Gate) -> Park {
        match gate {
            Some((id, budgets)) => Park {
                id,
                budgets,
                ..self
            },
            None => self,
        }
    }

    pub(crate) fn step(&self, m: Module) -> (Module, bool) {
        let Ok(checked) = wf::check(&m) else {
            warn!("{SKIP_FAULT}");
            return (m, false);
        };
        if park::check(&checked).is_err() {
            warn!("{SKIP_FAULT}");
            return (m, false);
        }
        let (out, rep) = park_opt::park_idle(&m, &self.zero, &ParkPrice::default());
        if rep.peak_parks == 0 && rep.zero_parks == 0 {
            return (m, false);
        }
        let cert_zero: &[u32] = match rep.zero_parks > 0 {
            true => &self.zero,
            false => &[],
        };
        let z3 = Z3::from_env();
        let kept = check_budgets(&self.id, &self.budgets, &out).and_then(|()| match &z3 {
            Ok(z3) => opt_pebble::proves(z3, &m, &out, cert_zero, "--opt-park"),
            Err(why) => Err(format!(
                "parking needs its certificate, and there is no Z3 ({why})"
            )),
        });
        if let Err(why) = &kept {
            warn!("recant: warning: --opt-park: no park: {why}");
            return (m, false);
        }
        (out, rep.zero_parks > 0)
    }

    pub(crate) fn admits(&self, vars: &[String], store: &[u32]) -> Result<(), Exit> {
        check_admits(&self.zero, vars, store, "--opt-park", "the NullZero parks")
    }
}
