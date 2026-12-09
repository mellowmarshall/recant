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
//! **The state** (Core v0d) is the words, the park flag of each value and
//! the data memory (`crate::rmir_state`); a run's stop is the first of its
//! stop events in run order, with its code (`crate::machine`). [`encode`]
//! is a run of words alone (every value live, no memory: a memory or flag
//! instruction is [`EncodeError::Unencoded`]); [`encode_machine`] models
//! both.
//! Each stop event keeps the state before its statement ([`Run::sites`],
//! #345), a call's replaced by its callee's, for the backend claims' state
//! at a stop.
//!
//! A segment of a procedure (for `lift-sim`) is `crate::rmir_segment`'s,
//! and a call's inlining `crate::rmir_call`'s.
//!
//! **Not encoded.** A loop, and a recursive call, are refused with
//! [`EncodeError`]: this slice does not unroll. Fuel is not modelled; a
//! run of the encoding is a run with at least [`Run::fuel`] fuel, which a
//! loop-free run needs exactly (one unit per call level). `SCheck` cannot
//! happen on a checked module (core law L3), so the encoder takes only
//! [`Checked`] modules.

use crate::machine::{self, Code, Event, Mem};
use crate::rmir_block::{Join, Site, Slots, Snap, snap};
use crate::rmir_state::Side;
use crate::rmir_word::{Known, Words, truth};
use crate::smtlib::{Script, Sort, and, app, ite, not};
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
    /// A `Bool`: the run ends without a stop.
    pub ok: String,
    /// When it stops, the reason's code (`crate::machine::Code`).
    pub stop: String,
    /// The end store, one word term per store variable.
    pub store: Vec<String>,
    /// The end park flags, one per store variable.
    pub parks: Vec<String>,
    /// The end data memory's array (`None` in a run of words alone).
    pub mem: Option<String>,
    /// The fuel the run needs: one, plus one per level of calls.
    pub fuel: u32,
    /// The run must stop (`crate::machine::must_stop`).
    pub must_stop: bool,
    /// The guard of the first arm of each two-way branch that the run
    /// reaches on every path (its guard `true`), in run order: the terms
    /// a claim on the run may be split by, case by case
    /// (`crate::cert_split::Parts::by_cases`). It adds no text.
    pub branches: Vec<String>,
    /// Its stop events in an order that keeps each path's run order, a
    /// call's replaced by its callee's (under the call's guard), each with
    /// the state before its statement: where the run stops, it stops at
    /// the first of them that holds, with that state (`crate::backend_cert`
    /// compares the machine at a stop with it).
    pub sites: Vec<Site>,
}

/// A run's start in [`encode_machine`]: a word and a park flag per store
/// variable, and the data memory.
#[derive(Clone, Debug)]
pub struct Start {
    /// The words.
    pub words: Vec<String>,
    /// The park flags.
    pub parks: Vec<String>,
    /// The data memory.
    pub mem: Mem,
}

/// Encode a run of words alone (the module documentation) of `target` of
/// `c` in direction `dir` from the store `start` (one 32-bit term per
/// store variable).
pub fn encode(
    s: &mut Script,
    c: &Checked,
    target: Target,
    dir: Dir,
    start: &[String],
) -> Result<Run, EncodeError> {
    let parks = vec![machine::live(); start.len()];
    run(
        s,
        c,
        (target, dir),
        start,
        (Side::words(), parks),
        (None, None),
    )
}

/// Encode a run of `target` of `c` in direction `dir` from `start`, with
/// park flags and the data memory.
pub fn encode_machine(
    s: &mut Script,
    c: &Checked,
    target: Target,
    dir: Dir,
    start: &Start,
) -> Result<Run, EncodeError> {
    let side = Side::machine(&[], &[], Some(start.mem.clone()));
    let words = &start.words;
    run(
        s,
        c,
        (target, dir),
        words,
        (side, start.parks.clone()),
        (None, None),
    )
}

pub(crate) fn run(
    s: &mut Script,
    c: &Checked,
    (target, dir): (Target, Dir),
    start: &[String],
    (side, parks): (Side, Vec<String>),
    (div, calls): (
        Option<&crate::rmir_div::Chains>,
        Option<&crate::rmir_scall::Sites>,
    ),
) -> Result<Run, EncodeError> {
    let m = c.module();
    let (p, stack, code) = match target {
        Target::Main => (&m.main, vec![], None),
        Target::Proc(i) => (&m.procs[i], vec![i], Some(i)),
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
        div,
        calls,
    };
    let at = Arrival {
        guard: "true".to_string(),
        words: start.to_vec(),
        parks,
        side,
    };
    e.proc((p, code), dir, at)
}

/// The encoder's state: the module, the script, the procedures being
/// inlined.
pub(crate) struct Enc<'a> {
    pub(crate) m: &'a Module,
    pub(crate) s: &'a mut Script,
    pub(crate) stack: Vec<usize>,
    /// What is known of the words.
    pub(crate) known: Known,
    /// The division chains run as their effect ([`crate::rmir_div`]).
    pub(crate) div: Option<&'a crate::rmir_div::Chains>,
    /// The call sites run as their effect ([`crate::rmir_scall`]).
    pub(crate) calls: Option<&'a crate::rmir_scall::Sites>,
}

/// What reaches a label: the guard, the words and flags passed, and the
/// memory (in the state `side`, whose flags of values are not used).
#[derive(Clone)]
pub(crate) struct Arrival {
    pub(crate) guard: String,
    pub(crate) words: Vec<String>,
    pub(crate) parks: Vec<String>,
    pub(crate) side: Side,
}

impl Enc<'_> {
    /// The run of procedure `p` (`i` its index, `None` for `main`).
    pub(crate) fn proc(
        &mut self,
        (p, i): (&Proc, Option<usize>),
        dir: Dir,
        args: Arrival,
    ) -> Result<Run, EncodeError> {
        let p: Cow<Proc> = match dir {
            Dir::Forward => Cow::Borrowed(p),
            Dir::Backward => Cow::Owned(invert::proc(p)),
        };
        let mut b = Body::new(&p);
        b.code = i.map(|i| (i, dir));
        b.run(self, args)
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
pub(crate) struct Body<'p> {
    p: &'p Proc,
    /// The block each label lands on.
    pub(crate) heads: HashMap<Label, usize>,
    /// What has reached each label and is not yet consumed.
    pub(crate) pending: HashMap<Label, Arrival>,
    /// How many of each block's entry labels have been reached.
    reached: Vec<usize>,
    /// How many of them the run reaches (all, but in a segment).
    pub(crate) need: Vec<usize>,
    /// The labels where a segment stops ([`segment`]).
    pub(crate) cuts: HashSet<Label>,
    /// The runs that reached a cut label.
    pub(crate) arrivals: Vec<(Label, Arrival)>,
    /// The stop events, in an order that keeps each path's run order.
    pub(crate) stops: Vec<Event>,
    /// The same events, a call's replaced by its callee's, with their
    /// states ([`Run::sites`]).
    pub(crate) sites: Vec<Site>,
    /// The fuel the callees need, at most.
    pub(crate) callee_fuel: u32,
    /// [`Run::branches`].
    branches: Vec<String>,
    /// The procedure and direction it runs (`None` for `main`, and in a
    /// segment), for its assertion sites' joins ([`Join`]).
    pub(crate) code: Option<(usize, Dir)>,
}

impl<'p> Body<'p> {
    pub(crate) fn new(p: &'p Proc) -> Self {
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
            sites: Vec::new(),
            callee_fuel: 0,
            branches: Vec::new(),
            code: None,
        }
    }

    pub(crate) fn malformed(&self, msg: impl Into<String>) -> EncodeError {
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
            self.arrivals.push((l, a));
            return Ok(());
        }
        self.pending.insert(l, a);
        self.reached[b] += 1;
        if self.reached[b] == self.need[b] {
            queue.push(b);
        }
        Ok(())
    }

    fn run(mut self, e: &mut Enc, args: Arrival) -> Result<Run, EncodeError> {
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
        let end = end.ok_or_else(|| self.malformed("the run never ends"))?;
        let (stops, code) = machine::first(&self.stops);
        let ok = e.guard(not(&stops));
        let stop = match code.starts_with("(_ bv") {
            true => code,
            false => e.s.define("k", machine::CODE, &code),
        };
        Ok(Run {
            ok,
            stop,
            store: end.words,
            parks: end.parks,
            mem: end.side.mem.map(|m| m.array),
            fuel: 1 + self.callee_fuel,
            must_stop: machine::must_stop(&self.stops),
            branches: self.branches,
            sites: self.sites,
        })
    }

    /// Run the queued blocks and every block they reach, in control-flow
    /// order: how many blocks ran, and the guard and words of the `end`.
    pub(crate) fn visit(
        &mut self,
        e: &mut Enc,
        mut queue: Vec<usize>,
        args: &Arrival,
    ) -> Result<(usize, Option<Arrival>), EncodeError> {
        let mut visited = 0;
        let mut end = None;
        while let Some(b) = queue.pop() {
            visited += 1;
            let block = &self.p.blocks[b];
            let (guard, mut env, mut side) = self.enter(e, &block.head, args)?;
            let mut slots = Slots::new(block.head.values());
            let mut chains = crate::rmir_div::Block::new(e.div, &slots.vals, &block.body);
            let calls = crate::rmir_scall::Block::new(e.calls, &slots.vals, &block.body);
            for (j, i) in block.body.iter().enumerate() {
                if calls.starts(j) {
                    let before = snap(&env, &side, &slots.vals);
                    let ev = calls.run(e, (&mut env, &mut side), (j, &block.body))?;
                    self.stop(e, &guard, ev, (Some(&before), None));
                }
                if calls.taken(j) {
                    slots.advance(i);
                    continue;
                }
                chains.before(e, (&self.p.name, &env, &slots.vals), (j, i))?;
                let before = side.needs_snap(i).then(|| snap(&env, &side, &slots.vals));
                self.instr(e, &guard, (&mut env, &mut side), (i, before.as_ref()))?;
                slots.advance(i);
                chains.after(e, j, (&env, &slots.vals));
            }
            let vals = block.tail.values();
            let words = vals
                .iter()
                .map(|v| self.read(&env, *v))
                .collect::<Result<Vec<_>, _>>()?;
            if let Link::Fork(f) = &block.tail {
                let before = (!side.parks.is_empty()).then(|| snap(&env, &side, &slots.vals));
                let ev = side.check(&f.cond);
                self.stop(e, &guard, ev, (before.as_ref(), None));
            }
            let parks = side.take(vals);
            let at = |guard: String| Arrival {
                guard,
                words: words.clone(),
                parks: parks.clone(),
                side: side.clone(),
            };
            match &block.tail {
                Link::Ends(_) => end = Some(at(guard)),
                Link::Jump(l, _) => self.reach(*l, at(guard), &mut queue)?,
                Link::Fork(f) => {
                    let c = truth(&self.words(&env, &e.known.flags).expr(&f.cond)?);
                    let t = e.guard(and(&[guard.clone(), c.clone()]));
                    self.branches.extend((guard == "true").then(|| t.clone()));
                    let n = e.guard(and(&[guard, not(&c)]));
                    self.reach(f.labels[0], at(t), &mut queue)?;
                    self.reach(f.labels[1], at(n), &mut queue)?;
                }
            }
        }
        Ok((visited, end))
    }

    /// The stop event `ev` under `guard`, with the state `before` its
    /// statement (`None`: a call, whose callee's sites stand for it) and,
    /// for a join's assertion, the join.
    pub(crate) fn stop(
        &mut self,
        e: &mut Enc,
        guard: &str,
        (c, code): Event,
        (before, join): (Option<&Snap>, Option<Join>),
    ) {
        let g = match c.as_str() {
            "false" => return,
            // a certain stop holds wherever its block runs
            "true" => guard.to_string(),
            _ => e.guard(and(&[guard.to_string(), c])),
        };
        if let Some(b) = before {
            self.sites.push(Site {
                when: g.clone(),
                code: code.clone(),
                before: b.clone(),
                join,
            });
        }
        self.stops.push((g, code));
    }

    /// Enter a block at `head`: its guard, the words of its values and
    /// its state.
    fn enter(
        &mut self,
        e: &mut Enc,
        head: &Link,
        args: &Arrival,
    ) -> Result<(String, HashMap<Value, String>, Side), EncodeError> {
        let (a, first) = match head {
            Link::Ends(_) => (args.clone(), None),
            Link::Jump(l, _) => (self.take(*l)?, None),
            // a segment that reaches a join by one arm only
            Link::Fork(f) if self.need[self.heads[&f.labels[0]]] == 1 => {
                let at = match self.pending.contains_key(&f.labels[0]) {
                    true => 0,
                    false => 1,
                };
                (self.take(f.labels[at])?, Some((at == 0).to_string()))
            }
            Link::Fork(f) => {
                let a0 = self.take(f.labels[0])?;
                let a1 = self.take(f.labels[1])?;
                let g0 = a0.guard.clone();
                let words = a0
                    .words
                    .iter()
                    .zip(&a1.words)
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
                let join = |e: &mut Enc, sort, x: &String, y: &String| match x == y {
                    true => x.clone(),
                    false => e.s.define("w", sort, &ite(&g0, x, y)),
                };
                let parks = (a0.parks.iter().zip(&a1.parks))
                    .map(|(x, y)| join(e, machine::PARK, x, y))
                    .collect();
                let mut side = a0.side.clone();
                if let (Some(m), Some(m1)) = (&mut side.mem, &a1.side.mem) {
                    m.array = join(e, Sort::Mem, &m.array, &m1.array);
                }
                let guard = e.guard(machine::any(&[g0.clone(), a1.guard]));
                let a = Arrival {
                    guard,
                    words,
                    parks,
                    side,
                };
                (a, Some(g0))
            }
        };
        let vals = head.values();
        if vals.len() != a.words.len() || vals.len() != a.parks.len() {
            return Err(self.malformed("a link passes the wrong number of words"));
        }
        let env: HashMap<Value, String> = vals.iter().copied().zip(a.words).collect();
        let mut side = a.side;
        side.parks.clear();
        side.put(vals, &a.parks);
        let guard = a.guard;
        if let (Link::Fork(f), Some(g0)) = (head, first) {
            // the join's assertion reads no parked value, and must be true
            // exactly after the true arm
            let before = snap(&env, &side, vals);
            let ev = side.check(&f.cond);
            self.stop(e, &guard, ev, (Some(&before), None));
            let c = truth(&self.words(&env, &e.known.flags).expr(&f.cond)?);
            let wrong = app("xor", &[&g0, &c]);
            let join = Join {
                proc: self.code,
                labels: f.labels.to_vec(),
            };
            let at = (Some(&before), Some(join));
            self.stop(e, &guard, (wrong, Code::Assert.lit()), at);
        }
        Ok((guard, env, side))
    }

    pub(crate) fn read(
        &self,
        env: &HashMap<Value, String>,
        v: Value,
    ) -> Result<String, EncodeError> {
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
        (env, side): (&mut HashMap<Value, String>, &mut Side),
        (i, before): (&Instr, Option<&Snap>),
    ) -> Result<(), EncodeError> {
        match i {
            Instr::Call {
                dir,
                proc,
                args,
                results,
            } => self.call(e, guard, (env, side), (*dir, *proc), (args, results))?,
            _ => {
                for ev in side.instr(e.s, &mut e.known, &self.p.name, env, i)? {
                    self.stop(e, guard, ev, (before, None));
                }
            }
        }
        Ok(())
    }
}
