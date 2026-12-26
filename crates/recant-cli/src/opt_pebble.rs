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

#[doc = "How `--opt`, `--opt-pebble`, `--opt-park` and `--opt-sched` rewrite a program."]
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Opt {
    #[doc = "The passes of `--opt`."]
    pub passes: bool,
    /// Cost model used for target-specific extraction.
    pub target: Option<recant_mir::target::TargetArch>,
    #[doc = "The pebble step of `--opt-pebble` (requires `--opt`)."]
    pub pebble: bool,
    #[doc = "The Pass 2 idle-register parking pass of `--opt-park`."]
    pub park: bool,
    #[doc = "The Pass 3 reversible DAG scheduler of `--opt-sched`."]
    pub sched: bool,
}

impl Opt {
    pub(crate) fn of<'a>(get: &impl Fn(&str) -> Option<Option<&'a str>>) -> Result<Opt, String> {
        let passes = get("--opt").is_some();
        let pebble = get("--opt-pebble").is_some();
        let park = get("--opt-park").is_some();
        let sched = get("--opt-sched").is_some();
        if pebble && !passes {
            return Err(NEEDS_OPT.into());
        }
        let target = get("--target-arch")
            .flatten()
            .map(|raw| crate::target_arch::Arch::parse(raw, false))
            .transpose()?
            .map(crate::target_arch::Arch::model);
        if target.is_some() && !passes {
            return Err("--target-arch needs --opt for this command".into());
        }
        Ok(Opt {
            passes,
            target,
            pebble,
            park,
            sched,
        })
    }

    pub(crate) fn lowering(self) -> crate::target_arch::Lowering {
        crate::target_arch::Lowering {
            opt: self.passes,
            target: self.target,
            audit: false,
        }
    }

    #[doc = "Do the passes of `--opt` run?"]
    pub fn on(self) -> bool {
        self.passes
    }

    #[doc = "Does any rewrite pass (`--opt`, `--opt-pebble`, `--opt-park`, or `--opt-sched`) run?"]
    pub fn any(self) -> bool {
        self.passes || self.pebble || self.park || self.sched
    }
}

impl From<bool> for Opt {
    fn from(passes: bool) -> Opt {
        Opt {
            passes,
            target: None,
            pebble: false,
            park: false,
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

pub(crate) fn extract_zero(c: &Contracted, m: &Module) -> Vec<u32> {
    let s = c.main_subject();
    let words: Vec<&str> = (s.clauses.iter())
        .filter(|cl| cl.side == Side::Requires)
        .filter_map(|cl| zero_word(&cl.term))
        .collect();
    (m.vars.iter().enumerate())
        .map(
            |(i, v)| match s.zero.contains(&i) || words.contains(&v.as_str()) {
                true => u32::MAX,
                false => 0,
            },
        )
        .collect()
}

pub(crate) fn extract_budgets(file: &str, src: &str, c: &Contracted, m: &Module) -> Vec<Budget> {
    match c.budgets.is_empty() {
        true => Vec::new(),
        false => {
            let costed = Costed::new(file.to_owned(), m.clone(), None);
            crate::source_budget::read_contracted(file, src, c, &costed)
        }
    }
}

pub(crate) fn check_budgets(id: &str, budgets: &[Budget], m: &Module) -> Result<(), String> {
    if budgets.is_empty() {
        return Ok(());
    }
    let costed = Costed::new(id.to_owned(), m.clone(), None);
    let notes = energy_budget::check(&costed, budgets)?;
    match notes.iter().find(|n| n.error) {
        Some(n) => Err(format!("it breaks a declared budget: {}", n.human())),
        None => Ok(()),
    }
}

pub(crate) fn check_admits(
    zero: &[u32],
    vars: &[String],
    store: &[u32],
    flag: &str,
    assumed: &str,
) -> Result<(), Exit> {
    let broken: Vec<String> = (zero.iter().zip(store).zip(vars))
        .filter(|((z, w), _)| *z & *w != 0)
        .map(|((_, w), v)| format!("`{v}` is {w}"))
        .collect();
    match broken.is_empty() {
        true => Ok(()),
        false => Err(fail(
            Exit::Usage,
            format!(
                "{flag}: the start store breaks main's entry contract, which {assumed} assume ({}); start those words at 0, or run without {flag}",
                broken.join(", ")
            ),
        )),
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
        Some(Pebble {
            file: file.to_owned(),
            params: params.map(str::to_owned),
            zero: extract_zero(c, m),
            id: file.to_owned(),
            budgets: extract_budgets(file, src, c, m),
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
        check_budgets(&self.id, &self.budgets, m)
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
                Ok(z3) => proves(z3, before, after, &self.zero, "--opt-pebble"),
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
        check_admits(&self.zero, vars, store, "--opt-pebble", "the burns")
    }
}

fn plain(es: &[wf::WfError]) -> String {
    let es: Vec<String> = es.iter().map(ToString::to_string).collect();
    es.join("; ")
}

pub(crate) fn proves(
    z3: &Z3,
    before: &Module,
    after: &Module,
    zero: &[u32],
    label: &str,
) -> Result<(), String> {
    let a = wf::check(before).map_err(|e| plain(&e))?;
    let b = wf::check(after).map_err(|e| plain(&e))?;
    let c = forward_equiv(&a, &b, zero, label).map_err(|e| e.to_string())?;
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

pub(crate) struct StepOutcome {
    pub(crate) burned: bool,
    pub(crate) zero_parked: bool,
}

pub(crate) fn stepped(
    pebble: Option<&Pebble>,
    park: Option<&crate::opt_park::Park>,
    sched: bool,
    m: Module,
) -> Result<(Module, StepOutcome), Exit> {
    let (m, burned) = match pebble {
        Some(p) => p.step(m)?,
        None => (m, false),
    };
    let (m, zero_parked) = match park {
        Some(pk) => pk.step(m),
        None => (m, false),
    };
    Ok((
        crate::opt_sched::apply(sched, m),
        StepOutcome {
            burned,
            zero_parked,
        },
    ))
}

pub(crate) fn optimized(
    opt: Opt,
    pebble: Option<&Pebble>,
    park: Option<&crate::opt_park::Park>,
    raw: Module,
) -> Result<Module, Exit> {
    let m = opt.lowering().apply(raw)?;
    Ok(stepped(pebble, park, opt.sched, m)?.0)
}
