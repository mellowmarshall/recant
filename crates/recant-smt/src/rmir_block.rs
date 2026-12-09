//! One R-MIR block in QF_BV, for the simulation certificates
//! ([`crate::sim_invert`], [`crate::sim_backend`]): its head's assertion,
//! then its body and tail, from given words. A block is straight-line
//! code, so this is exact; the certificates cut every loop and every call
//! at block boundaries and call sites.
//!
//! The words and operators are those of [`crate::rmir`] (one definition,
//! `rmir_word`). A call is not inlined: a [`Calls`] gives its outcome,
//! which is how a certificate uses the callee's own relation (its entry
//! and exit) at each call site.
//!
//! [`Blocks::run`] is a run of words alone; [`Blocks::run_in`] runs in a
//! given state (`crate::rmir_state`: park flags and memory), and its
//! [`Ran::events`] are the block's stop events in run order.

use crate::machine::{Code, Event};
use crate::rmir::EncodeError;
use crate::rmir_state::Side;
use crate::rmir_word::{Known, Words, truth};
use crate::smtlib::{Script, Sort, eq, not};
use recant_mir::ir::{Block, Dir, Expr, Instr, Label, Link, Region, Value};
use std::collections::HashMap;

/// How a run enters a block.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Via {
    /// At the procedure's `begin`.
    Begin,
    /// By this label (a jump head).
    Label(Label),
    /// A conditional entry: the `Bool` that the run comes by `labels[0]`.
    First(String),
}

/// How a run leaves a block.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Exit {
    /// At the procedure's `end`.
    End,
    /// By this label.
    Jump(Label),
    /// By a conditional jump.
    Fork {
        /// The labels for a true and a false condition.
        labels: [Label; 2],
        /// The structure the jump belongs to.
        region: Region,
        /// The `Bool` that the run takes `labels[0]`.
        first: String,
    },
}

/// What a call does, as the certificate's [`Calls`] gives it.
#[derive(Clone, Debug)]
pub struct Called {
    /// The `Bool` that the callee's run ends.
    pub ok: String,
    /// The `Bool` that it stops with `SAssert`.
    pub assert: String,
    /// The callee's end words, one per store variable.
    pub results: Vec<String>,
    /// In a run with park flags and memory: the rest of its outcome.
    pub machine: Option<Outcome>,
}

/// The rest of a call's outcome in a run with park flags and memory.
#[derive(Clone, Debug)]
pub struct Outcome {
    /// When it stops, the reason's code.
    pub stop: String,
    /// The end park flags, one per store variable.
    pub parks: Vec<String>,
    /// The end memory's array.
    pub mem: Option<String>,
}

/// The outcome of each call a block makes, in order.
pub trait Calls {
    /// The outcome of `call` (`dir` forward) or `uncall` of procedure
    /// `proc` on the words `args.0`, with the flags `args.1` in the state
    /// `args.2` (its memory; a run of words alone has none).
    fn call(
        &mut self,
        s: &mut Script,
        dir: Dir,
        proc: usize,
        args: (&[String], &[String], &Side),
    ) -> Result<Called, EncodeError>;
}

/// A block's run from its head to its tail.
#[derive(Clone, Debug)]
pub struct Ran {
    /// Its calls, in order.
    pub calls: Vec<Called>,
    /// How it leaves.
    pub exit: Exit,
    /// The words its tail passes, in store order.
    pub words: Vec<String>,
    /// Its stop events in run order: each instruction's, each call's, and
    /// a parked read of its tail's condition ([`Blocks::run_in`]).
    pub events: Vec<Event>,
    /// The park flags its tail passes.
    pub parks: Vec<String>,
    /// The memory's array at its tail.
    pub mem: Option<String>,
    /// For each event, the state before the statement (or condition) it
    /// belongs to ([`Snap`]).
    pub before: Vec<Snap>,
    /// For each call, the index of its event.
    pub call_events: Vec<usize>,
    /// For each event, the index of the body statement it belongs to
    /// (`None`: the tail's condition).
    pub stmts: Vec<Option<usize>>,
}

/// The state of a run before a statement, a call or a condition, in store
/// order: each variable's word and flag, and the memory's array.
#[derive(Clone, Debug)]
pub struct Snap {
    /// The words.
    pub words: Vec<String>,
    /// The park flags.
    pub parks: Vec<String>,
    /// The memory's array.
    pub mem: Option<String>,
}

/// A stop event of a whole run ([`crate::rmir::Run::sites`]): the `Bool`
/// that the run stops there (on its path, not yet knowing whether an
/// earlier event stopped it), the code, and the state before the
/// statement it belongs to, in the positions of the procedure it runs in
/// (a callee's own, for a stop inside a callee).
#[derive(Clone, Debug)]
pub struct Site {
    /// The `Bool`.
    pub when: String,
    /// The code term.
    pub code: String,
    /// The state before its statement.
    pub before: Snap,
    /// A join's assertion: the join (`None` for every other site).
    pub join: Option<Join>,
}

/// The join of an assertion site ([`Site`]), so that `crate::backend_cert`
/// pairs it with that join's own come-from only: the code the run is in
/// (`None` for `main`; else the procedure and the direction the R-MIR run
/// takes it in) and the join's two labels.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Join {
    /// The procedure and direction, or `None` for `main`.
    pub proc: Option<(usize, Dir)>,
    /// The join's labels.
    pub labels: Vec<Label>,
}

/// The state of a run at `slots` (the live value of each position).
pub(crate) fn snap(env: &HashMap<Value, String>, side: &Side, slots: &[Value]) -> Snap {
    Snap {
        words: slots
            .iter()
            .map(|v| env.get(v).cloned().unwrap_or_default())
            .collect(),
        parks: slots.iter().map(|v| side.park(*v)).collect(),
        mem: side.mem.as_ref().map(|m| m.array.clone()),
    }
}

/// The values `e` reads.
pub(crate) fn reads(e: &Expr) -> Vec<Value> {
    let mut out = Vec::new();
    e.each_value(&mut |v| out.push(v));
    out
}

/// The values instruction `i` reads or writes (its consumed values and
/// those its expression reads).
pub(crate) fn touched(i: &Instr) -> Vec<Value> {
    let mut out = Vec::new();
    match i {
        Instr::Update { src, e, .. } => {
            out = reads(e);
            out.push(*src);
        }
        Instr::Mem { src, addr, .. } => {
            out = reads(addr);
            out.push(*src);
        }
        Instr::Swap { src, .. } => out.extend([src.0, src.1]),
        Instr::Flag { src, .. } => out.push(*src),
        Instr::Call { args, .. } => out.extend(args),
    }
    out
}

/// O(1) value-to-slot table alongside `vals: Vec<Value>`.
pub(crate) struct Slots {
    pub(crate) vals: Vec<Value>,
    pos: HashMap<Value, usize>,
}

impl Slots {
    pub(crate) fn new(vals: &[Value]) -> Self {
        let pos = vals.iter().enumerate().map(|(k, &v)| (v, k)).collect();
        Self {
            vals: vals.to_vec(),
            pos,
        }
    }

    pub(crate) fn advance(&mut self, i: &Instr) {
        match i {
            Instr::Update { src, dst, .. }
            | Instr::Mem { src, dst, .. }
            | Instr::Flag { src, dst, .. } => {
                if let Some(k) = self.pos.remove(src) {
                    self.vals[k] = *dst;
                    self.pos.insert(*dst, k);
                }
            }
            Instr::Swap { src, dst } => {
                let a = self.pos.remove(&src.0);
                let b = self.pos.remove(&src.1);
                if let Some(k) = a {
                    self.vals[k] = dst.0;
                    self.pos.insert(dst.0, k);
                }
                if let Some(k) = b {
                    self.vals[k] = dst.1;
                    self.pos.insert(dst.1, k);
                }
            }
            Instr::Call { args, results, .. } => {
                let moved: Vec<(usize, Value)> = args
                    .iter()
                    .zip(results)
                    .filter_map(|(a, r)| self.pos.remove(a).map(|k| (k, *r)))
                    .collect();
                for (k, r) in moved {
                    self.vals[k] = r;
                    self.pos.insert(r, k);
                }
            }
        }
    }
}

/// The positions' values after instruction `i`.
pub(crate) fn advance(slots: &mut [Value], i: &Instr) {
    let mut set = |from: Value, to: Value| {
        if let Some(k) = slots.iter().position(|v| *v == from) {
            slots[k] = to;
        }
    };
    match i {
        Instr::Update { src, dst, .. }
        | Instr::Mem { src, dst, .. }
        | Instr::Flag { src, dst, .. } => set(*src, *dst),
        Instr::Swap { src, dst } => {
            set(src.0, dst.0);
            set(src.1, dst.1);
        }
        Instr::Call { args, results, .. } => {
            args.iter().zip(results).for_each(|(a, r)| set(*a, *r))
        }
    }
}

/// The encoder of single blocks in one script: it keeps what is known of
/// the words (`rmir_word`).
#[derive(Default)]
pub struct Blocks {
    known: Known,
}

impl Blocks {
    /// A `Bool`: `head`'s assertion holds when the run enters by `via`
    /// with `words` (true but for a conditional entry, whose condition
    /// must be true exactly when the run comes by `labels[0]`).
    pub fn assertion(
        &self,
        s: &mut Script,
        proc: &str,
        head: &Link,
        via: &Via,
        words: &[String],
    ) -> Result<String, EncodeError> {
        let wrong = |msg: String| EncodeError::Malformed {
            proc: proc.to_string(),
            msg,
        };
        let env = values(proc, head, words)?;
        match (head, via) {
            (Link::Ends(_), Via::Begin) => Ok("true".to_string()),
            (Link::Jump(l, _), Via::Label(m)) if l == m => Ok("true".to_string()),
            (Link::Fork(f), Via::First(_) | Via::Label(_)) => {
                let w = Words {
                    proc,
                    env: &env,
                    flags: &self.known.flags,
                };
                let c = truth(&w.expr(&f.cond)?);
                let first = match via {
                    Via::First(b) => b.clone(),
                    Via::Label(l) if *l == f.labels[0] => "true".to_string(),
                    Via::Label(l) if *l == f.labels[1] => "false".to_string(),
                    _ => return Err(wrong(format!("{via:?} is not a label of the entry"))),
                };
                Ok(s.define("g", Sort::Bool, &eq(&c, &first)))
            }
            _ => Err(wrong(format!("a block entered by {via:?} at {head:?}"))),
        }
    }

    /// The stop events of entering `head` by `via` with `words` and the
    /// flags `parks`: a parked read of a conditional entry's assertion
    /// (`SParked`), then the assertion ([`Blocks::assertion`], `SAssert`).
    pub fn entry(
        &self,
        s: &mut Script,
        proc: &str,
        (head, via): (&Link, &Via),
        words: &[String],
        parks: &[String],
    ) -> Result<Vec<Event>, EncodeError> {
        let mut side = Side::machine(head.values(), parks, None);
        let mut events = Vec::new();
        if let Link::Fork(f) = head {
            events.push(side.check(&f.cond));
        }
        let holds = self.assertion(s, proc, head, via, words)?;
        if holds != "true" {
            events.push((not(&holds), Code::Assert.lit()));
        }
        Ok(events)
    }

    /// Run `b`'s body and tail of procedure `proc` from the words of its
    /// head's values; each call's outcome comes from `calls`.
    pub fn run(
        &mut self,
        s: &mut Script,
        calls: &mut dyn Calls,
        proc: &str,
        b: &Block,
        words: &[String],
    ) -> Result<Ran, EncodeError> {
        self.run_in(s, calls, proc, b, words, Side::words())
    }

    /// [`Blocks::run`] in the state `side`, whose park flags are those of
    /// `b`'s head values.
    pub(crate) fn run_in(
        &mut self,
        s: &mut Script,
        calls: &mut dyn Calls,
        proc: &str,
        b: &Block,
        words: &[String],
        mut side: Side,
    ) -> Result<Ran, EncodeError> {
        let mut env = values(proc, &b.head, words)?;
        let mut done = Vec::new();
        let mut events = Vec::new();
        let (mut before, mut call_events) = (Vec::new(), Vec::new());
        let mut stmts = Vec::new();
        let mut slots = side.machine.then(|| Slots::new(b.head.values()));
        let empty_snap = || Snap {
            words: Vec::new(),
            parks: Vec::new(),
            mem: None,
        };
        for (j, i) in b.body.iter().enumerate() {
            let at = slots
                .as_ref()
                .map_or_else(empty_snap, |s| snap(&env, &side, &s.vals));
            match i {
                Instr::Call {
                    dir,
                    proc: callee,
                    args,
                    results,
                } => {
                    let ws = read_all(proc, &env, args)?;
                    args.iter().for_each(|v| drop(env.remove(v)));
                    let parks = side.take(args);
                    let c = calls.call(s, *dir, *callee, (&ws, &parks, &side))?;
                    if c.results.len() != results.len() {
                        return Err(EncodeError::Malformed {
                            proc: proc.to_string(),
                            msg: "a call gives the wrong number of words".to_string(),
                        });
                    }
                    env.extend(results.iter().copied().zip(c.results.iter().cloned()));
                    let stop = match &c.machine {
                        Some(o) => {
                            side.put(results, &o.parks);
                            if let (Some(m), Some(a)) = (&mut side.mem, &o.mem) {
                                m.array.clone_from(a);
                            }
                            o.stop.clone()
                        }
                        None => Code::Assert.lit(),
                    };
                    call_events.push(events.len());
                    events.push((not(&c.ok), stop));
                    done.push(c);
                }
                _ => events.extend(side.instr(s, &mut self.known, proc, &mut env, i)?),
            }
            before.resize(events.len(), at);
            stmts.resize(events.len(), Some(j));
            if let Some(s) = &mut slots {
                s.advance(i);
            }
        }
        let words = read_all(proc, &env, b.tail.values())?;
        if let Link::Fork(f) = &b.tail {
            let at = slots
                .as_ref()
                .map_or_else(empty_snap, |s| snap(&env, &side, &s.vals));
            events.push(side.check(&f.cond));
            before.resize(events.len(), at);
            stmts.resize(events.len(), None);
        }
        let parks = side.take(b.tail.values());
        let exit = match &b.tail {
            Link::Ends(_) => Exit::End,
            Link::Jump(l, _) => Exit::Jump(*l),
            Link::Fork(f) => {
                let w = Words {
                    proc,
                    env: &env,
                    flags: &self.known.flags,
                };
                let c = truth(&w.expr(&f.cond)?);
                Exit::Fork {
                    labels: f.labels,
                    region: f.region,
                    first: s.define("g", Sort::Bool, &c),
                }
            }
        };
        Ok(Ran {
            calls: done,
            exit,
            words,
            events,
            parks,
            mem: side.mem.map(|m| m.array),
            before,
            call_events,
            stmts,
        })
    }
}

/// The live values of a block entered at `head` with `words`.
fn values(
    proc: &str,
    head: &Link,
    words: &[String],
) -> Result<HashMap<Value, String>, EncodeError> {
    let vals = head.values();
    if vals.len() != words.len() {
        return Err(EncodeError::Malformed {
            proc: proc.to_string(),
            msg: format!("{} words for {} values", words.len(), vals.len()),
        });
    }
    Ok(vals.iter().copied().zip(words.iter().cloned()).collect())
}

/// The words of `vs`.
fn read_all(
    proc: &str,
    env: &HashMap<Value, String>,
    vs: &[Value],
) -> Result<Vec<String>, EncodeError> {
    let none = HashMap::new();
    let w = Words {
        proc,
        env,
        flags: &none,
    };
    vs.iter().map(|v| w.read(*v)).collect()
}
