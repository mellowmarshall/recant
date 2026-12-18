#![doc = "`--opt-pebble` (#2008): after the passes of `--opt`, the pebble step of `recant_opt::pipeline` under `main`'s entry contract and the calibrated price of the selected parameter set, each kept choice within every declared budget and proved by the `pebble` certificate with the pinned Z3."]

use crate::args::EnergyOpts;
use crate::energy_budget::{self, Budget};
use crate::energy_programs::Costed;
use crate::exit::Exit;
use crate::stages::fail;
use recant_ast::ast::BinOp;
use recant_ast::contracts::{Contracted, Side, Term};
use recant_mir::ir::Module;
use recant_mir::wf;
use recant_opt::pebble::{PebbleCost, calibrated};
use recant_opt::pipeline::pebble_step;
use recant_smt::cert::{self, Outcome};
use recant_smt::cert_cache::Cache;
use recant_smt::pebble::forward_equiv;
use recant_smt::solver::Z3;

#[doc = "Why `--opt-pebble` is refused without `--opt`."]
pub const NEEDS_OPT: &str = "--opt-pebble needs --opt";

#[doc = "Why `profile --opt-pebble` is refused with `--lift`."]
pub const NOT_LIFTED: &str = "--opt-pebble takes a Recant source file, not --lift: a lifted program has the lifter's contract";

#[doc = "The resource limit of one attempt of a `pebble` certificate: an undecided one fails closed in seconds."]
pub const RLIMIT: u64 = 5_000_000;

#[doc = "How `--opt`, `--opt-pebble` and `--opt-sched` rewrite a program."]
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Opt {
    #[doc = "The passes of `--opt`."]
    pub passes: bool,
    #[doc = "The pebble step of `--opt-pebble` (requires `--opt`)."]
    pub pebble: bool,
    #[doc = "The Pass 3 reversible DAG scheduler of `--opt-sched`."]
    pub sched: bool,
}

impl Opt {
    pub(crate) fn of<'a>(get: &impl Fn(&str) -> Option<Option<&'a str>>) -> Result<Opt, String> {
        let passes = get("--opt").is_some();
        let pebble = get("--opt-pebble").is_some();
        let sched = get("--opt-sched").is_some();
        if pebble && !passes {
            return Err(NEEDS_OPT.into());
        }
        Ok(Opt {
            passes,
            pebble,
            sched,
        })
    }

    #[doc = "Do the passes of `--opt` run?"]
    pub fn on(self) -> bool {
        self.passes
    }

    #[doc = "Does any rewrite pass (`--opt`, `--opt-pebble`, or `--opt-sched`) run?"]
    pub fn any(self) -> bool {
        self.passes || self.pebble || self.sched
    }
}

impl From<bool> for Opt {
    fn from(passes: bool) -> Opt {
        Opt {
            passes,
            pebble: false,
            sched: false,
        }
    }
}

pub(crate) type Gate = Option<(String, Vec<Budget>)>;

pub(crate) struct Pebble {
    file: String,
    params: Option<String>,
    zero: Vec<u32>,
    id: String,
    budgets: Vec<Budget>,
}

fn zero_word(t: &Term) -> Option<&str> {
    let Term::Bin(BinOp::Eq, a, b) = t else {
        return None;
    };
    match (a.as_ref(), b.as_ref()) {
        (Term::Var(x), Term::Lit(0)) | (Term::Lit(0), Term::Var(x)) => Some(x),
        _ => None,
    }
}

impl Pebble {
    pub(crate) fn new(
        opt: Opt,
        file: &str,
        params: Option<&str>,
        (src, c): (&str, &Contracted),
        m: &Module,
    ) -> Option<Pebble> {
        if !opt.pebble {
            return None;
        }
        let s = c.main_subject();
        let words: Vec<&str> = (s.clauses.iter())
            .filter(|cl| cl.side == Side::Requires)
            .filter_map(|cl| zero_word(&cl.term))
            .collect();
        let zero = (m.vars.iter().enumerate())
            .map(
                |(i, v)| match s.zero.contains(&i) || words.contains(&v.as_str()) {
                    true => u32::MAX,
                    false => 0,
                },
            )
            .collect();
        let budgets = match c.budgets.is_empty() {
            true => Vec::new(),
            false => {
                let costed = Costed::new(file.to_owned(), m.clone(), None);
                crate::source_budget::read_contracted(file, src, c, &costed)
            }
        };
        Some(Pebble {
            file: file.to_owned(),
            params: params.map(str::to_owned),
            zero,
            id: file.to_owned(),
            budgets,
        })
    }

    pub(crate) fn gated(self, gate: Gate) -> Pebble {
        match gate {
            Some((id, budgets)) => Pebble {
                id,
                budgets,
                ..self
            },
            None => self,
        }
    }

    fn within_budgets(&self, m: &Module) -> Result<(), String> {
        if self.budgets.is_empty() {
            return Ok(());
        }
        let costed = Costed::new(self.id.clone(), m.clone(), None);
        let notes = energy_budget::check(&costed, &self.budgets)?;
        match notes.iter().find(|n| n.error) {
            Some(n) => Err(format!("it breaks a declared budget: {}", n.human())),
            None => Ok(()),
        }
    }

    fn prices(&self) -> Result<Vec<PebbleCost>, Exit> {
        let params = match &self.params {
            Some(p) => Some(p.clone()),
            None => {
                let manifest = crate::project::configuration(&self.file)?;
                crate::project::defaults(manifest.as_ref(), None, |m| m.energy.params.as_ref())
                    .map_err(|e| fail(Exit::Usage, e))?
            }
        };
        let (set, _) = crate::profile_energy::params(&EnergyOpts {
            params,
            cmos_ops: None,
            cmos_rv32: None,
        })?;
        let points = calibrated::points(&set)
            .map_err(|e| fail(Exit::Usage, format!("--opt-pebble: {e}")))?;
        Ok(points.into_iter().map(|p| p.cost).collect())
    }

    pub(crate) fn step(&self, m: Module) -> Result<(Module, bool), Exit> {
        let prices = self.prices()?;
        let z3 = Z3::from_env();
        let out = pebble_step(&m, &self.zero, &prices, &mut |before, after| {
            let kept = self.within_budgets(after).and_then(|()| match &z3 {
                Ok(z3) => proves(z3, before, after, &self.zero),
                Err(why) => Err(format!(
                    "a burn needs its certificate, and there is no Z3 ({why})"
                )),
            });
            if let Err(why) = &kept {
                warn!("recant: warning: --opt-pebble: no burn: {why}");
            }
            kept.is_ok()
        });
        let burned = out != m;
        Ok((out, burned))
    }

    pub(crate) fn admits(&self, vars: &[String], store: &[u32]) -> Result<(), Exit> {
        let broken: Vec<String> = (self.zero.iter().zip(store).zip(vars))
            .filter(|((z, w), _)| *z & *w != 0)
            .map(|((_, w), v)| format!("`{v}` is {w}"))
            .collect();
        match broken.is_empty() {
            true => Ok(()),
            false => Err(fail(
                Exit::Usage,
                format!(
                    "--opt-pebble: the start store breaks main's entry contract, which the burns assume ({}); start those words at 0, or run without --opt-pebble",
                    broken.join(", ")
                ),
            )),
        }
    }
}

fn plain(es: &[wf::WfError]) -> String {
    let es: Vec<String> = es.iter().map(ToString::to_string).collect();
    es.join("; ")
}

fn proves(z3: &Z3, before: &Module, after: &Module, zero: &[u32]) -> Result<(), String> {
    let a = wf::check(before).map_err(|e| plain(&e))?;
    let b = wf::check(after).map_err(|e| plain(&e))?;
    let c = forward_equiv(&a, &b, zero, "--opt-pebble").map_err(|e| e.to_string())?;
    match cert::prove_in(z3, &Cache::standard(), &c, RLIMIT)?.outcome {
        Outcome::Proved => Ok(()),
        Outcome::Refuted(_) => Err(
            "its certificate is refuted: a start that meets main's entry contract ends otherwise"
                .into(),
        ),
        Outcome::Vacuous => Err("no start meets main's entry contract".into()),
        Outcome::Unknown(_) => Err(format!(
            "its certificate is not decided within the resource limit {RLIMIT}"
        )),
    }
}

pub(crate) fn stepped(
    pebble: Option<&Pebble>,
    sched: bool,
    m: Module,
) -> Result<(Module, bool), Exit> {
    let (m, burned) = match pebble {
        Some(p) => p.step(m)?,
        None => (m, false),
    };
    Ok((crate::opt_sched::apply(sched, m), burned))
}

pub(crate) fn optimized(opt: Opt, pebble: Option<&Pebble>, raw: Module) -> Result<Module, Exit> {
    let m = match opt.on() {
        true => crate::certify::optimized(&raw),
        false => raw,
    };
    Ok(stepped(pebble, opt.sched, m)?.0)
}
