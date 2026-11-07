//! The QF_BV encoding of loop-free R-MIR, calls inlined: the store as
//! 32-bit bit-vectors, read from the R-MIR operators themselves (not from
//! the interpreter's code), so the interpreter is an independent check of
//! the encoding.
//!
//! A procedure's blocks are visited in control-flow order, each with a
//! guard: the condition under which the run reaches it. An `if` fork's
//! tail splits the guard on its condition; the join's head merges the two
//! arms' values with `ite` on the true arm's guard, and its exit assertion
//! fails (`SAssert`) when it is not true exactly after the true arm. A
//! call inlines the callee (an `uncall` the callee's inverse,
//! [`recant_mir::invert::proc`], as the interpreter runs it); its stops
//! are the caller's stops under the call's guard.
//!
//! **Not encoded.** A loop, and a recursive call, are refused with
//! [`EncodeError`]: this slice does not unroll. Fuel is not modelled; a
//! run of the encoding is a run with at least [`Run::fuel`] fuel, which a
//! loop-free run needs exactly (one unit per call level). `SCheck` cannot
//! happen on a checked module (core law L3), so the encoder takes only
//! [`Checked`] modules.

use crate::rmir_word::{Known, Words, step, truth};
use crate::smtlib::{Script, Sort, and, app, ite, not, or};
use recant_mir::invert;
use recant_mir::ir::{Dir, Instr, Label, Link, Module, Proc, Region, Value};
use recant_mir::wf::Checked;
use std::borrow::Cow;
use std::collections::{HashMap, HashSet};
use std::fmt;

/// The word sort.
const WORD: Sort = Sort::Bv(32);

/// Which procedure of a module to encode.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Target {
    /// `main`.
    Main,
    /// The procedure with this index in the table.
    Proc(usize),
}

/// Why a procedure is not encoded.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum EncodeError {
    /// The procedure, or one it calls, holds a loop.
    Loop {
        /// The procedure with the loop.
        proc: String,
    },
    /// The procedure calls itself, directly or through others.
    Recursion {
        /// The procedure called again while it is being inlined.
        proc: String,
    },
    /// The control flow or a value is not as a checked module has it.
    Malformed {
        /// The procedure.
        proc: String,
        /// What is wrong.
        msg: String,
    },
    /// The procedure holds an instruction this encoding does not model.
    Unencoded {
        /// The procedure.
        proc: String,
        /// The instruction's word.
        what: &'static str,
    },
}

impl fmt::Display for EncodeError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            EncodeError::Loop { proc } => write!(
                f,
                "procedure `{proc}` holds a loop: slice 1 encodes loop-free R-MIR only, it does not unroll"
            ),
            EncodeError::Recursion { proc } => write!(
                f,
                "procedure `{proc}` is recursive: slice 1 inlines calls and does not unroll recursion"
            ),
            EncodeError::Malformed { proc, msg } => write!(f, "procedure `{proc}`: {msg}"),
            EncodeError::Unencoded { proc, what } => {
                write!(f, "procedure `{proc}`: `{what}` is not encoded")
            }
        }
    }
}

impl std::error::Error for EncodeError {}

/// An encoded run.
#[derive(Clone, Debug)]
pub struct Run {
    /// A `Bool` term: the run ends without a stop.
    pub ok: String,
    /// The end store, one word term per store variable.
    pub store: Vec<String>,
    /// The fuel the run needs: one, plus one per level of calls.
    pub fuel: u32,
}

/// Encode a run of `target` of `c` in direction `dir` from the store
/// `start` (one 32-bit term per store variable).
pub fn encode(
    s: &mut Script,
    c: &Checked,
    target: Target,
    dir: Dir,
    start: &[String],
) -> Result<Run, EncodeError> {
    let m = c.module();
    let (p, stack) = match target {
        Target::Main => (&m.main, vec![]),
        Target::Proc(i) => (&m.procs[i], vec![i]),
    };
    if start.len() != m.vars.len() {
        return Err(EncodeError::Malformed {
            proc: p.name.clone(),
            msg: format!("{} start words for {} variables", start.len(), m.vars.len()),
        });
    }
    let mut e = Enc {
        m,
        s,
        stack,
        known: Known::default(),
    };
    e.proc(p, dir, start.to_vec())
}

/// The run of a segment of a procedure ([`segment`]).
#[derive(Clone, Debug)]
pub struct Segment {
    /// The runs that reach a cut label: the label, the `Bool` that the run
    /// gets there, and the words it passes.
    pub arrivals: Vec<(Label, String, Vec<String>)>,
    /// The run that reaches the procedure's `end`: its `Bool` and words.
    pub end: Option<(String, Vec<String>)>,
    /// The `Bool` that the segment stops with `SAssert`.
    pub stops: String,
}

/// Encode the segment of `p` (of module `m`) that starts at block `start`
/// with `words` and runs until a label of `cuts` or the procedure's end.
/// When the start block's head is a conditional entry, `first` is the
/// `Bool` that the run enters by its first label (its entry assertion is
/// checked as a join's is); a cut label is never followed, so the
/// segment's blocks have no cycle (else it is refused). A join reached by
/// one arm only checks its assertion against that arm.
pub fn segment(
    s: &mut Script,
    m: &Module,
    p: &Proc,
    (start, first): (usize, &str),
    words: &[String],
    cuts: &HashSet<Label>,
) -> Result<Segment, EncodeError> {
    let mut e = Enc {
        m,
        s,
        stack: vec![],
        known: Known::default(),
    };
    let mut b = Body::new(p);
    b.cuts.clone_from(cuts);
    // the blocks the segment runs, and how many of their labels it reaches
    let (mut runs, mut todo) = (HashSet::from([start]), vec![start]);
    b.need = vec![0; p.blocks.len()];
    while let Some(k) = todo.pop() {
        for l in p.blocks[k]
            .tail
            .labels()
            .iter()
            .filter(|l| !cuts.contains(l))
        {
            let t = *b
                .heads
                .get(l)
                .ok_or_else(|| b.malformed(format!("label L{} lands nowhere", l.0)))?;
            b.need[t] += 1;
            if runs.insert(t) {
                todo.push(t);
            }
        }
    }
    match &p.blocks[start].head {
        Link::Ends(_) => {}
        Link::Jump(l, _) => drop(b.pending.insert(*l, ("true".to_string(), words.to_vec()))),
        Link::Fork(f) => {
            b.need[start] = 2;
            b.pending
                .insert(f.labels[0], (first.to_string(), words.to_vec()));
            b.pending.insert(f.labels[1], (not(first), words.to_vec()));
        }
    }
    let (visited, end) = b.visit(&mut e, vec![start], words)?;
    if visited != runs.len() {
        return Err(b.malformed("a segment's blocks have a cycle that no cut label breaks"));
    }
    Ok(Segment {
        arrivals: b.arrivals,
        end,
        stops: or(&b.stops),
    })
}

/// The encoder's state: the module, the script, the procedures being
/// inlined.
struct Enc<'a> {
    m: &'a Module,
    s: &'a mut Script,
    stack: Vec<usize>,
    /// What is known of the words.
    known: Known,
}

/// What reaches a label: the guard and the words passed.
type Arrival = (String, Vec<String>);

impl Enc<'_> {
    fn proc(&mut self, p: &Proc, dir: Dir, args: Vec<String>) -> Result<Run, EncodeError> {
        let p: Cow<Proc> = match dir {
            Dir::Forward => Cow::Borrowed(p),
            Dir::Backward => Cow::Owned(invert::proc(p)),
        };
        Body::new(&p).run(self, args)
    }

    fn word(&mut self, term: &str) -> String {
        self.s.define("w", WORD, term)
    }

    fn guard(&mut self, term: String) -> String {
        match term.as_str() {
            "true" | "false" => term,
            _ => self.s.define("g", Sort::Bool, &term),
        }
    }
}

/// One procedure's blocks, visited in control-flow order.
struct Body<'p> {
    p: &'p Proc,
    /// The block each label lands on.
    heads: HashMap<Label, usize>,
    /// What has reached each label and is not yet consumed.
    pending: HashMap<Label, Arrival>,
    /// How many of each block's entry labels have been reached.
    reached: Vec<usize>,
    /// How many of them the run reaches (all, but in a segment).
    need: Vec<usize>,
    /// The labels where a segment stops ([`segment`]).
    cuts: HashSet<Label>,
    /// The runs that reached a cut label: the label, guard and words.
    arrivals: Vec<(Label, String, Vec<String>)>,
    /// The stop conditions.
    stops: Vec<String>,
    /// The fuel the callees need, at most.
    callee_fuel: u32,
}

impl<'p> Body<'p> {
    fn new(p: &'p Proc) -> Self {
        let mut heads = HashMap::new();
        for (i, b) in p.blocks.iter().enumerate() {
            for l in b.head.labels() {
                heads.insert(*l, i);
            }
        }
        Body {
            p,
            heads,
            pending: HashMap::new(),
            reached: vec![0; p.blocks.len()],
            need: p.blocks.iter().map(|b| b.head.labels().len()).collect(),
            cuts: HashSet::new(),
            arrivals: Vec::new(),
            stops: Vec::new(),
            callee_fuel: 0,
        }
    }

    fn malformed(&self, msg: impl Into<String>) -> EncodeError {
        EncodeError::Malformed {
            proc: self.p.name.clone(),
            msg: msg.into(),
        }
    }

    fn take(&mut self, l: Label) -> Result<Arrival, EncodeError> {
        self.pending
            .remove(&l)
            .ok_or_else(|| self.malformed(format!("label L{} entered before it is reached", l.0)))
    }

    /// `l` is reached: queue its block once all of the block's entry labels
    /// are.
    fn reach(&mut self, l: Label, a: Arrival, queue: &mut Vec<usize>) -> Result<(), EncodeError> {
        let b = *self
            .heads
            .get(&l)
            .ok_or_else(|| self.malformed(format!("label L{} lands nowhere", l.0)))?;
        if self.cuts.contains(&l) {
            self.arrivals.push((l, a.0, a.1));
            return Ok(());
        }
        self.pending.insert(l, a);
        self.reached[b] += 1;
        if self.reached[b] == self.need[b] {
            queue.push(b);
        }
        Ok(())
    }

    fn run(mut self, e: &mut Enc, args: Vec<String>) -> Result<Run, EncodeError> {
        let begin = self
            .p
            .blocks
            .iter()
            .position(|b| matches!(b.head, Link::Ends(_)))
            .ok_or_else(|| self.malformed("no begin block"))?;
        let looped = |l: &Link| matches!(l, Link::Fork(f) if f.region == Region::Loop);
        if self
            .p
            .blocks
            .iter()
            .any(|b| looped(&b.head) || looped(&b.tail))
        {
            return Err(EncodeError::Loop {
                proc: self.p.name.clone(),
            });
        }
        let (visited, end) = self.visit(e, vec![begin], &args)?;
        if visited != self.p.blocks.len() {
            return Err(self.malformed("a block is never entered (a cycle)"));
        }
        let (_, store) = end.ok_or_else(|| self.malformed("the run never ends"))?;
        let ok = e.guard(not(&or(&self.stops)));
        Ok(Run {
            ok,
            store,
            fuel: 1 + self.callee_fuel,
        })
    }

    /// Run the queued blocks and every block they reach, in control-flow
    /// order: how many blocks ran, and the guard and words of the `end`.
    fn visit(
        &mut self,
        e: &mut Enc,
        mut queue: Vec<usize>,
        args: &[String],
    ) -> Result<(usize, Option<Arrival>), EncodeError> {
        let mut visited = 0;
        let mut end = None;
        while let Some(b) = queue.pop() {
            visited += 1;
            let block = &self.p.blocks[b];
            let (guard, env) = self.enter(e, &block.head, args)?;
            let mut env = env;
            for i in &block.body {
                self.instr(e, &guard, &mut env, i)?;
            }
            let words = block
                .tail
                .values()
                .iter()
                .map(|v| self.read(&env, *v))
                .collect::<Result<Vec<_>, _>>()?;
            match &block.tail {
                Link::Ends(_) => end = Some((guard, words)),
                Link::Jump(l, _) => self.reach(*l, (guard, words), &mut queue)?,
                Link::Fork(f) => {
                    let c = truth(&self.words(&env, &e.known.flags).expr(&f.cond)?);
                    let t = e.guard(and(&[guard.clone(), c.clone()]));
                    let n = e.guard(and(&[guard, not(&c)]));
                    self.reach(f.labels[0], (t, words.clone()), &mut queue)?;
                    self.reach(f.labels[1], (n, words), &mut queue)?;
                }
            }
        }
        Ok((visited, end))
    }

    /// Enter a block at `head`: its guard and the words of its values.
    fn enter(
        &mut self,
        e: &mut Enc,
        head: &Link,
        args: &[String],
    ) -> Result<(String, HashMap<Value, String>), EncodeError> {
        let (guard, words, first) = match head {
            Link::Ends(_) => ("true".to_string(), args.to_vec(), None),
            Link::Jump(l, _) => {
                let (g, w) = self.take(*l)?;
                (g, w, None)
            }
            // a segment that reaches a join by one arm only
            Link::Fork(f) if self.need[self.heads[&f.labels[0]]] == 1 => {
                let at = match self.pending.contains_key(&f.labels[0]) {
                    true => 0,
                    false => 1,
                };
                let (g, w) = self.take(f.labels[at])?;
                (g, w, Some((at == 0).to_string()))
            }
            Link::Fork(f) => {
                let (g0, w0) = self.take(f.labels[0])?;
                let (g1, w1) = self.take(f.labels[1])?;
                let words = w0
                    .iter()
                    .zip(&w1)
                    .map(|(a, b)| match a == b {
                        true => a.clone(),
                        false => {
                            let w = e.word(&ite(&g0, a, b));
                            if let (Some(fa), Some(fb)) =
                                (e.known.flags.get(a), e.known.flags.get(b))
                            {
                                let f = ite(&g0, fa, fb);
                                e.known.flags.insert(w.clone(), f);
                            }
                            w
                        }
                    })
                    .collect();
                (e.guard(or(&[g0.clone(), g1])), words, Some(g0))
            }
        };
        let vals = head.values();
        if vals.len() != words.len() {
            return Err(self.malformed("a link passes the wrong number of words"));
        }
        let env: HashMap<Value, String> = vals.iter().copied().zip(words).collect();
        if let (Link::Fork(f), Some(g0)) = (head, first) {
            // the join's assertion must be true exactly after the true arm
            let c = truth(&self.words(&env, &e.known.flags).expr(&f.cond)?);
            let wrong = app("xor", &[&g0, &c]);
            self.stops.push(e.guard(and(&[guard.clone(), wrong])));
        }
        Ok((guard, env))
    }

    fn read(&self, env: &HashMap<Value, String>, v: Value) -> Result<String, EncodeError> {
        self.words(env, &HashMap::new()).read(v)
    }

    fn words<'r>(
        &'r self,
        env: &'r HashMap<Value, String>,
        flags: &'r HashMap<String, String>,
    ) -> Words<'r> {
        Words {
            proc: &self.p.name,
            env,
            flags,
        }
    }

    fn instr(
        &mut self,
        e: &mut Enc,
        guard: &str,
        env: &mut HashMap<Value, String>,
        i: &Instr,
    ) -> Result<(), EncodeError> {
        match i {
            Instr::Update { .. } | Instr::Swap { .. } => {
                step(e.s, &mut e.known, &self.p.name, env, i)?;
            }
            Instr::Mem { .. } | Instr::Flag { .. } => {
                return Err(EncodeError::Unencoded {
                    proc: self.p.name.clone(),
                    what: recant_mir::print::instr_word(i),
                });
            }
            Instr::Call {
                dir,
                proc,
                args,
                results,
            } => {
                let callee =
                    e.m.procs
                        .get(*proc)
                        .ok_or_else(|| self.malformed(format!("no procedure {proc}")))?;
                if e.stack.contains(proc) {
                    return Err(EncodeError::Recursion {
                        proc: callee.name.clone(),
                    });
                }
                let words = args
                    .iter()
                    .map(|v| self.read(env, *v))
                    .collect::<Result<Vec<_>, _>>()?;
                args.iter().for_each(|v| drop(env.remove(v)));
                e.stack.push(*proc);
                let run = e.proc(callee, *dir, words);
                e.stack.pop();
                let run = run?;
                self.callee_fuel = self.callee_fuel.max(run.fuel);
                self.stops
                    .push(e.guard(and(&[guard.to_string(), not(&run.ok)])));
                env.extend(results.iter().copied().zip(run.store));
            }
        }
        Ok(())
    }
}
