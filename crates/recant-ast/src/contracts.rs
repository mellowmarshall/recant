#![doc = "Core procedure contracts, subjects, budgets and loop specifications."]
use crate::ast::{BinOp, Name, Procedure, Program, ShiftOp, Stmt};
use crate::check::MAIN;
use crate::contract_entry::{aligned, entry_zero};
use crate::span::Span;
use std::collections::HashMap;

/// A contract word (an expression of core.bend `Exp`, with `old` and
/// memory reads).
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Term {
    /// A literal (a `const` is its value).
    Lit(u32),
    /// A store word on the clause's state.
    Var(String),
    /// `old(x)`: a store word on the entry state.
    Old(String),
    /// `m[e]`: a data-memory word on the clause's state.
    Mem(Box<Term>),
    /// `a[e]`: an element of an array on the clause's state.
    Elem(String, Box<Term>),
    /// `old(a[e])`: an element of an array, its index too, on the entry
    /// state.
    OldElem(String, Box<Term>),
    /// `a op b`.
    Bin(BinOp, Box<Term>, Box<Term>),
    /// `!a`.
    Not(Box<Term>),
    /// `a << k`, `a >> k`.
    Shift(ShiftOp, Box<Term>, u32),
}

/// The data memory `m[base .. base + len]` of an array.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Region {
    /// The array.
    pub name: String,
    /// Its first word.
    pub base: u32,
    /// Its length.
    pub len: u32,
}

/// The declared data memory of `arrays`: the words up to the end of the
/// last one, 0 with no arrays.
pub fn declared_words(arrays: &[Region]) -> u32 {
    (arrays.iter())
        .map(|r| r.base.saturating_add(r.len))
        .max()
        .unwrap_or(0)
}

/// The state a clause is read on.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Side {
    /// `requires`: the entry state.
    Requires,
    /// `ensures`: the exit state (`old` reads the entry state).
    Ensures,
}

/// One clause.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Clause {
    /// `requires` or `ensures`.
    pub side: Side,
    /// Its condition.
    pub term: Term,
    /// The condition's source text.
    pub span: Span,
}

/// The specification of one `from` loop (spec/lang/README.md, Loop
/// specifications): its `invariant` clauses, conjoined, and its
/// `decreases` word, each read on the state at the loop's head (`old` on
/// the procedure's entry state). A loop with neither has no spec.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct LoopSpec {
    /// The `invariant` clauses, in source order.
    pub invariants: Vec<Term>,
    #[doc = "Source spans of the invariant expressions, in the same order."]
    pub invariant_spans: Vec<Span>,
    /// The `decreases` word.
    pub decreases: Option<Term>,
    #[doc = "Source span of the decreases expression."]
    pub decreases_span: Option<Span>,
    #[doc = "Source spans of the from assertion and until condition, in that order."]
    pub guards: [Span; 2],
    /// The slots of the `local`, `for` and `let` words scoped inside the
    /// loop's body and return part: each is opened and closed there, so
    /// it is back to its head value on every return (the prover keeps it,
    /// and shows it).
    pub scoped: Vec<String>,
    /// The loop's source text.
    pub span: Span,
}

impl LoopSpec {
    /// The spec with each word and array renamed by `env`.
    pub fn renamed(&self, env: &HashMap<String, String>) -> LoopSpec {
        LoopSpec {
            invariants: self.invariants.iter().map(|t| t.renamed(env)).collect(),
            decreases: self.decreases.as_ref().map(|t| t.renamed(env)),
            invariant_spans: self.invariant_spans.clone(),
            decreases_span: self.decreases_span,
            guards: self.guards,
            scoped: self.scoped.clone(),
            span: self.span,
        }
    }
}

/// A parameterized procedure's template (`recant_syntax::contracts_template`).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Template {
    /// The fresh store words of its parameter words, in parameter order.
    pub words: Vec<Name>,
    /// Each parameter word (`a`, `s.f`) and array to its store word or
    /// region.
    pub env: HashMap<String, String>,
    /// The regions of its array parameters, in parameter order.
    pub arrays: Vec<Region>,
    /// The specialized body.
    pub body: Vec<Stmt>,
    /// The specialized callees the body calls.
    pub procs: Vec<Procedure>,
    /// The loop specs of the body (as `main`) and of each callee.
    pub loops: Loops,
}

/// The contract of one procedure.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Contract {
    /// The procedure.
    pub proc: Name,
    /// Its clauses, in source order.
    pub clauses: Vec<Clause>,
    /// `None` for a procedure without parameters; why a template is not
    /// proved (set once the program expands,
    /// `recant_syntax::contracts_template::build`).
    pub template: Result<Option<Template>, String>,
}

/// A checked program and its contracts.
#[derive(Clone, Debug)]
pub struct Contracted {
    /// The program, contracts erased (what `recant_syntax::parse` gives).
    pub program: Program,
    #[doc = "The root module's declared or default edition."]
    pub edition: &'static str,
    /// The contracts, in procedure order.
    pub contracts: Vec<Contract>,
    /// The procedures under `#[deny(thermodynamic_loss)]`, in source
    /// order (`recant_syntax::attrs`).
    pub denied: Vec<Name>,
    /// The `#[budget(...)]` limits of each procedure, in source order
    /// (`recant_syntax::attrs`); an imported procedure's limits are at its `import`.
    pub budgets: Vec<ProcBudget>,
    /// Each specialized core procedure name mapped to its source procedure name.
    pub origins: HashMap<String, String>,
    #[doc = "The read-only words borrowed by each procedure."]
    pub borrows: HashMap<String, Vec<String>>,
    #[doc = "The number of declared store words."]
    pub declared: usize,
    #[doc = "The store indices and variant counts of enum tags."]
    pub enum_tags: Vec<(usize, u32)>,
    #[doc = "The declared array regions."]
    pub arrays: Vec<Region>,
    #[doc = "The loop specifications by procedure."]
    pub loops: Loops,
}

/// The program a contract is about: the procedure as `main`.
#[derive(Clone, Debug)]
pub struct Subject {
    /// The program; its last store words are the parameter words.
    pub program: Program,
    /// The store words that are slots (README.md, Derived forms) of the
    /// procedures the subject runs: zero at the procedure's entry.
    pub zero: Vec<usize>,
    /// The clauses, naming the program's store words and arrays.
    pub clauses: Vec<Clause>,
    /// The arrays, declared then parameters, in data-memory order.
    pub arrays: Vec<Region>,
    /// The loop specs: for each procedure of `program.procs`, in order,
    /// one entry per `from` loop of its body, in the order core terms
    /// number their forms (a loop before the loops inside it); `None` for a
    /// loop without a spec.
    pub loops: Vec<Vec<Option<LoopSpec>>>,
}

impl Contracted {
    #[doc = "The specialized procedures and the store words they borrow read-only."]
    pub fn borrows(&self) -> &HashMap<String, Vec<String>> {
        &self.borrows
    }

    #[doc = "The store indices and variant counts of declared enum tags."]
    pub fn enum_tags(&self) -> &[(usize, u32)] {
        &self.enum_tags
    }

    #[doc = "The entry point, its clauses, arrays and required zero scope slots."]
    pub fn main_subject(&self) -> Subject {
        Subject {
            program: self.program.clone(),
            zero: entry_zero(
                &self.program,
                self.declared..self.program.vars.len(),
                Some(MAIN),
            ),
            clauses: self
                .contracts
                .iter()
                .filter(|c| c.proc.text == MAIN)
                .flat_map(|c| c.clauses.clone())
                .collect(),
            arrays: self.arrays.clone(),
            loops: aligned(&self.program, &self.loops),
        }
    }

    /// The subject of `c` (module documentation), or why it has none.
    pub fn subject(&self, c: &Contract) -> Result<Subject, String> {
        let slots = self.declared..self.program.vars.len();
        let Some(t) = c.template.clone()? else {
            let body = (self.program.procs.iter())
                .find(|q| q.name.text == c.proc.text)
                .ok_or_else(|| format!("no procedure `{}`", c.proc.text))?
                .body
                .clone();
            let program = self.with_main(body, Vec::new(), Vec::new());
            let mut table = self.loops.clone();
            let own = self.loops.get(&c.proc.text).cloned().unwrap_or_default();
            table.insert(MAIN.to_string(), own);
            return Ok(Subject {
                zero: entry_zero(&program, slots, Some(&c.proc.text)),
                loops: aligned(&program, &table),
                program,
                clauses: c.clauses.clone(),
                arrays: self.arrays.clone(),
            });
        };
        let clauses = (c.clauses.iter())
            .map(|cl| Clause {
                term: cl.term.renamed(&t.env),
                ..cl.clone()
            })
            .collect();
        let program = self.with_main(t.body, t.words, t.procs);
        let mut table = self.loops.clone();
        table.extend(t.loops);
        Ok(Subject {
            zero: entry_zero(&program, slots, None),
            loops: aligned(&program, &table),
            program,
            clauses,
            arrays: [self.arrays.clone(), t.arrays].concat(),
        })
    }

    /// The program with `body` as `main`, `extra` store words after the
    /// program's and the procedures `callees` before `main`.
    fn with_main(&self, body: Vec<Stmt>, extra: Vec<Name>, callees: Vec<Procedure>) -> Program {
        let mut vars = self.program.vars.clone();
        vars.extend(extra);
        let main = Name {
            text: MAIN.to_string(),
            span: Span::default(),
        };
        let mut procs: Vec<Procedure> = (self.program.procs.iter())
            .filter(|q| q.name.text != MAIN)
            .cloned()
            .collect();
        procs.extend(callees);
        procs.push(Procedure {
            name: main,
            body,
            span: Span::default(),
        });
        Program {
            vars,
            procs,
            span: self.program.span,
        }
    }
}

/// A store and data memory, concretely: what [`Clause::holds`] reads.
#[derive(Clone, Copy, Debug)]
pub struct Words<'a> {
    /// The store's names, in order.
    pub names: &'a [Name],
    /// The store's words.
    pub words: &'a [u32],
    /// The data memory.
    pub mem: &'a [u32],
    /// The arrays in it.
    pub arrays: &'a [Region],
}

impl Words<'_> {
    fn word(&self, x: &str) -> Option<u32> {
        let i = self.names.iter().position(|n| n.text == x)?;
        self.words.get(i).copied()
    }

    fn elem(&self, a: &str, i: u32) -> Option<u32> {
        let r = self.arrays.iter().find(|r| r.name == a)?;
        let at = r.base.checked_add(i).filter(|_| i < r.len)?;
        self.mem.get(usize::try_from(at).ok()?).copied()
    }
}

impl Clause {
    /// Whether the clause holds on a run from `entry` to `exit` (`None`
    /// when it reads a word or memory address the states have not).
    pub fn holds(&self, entry: &Words, exit: &Words) -> Option<bool> {
        let now = match self.side {
            Side::Requires => entry,
            Side::Ensures => exit,
        };
        self.term.value(now, entry).map(|v| v != 0)
    }
}

impl Term {
    /// The word on `now`, `old` reading `entry` (core.bend `eval`).
    pub fn value(&self, now: &Words, entry: &Words) -> Option<u32> {
        let v = |t: &Term| t.value(now, entry);
        Some(match self {
            Term::Lit(w) => *w,
            Term::Var(x) => now.word(x)?,
            Term::Old(x) => entry.word(x)?,
            Term::Mem(a) => *now.mem.get(usize::try_from(v(a)?).ok()?)?,
            Term::Elem(a, i) => now.elem(a, v(i)?)?,
            Term::OldElem(a, i) => entry.elem(a, i.value(entry, entry)?)?,
            Term::Bin(op, a, b) => {
                let (a, b) = (v(a)?, v(b)?);
                return op.word(a, b);
            }
            Term::Not(a) => u32::from(v(a)? == 0),
            Term::Shift(ShiftOp::Left, a, k) => v(a)?.checked_shl(*k).unwrap_or(0),
            Term::Shift(ShiftOp::Right, a, k) => v(a)?.checked_shr(*k).unwrap_or(0),
        })
    }

    #[doc = "The term with names replaced by the environment."]
    pub fn renamed(&self, env: &HashMap<String, String>) -> Term {
        let r = |t: &Term| Box::new(t.renamed(env));
        let name = |x: &String| env.get(x).unwrap_or(x).clone();
        match self {
            Term::Lit(w) => Term::Lit(*w),
            Term::Var(x) => Term::Var(name(x)),
            Term::Old(x) => Term::Old(name(x)),
            Term::Mem(a) => Term::Mem(r(a)),
            Term::Elem(a, i) => Term::Elem(name(a), r(i)),
            Term::OldElem(a, i) => Term::OldElem(name(a), r(i)),
            Term::Bin(op, a, b) => Term::Bin(*op, r(a), r(b)),
            Term::Not(a) => Term::Not(r(a)),
            Term::Shift(op, a, k) => Term::Shift(*op, r(a), *k),
        }
    }
}

/// The classes a budget limits: recant_mir::cost::CLASSES, in its order
/// (recant-cli pins the two equal).
pub const BUDGET_CLASSES: [&str; 7] = [
    "data",
    "erased_bits",
    "fanouts",
    "parks",
    "memory",
    "control",
    "io",
];

/// One `CLASS <= N` of a `#[budget(...)]`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct BudgetLimit {
    /// The class, one of [`BUDGET_CLASSES`].
    pub class: String,
    /// N, resolved.
    pub limit: u64,
    /// `CLASS <= N` in the source (an imported procedure's: its `import`).
    pub span: Span,
}

/// The budget of one procedure: the limits of its `#[budget(...)]`
/// attributes, in source order.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ProcBudget {
    /// The procedure, at its name.
    pub proc: Name,
    /// Its limits.
    pub limits: Vec<BudgetLimit>,
}

#[doc = "Loop specifications in pre-order, indexed by procedure name."]
pub type Loops = std::collections::BTreeMap<String, Vec<Option<LoopSpec>>>;
