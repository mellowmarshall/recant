//! Procedure contracts (#33 slices 1 to 3, issues #916, #946 and #957;
//! spec/lang/README.md, Contracts): `requires e` and `ensures e` clauses
//! between a procedure's header and its body.
//!
//! The reader (`crate::contracts_read`) reads each clause with the
//! procedure's parameters in scope into a [`Term`] and checks it
//! (`R-WF-021` to `R-WF-024`), then **erases**
//! it: the [`Program`] that [`crate::parse`] gives has no trace of the
//! clauses, so its core terms, R-MIR, PISA-T and energy are those of the
//! same program written without them. [`parse`] gives the program and its
//! contracts, for the prover (recant-smt `spec_cert`), and
//! [`Contracted::subject`] the program each contract is about.
//!
//! - A `requires` clause is read on the entry state, an `ensures` clause on
//!   the exit state; `old(x)` (ensures only) reads `x` at entry. `m[e]`
//!   reads data-memory word `e` of the clause's state. A clause holds when
//!   its word is not zero (core.bend `truth`), and the operators are
//!   core.bend's (`eval`). `a[e]` reads element `e` of the array `a`
//!   (data-memory word `base + e` of its [`Region`]), defined only for `e`
//!   below its length; `old(a[e])` reads it, `e` included, at entry.
//! - **Subject.** A procedure without parameters is proved in the program
//!   itself, as `main`. A parameterized procedure is proved once, on its
//!   template ([`crate::contracts_template`]): its body with a store word
//!   for each parameter word (a scalar parameter, or each field of a struct
//!   parameter), each call with arguments specialized as the compiler
//!   specializes it, and the specialized callees run, not assumed; L2
//!   disjoint aliasing makes every call site a renaming of it. An array
//!   parameter is a fresh region of data memory past every other array;
//!   array statements are lowered with their bounds checks and proved
//!   against a free data memory.
//! - **Zero slots.** The subject presumes zero at entry exactly the slots
//!   of the procedures it runs ([`crate::contracts_template::entry_zero`]).
//! - **Loop specifications** (#1102). `from a invariant i decreases v do
//!   ...`: each `from` loop's clauses ([`LoopSpec`]), read in the scope of
//!   the loop (its enclosing `local` and `for` words too) and erased like a
//!   clause. The subject carries them per procedure, per loop
//!   ([`Subject::loops`], [`crate::loop_spec`]), renamed as the compiler
//!   specializes each body. A procedure with an annotated loop has a
//!   contract even with no clause.

use crate::ast::{BinOp, Name, Procedure, Program, ShiftOp, Stmt};
use crate::attrs::ProcBudget;
use crate::check::{MAIN, check};
use crate::contracts_template::entry_zero;
use crate::diag::Diagnostic;
use crate::loop_spec::{Loops, aligned};
use crate::span::Span;
use std::collections::HashMap;
use std::path::Path;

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
    pub(crate) fn renamed(&self, env: &HashMap<String, String>) -> LoopSpec {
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

/// A parameterized procedure's template ([`crate::contracts_template`]).
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Template {
    /// The fresh store words of its parameter words, in parameter order.
    pub(crate) words: Vec<Name>,
    /// Each parameter word (`a`, `s.f`) and array to its store word or
    /// region.
    pub(crate) env: HashMap<String, String>,
    /// The regions of its array parameters, in parameter order.
    pub(crate) arrays: Vec<Region>,
    /// The specialized body.
    pub(crate) body: Vec<Stmt>,
    /// The specialized callees the body calls.
    pub(crate) procs: Vec<Procedure>,
    /// The loop specs of the body (as `main`) and of each callee.
    pub(crate) loops: Loops,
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
    /// [`crate::contracts_template::build`]).
    pub(crate) template: Result<Option<Template>, String>,
}

/// What one reading finds: the declared store words (before the slots),
/// the contracts, the procedures under `#[deny(thermodynamic_loss)]` and
/// the `#[budget(...)]` limits ([`crate::attrs`]).
#[derive(Debug, Default)]
pub(crate) struct Found {
    pub(crate) borrows: crate::borrow::Borrows,
    pub(crate) declared: usize,
    pub(crate) enum_tags: Vec<(usize, u32)>,
    pub(crate) arrays: Vec<Region>,
    pub(crate) list: Vec<Contract>,
    pub(crate) denied: Vec<Name>,
    pub(crate) budgets: Vec<ProcBudget>,
    pub(crate) origins: HashMap<String, String>,
    pub(crate) loops: Loops,
}

/// A checked program and its contracts.
#[derive(Clone, Debug)]
pub struct Contracted {
    /// The program, contracts erased (what [`crate::parse`] gives).
    pub program: Program,
    #[doc = "The root module's declared or default edition."]
    pub edition: &'static str,
    /// The contracts, in procedure order.
    pub contracts: Vec<Contract>,
    /// The procedures under `#[deny(thermodynamic_loss)]`, in source
    /// order ([`crate::attrs`]).
    pub denied: Vec<Name>,
    /// The `#[budget(...)]` limits of each procedure, in source order
    /// ([`crate::attrs`]); an imported procedure's limits are at its `import`.
    pub budgets: Vec<ProcBudget>,
    /// Each specialized core procedure name mapped to its source procedure name.
    pub origins: HashMap<String, String>,
    borrows: crate::borrow::Borrows,
    declared: usize,
    enum_tags: Vec<(usize, u32)>,
    arrays: Vec<Region>,
    loops: Loops,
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

/// Parse and check `src`, keeping its contracts: [`crate::parse_checked`]
/// and what it erases.
pub fn parse(src: &str) -> Result<Contracted, Vec<Diagnostic>> {
    let (program, found, edition) = crate::parse::parse_contracted(src)?;
    check(&program)?;
    Ok(Contracted {
        program,
        edition,
        contracts: found.list,
        denied: found.denied,
        budgets: found.budgets,
        origins: found.origins,
        borrows: found.borrows,
        declared: found.declared,
        enum_tags: found.enum_tags,
        arrays: found.arrays,
        loops: found.loops,
    })
}

/// Parse and check `src` as the file at `path` (resolving project imports),
/// keeping its contracts and attributes.
pub fn parse_file(path: &Path, src: &str) -> Result<Contracted, Vec<Diagnostic>> {
    parse_file_with(path, src, &|path| std::fs::read_to_string(path))
}

/// Parse and check a file, reading imported text through the supplied reader.
/// Import paths and manifests are resolved on disk. Editors can supply open
/// buffers at the resolved paths.
pub fn parse_file_with(
    path: &Path,
    src: &str,
    read: &(dyn Fn(&Path) -> std::io::Result<String> + Sync),
) -> Result<Contracted, Vec<Diagnostic>> {
    let (program, found, edition) = crate::parse::parse_file_with(path, src, read)?;
    check(&program)?;
    Ok(Contracted {
        program,
        edition,
        contracts: found.list,
        denied: found.denied,
        budgets: found.budgets,
        origins: found.origins,
        borrows: found.borrows,
        declared: found.declared,
        enum_tags: found.enum_tags,
        arrays: found.arrays,
        loops: found.loops,
    })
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

    pub(crate) fn renamed(&self, env: &HashMap<String, String>) -> Term {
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
