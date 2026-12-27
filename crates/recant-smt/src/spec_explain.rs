use crate::cert_cache::Cache;
use crate::core_exec::Out;
use crate::machine::Code;
use crate::model::{Response, Val, responses};
use crate::smtlib::{Sort, app, lit, not};
use crate::solver::{LONG_RLIMIT, Z3};
use crate::spec_cert::build;
use recant_ast::contracts::{LoopSpec, Subject};
use recant_ast::span::Span;
use std::collections::BTreeMap;

#[doc = "Concrete words of a specification state."]
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Store {
    #[doc = "Variable words in subject order."]
    pub words: Vec<u32>,
    #[doc = "Data memory in address order, if present."]
    pub memory: Option<Vec<u32>>,
}

#[doc = "The obligation that failed."]
#[derive(Clone, Copy, Debug)]
pub enum Phase<'a> {
    #[doc = "The first arrival at a loop head."]
    Entry(&'a LoopSpec),
    #[doc = "Execution from an assumed loop head up to the until condition."]
    Body(&'a LoopSpec),
    #[doc = "Execution from an assumed loop head through a return to the head."]
    Back(&'a LoopSpec),
    #[doc = "The contract after summarizing its loops."]
    Exit,
}

#[doc = "A counterexample to an unbounded proof obligation."]
#[derive(Debug)]
pub struct Inductive<'a> {
    #[doc = "The failed obligation."]
    pub phase: Phase<'a>,
    #[doc = "The original entry state used by old expressions."]
    pub entry: Store,
    #[doc = "The obligation's start state."]
    pub start: Store,
    #[doc = "The obligation's end state, if it did not stop."]
    pub end: Option<Store>,
    #[doc = "The runtime stop code and location of a failed guard, if known."]
    pub stop: Option<(Code, Option<Span>)>,
    #[doc = "Whether the back edge preserved park flags and scoped slots."]
    pub stable: bool,
}

#[doc = "The evidence available for a refuted contract."]
#[derive(Debug)]
pub enum Witness<'a> {
    #[doc = "A concrete entry store and the replay's fuel and budget."]
    Replay(Store, (u32, u32)),
    #[doc = "A failed obligation with its model states."]
    Induction(Inductive<'a>),
}

pub(crate) enum Evidence<'a> {
    Replay((u32, u32)),
    Induction(Vec<Obligation<'a>>),
}

pub(crate) struct Obligation<'a> {
    pub(crate) holds: String,
    pub(crate) phase: Phase<'a>,
    pub(crate) start: Option<Out>,
    pub(crate) end: Out,
    pub(crate) guard: Option<(String, String, Span)>,
    pub(crate) stability: Option<String>,
}

#[doc = "Read the original entry model for a refutation or find its failed inductive obligation."]
pub fn witness<'a>(
    z3: &Z3,
    sub: &'a Subject,
    name: &str,
    fuel: Option<(u32, u32)>,
    memory: Option<u32>,
    values: &[(String, Val)],
) -> Result<Witness<'a>, String> {
    let (cert, evidence) = build(sub, name, fuel, memory, true).map_err(|e| e.to_string())?;
    let entry = entry_names(sub.program.vars.len(), memory);
    match evidence {
        Evidence::Replay(fuel) => {
            let model = Model::new(values.iter().map(|(name, value)| (name.as_str(), *value)));
            Ok(Witness::Replay(entry.read(&model)?, fuel))
        }
        Evidence::Induction(obligations) => {
            let exact = cert
                .query
                .rsplit_once("(reset)\n")
                .ok_or("no exact query")?
                .1;
            let script = exact
                .strip_suffix("(check-sat)\n")
                .ok_or("no exact check")?;
            find_obligation(z3, script, &obligations, &entry, memory).map(Witness::Induction)
        }
    }
}

struct StateNames {
    words: Vec<String>,
    memory: Option<Vec<String>>,
}

fn entry_names(words: usize, memory: Option<u32>) -> StateNames {
    StateNames {
        words: (0..words).map(|i| format!("x{i}")).collect(),
        memory: memory.map(|n| (0..n).map(|i| format!("mw{i}")).collect()),
    }
}

impl StateNames {
    fn read(&self, model: &Model<'_>) -> Result<Store, String> {
        let words = |ns: &[String]| ns.iter().map(|n| model.word(n)).collect();
        Ok(Store {
            words: words(&self.words)?,
            memory: self.memory.as_deref().map(words).transpose()?,
        })
    }
}

struct Model<'a>(BTreeMap<&'a str, Val>);

impl<'a> Model<'a> {
    fn new(values: impl IntoIterator<Item = (&'a str, Val)>) -> Self {
        Self(values.into_iter().collect())
    }

    fn word(&self, name: &str) -> Result<u32, String> {
        match self.0.get(name) {
            Some(Val::Bv(n)) if let Ok(w) = u32::try_from(*n) => Ok(w),
            _ => Err(format!("Z3 did not give a 32-bit word for {name}")),
        }
    }

    fn flag(&self, name: &str) -> Result<bool, String> {
        match self.0.get(name) {
            Some(Val::Bool(b)) => Ok(*b),
            _ => Err(format!("Z3 did not give a Boolean for {name}")),
        }
    }

    fn code(&self, name: &str) -> Result<Code, String> {
        Code::of(u64::from(self.word(name)?)).ok_or_else(|| format!("invalid stop code for {name}"))
    }
}

struct Query<'a> {
    script: &'a str,
    definitions: String,
    names: Vec<String>,
}

impl<'a> Query<'a> {
    fn new(script: &'a str) -> Self {
        Self {
            script,
            definitions: String::new(),
            names: Vec::new(),
        }
    }

    fn project(&mut self, sort: Sort, term: &str) -> String {
        use std::fmt::Write;
        let name = format!("explain_{}", self.names.len());
        let sort = match sort {
            Sort::Bool => "Bool",
            Sort::Bv(3) => "(_ BitVec 3)",
            Sort::Bv(32) => "(_ BitVec 32)",
            _ => unreachable!("the model projects only words, flags and stop codes"),
        };
        let _ = writeln!(self.definitions, "(define-fun {name} () {sort} {term})");
        self.names.push(name.clone());
        name
    }

    fn state(&mut self, state: &Out, memory: Option<u32>) -> StateNames {
        StateNames {
            words: state
                .store
                .iter()
                .map(|w| self.project(Sort::Bv(32), w))
                .collect(),
            memory: state.mem.as_ref().zip(memory).map(|(m, n)| {
                (0..n)
                    .map(|i| {
                        let term = app("select", &[&m.array, &lit(32, u64::from(i))]);
                        self.project(Sort::Bv(32), &term)
                    })
                    .collect()
            }),
        }
    }

    fn ask(&self, z3: &Z3, assertion: &str) -> Result<Vec<(String, Val)>, String> {
        let script = format!(
            "{}{}(assert {assertion})\n(check-sat)\n(get-value ({}))\n",
            self.script,
            self.definitions,
            self.names.join(" ")
        );
        if script.len() > crate::smtlib::MAX_QUERY_BYTES {
            return Err("the explanation exceeds the solver query size limit".into());
        }
        let answer = Cache::standard().output(z3, &script, LONG_RLIMIT)?;
        let mut read = responses(&answer.stdout)?.into_iter();
        match (read.next(), read.next(), read.next()) {
            (Some(Response::Status(status)), Some(Response::Values(values)), None)
                if status == "sat" =>
            {
                Ok(values)
            }
            _ => Err("Z3 did not give values for a refuted obligation".into()),
        }
    }
}

fn find_obligation<'a>(
    z3: &Z3,
    script: &str,
    obligations: &[Obligation<'a>],
    entry: &StateNames,
    memory: Option<u32>,
) -> Result<Inductive<'a>, String> {
    let mut query = Query::new(script);
    let names: Vec<_> = obligations
        .iter()
        .map(|o| query.project(Sort::Bool, &o.holds))
        .collect();
    let values = query.ask(z3, "true")?;
    let model = Model::new(values.iter().map(|(n, v)| (n.as_str(), *v)));
    for (name, o) in names.iter().zip(obligations) {
        if !model.flag(name)? {
            return read_obligation(z3, script, o, entry, memory);
        }
    }
    Err("Z3 did not identify a failed obligation".into())
}

fn read_obligation<'a>(
    z3: &Z3,
    script: &str,
    o: &Obligation<'a>,
    entry: &StateNames,
    memory: Option<u32>,
) -> Result<Inductive<'a>, String> {
    let mut q = Query::new(script);
    q.names.extend(
        entry
            .words
            .iter()
            .chain(entry.memory.iter().flatten())
            .cloned(),
    );
    let start = o.start.as_ref().map(|s| q.state(s, memory));
    let end = q.state(&o.end, memory);
    let ok = q.project(Sort::Bool, &o.end.ok);
    let code = q.project(crate::machine::CODE, &o.end.stop);
    let guard = o.guard.as_ref().map(|(pass, code, span)| {
        (
            q.project(Sort::Bool, pass),
            q.project(crate::machine::CODE, code),
            *span,
        )
    });
    let stable = o.stability.as_ref().map(|s| q.project(Sort::Bool, s));
    let values = q.ask(z3, &not(&o.holds))?;
    let model = Model::new(values.iter().map(|(n, v)| (n.as_str(), *v)));
    let stop = if !model.flag(&ok)? {
        Some((model.code(&code)?, None))
    } else if let Some((pass, code, span)) = guard
        && !model.flag(&pass)?
    {
        Some((model.code(&code)?, Some(span)))
    } else {
        None
    };
    Ok(Inductive {
        phase: o.phase,
        start: start.as_ref().unwrap_or(entry).read(&model)?,
        entry: entry.read(&model)?,
        end: stop.is_none().then(|| end.read(&model)).transpose()?,
        stop,
        stable: stable.as_deref().map_or(Ok(true), |s| model.flag(s))?,
    })
}

#[cfg(test)]
mod tests;
