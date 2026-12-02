//! The unbounded run of a `spec` certificate (#1102; [`crate::spec_cert`]):
//! core.bend's `exec` of a subject whose loops carry their specs
//! ([`recant_syntax::contracts::LoopSpec`]), as Floyd-Hoare total
//! correctness obligations, for every fuel and budget large enough.
//!
//! **Paths.** Each statement runs on a state and a `Bool`, the path's
//! validity: the state is one the run reaches, given that every loop head
//! met so far is one its loop reaches. Straight-line statements are
//! [`crate::core_exec`]'s; an `if`, a call and an `uncall` are `exec`'s,
//! each branch and body run here (so the loops inside are too). A
//! statement's validity out implies its validity in, so every obligation
//! is `valid => ...`, and an obligation never holds vacuously on a path
//! the run takes.
//!
//! **A loop** `SLoop{a, b, r, c}` with invariants `I` and the measure `V`,
//! reached on the state `st` (`reach`: valid and `st` ok):
//! - **Entry.** `reach =>` `a` reads no parked word and holds (core.bend's
//!   `first`), and `I` and its reads, and `V`'s reads, hold on `st`.
//! - **Head.** A state with a fresh word for each word `b` or `r` writes
//!   (through calls too), a fresh memory when either exchanges with it,
//!   every other word, the memory otherwise and every park flag `st`'s; on
//!   it, `I` and the reads of `I` and `V` are assumed. A slot of a `local`
//!   scoped inside the loop ([`LoopSpec::scoped`]) is not fresh: it keeps
//!   `st`'s word, and each return must give it back.
//! - **Body.** `b` runs from the head; then `c` reads no parked word, and
//!   the body is ok (`valid_b => ok && c reads no parked word`).
//! - **Back edge.** When `c` is false, `r` runs; then the run is ok, `a`
//!   reads no parked word and is false (re-entry), each park flag and each
//!   scoped slot is the head's, `I` and its reads and `V`'s hold, and `V` is below its value
//!   at the head (`bvult`): strictly smaller, unsigned, so at most `2^32`
//!   returns.
//! - **Out.** The body's state where `c` is true: valid when `st` is ok
//!   and the head's fresh words are those of an exit.
//!
//! By induction on the returns every head the run reaches meets `I`, so it
//! is one the havoc covers, and each loop ends within `2^32` returns: for
//! a fuel and budget that large the run is the one encoded, so no `SFuel`.
//! A loop without both an `invariant` and a `decreases` clause, an inverted
//! loop (an `uncall` of a body with one) and a recursive call are refused
//! ([`SpecError::Shape`]): give such a subject a fuel and budget.

use crate::core_exec::{Exec, Out};
use crate::core_terms::{Core, Exp, Form, Stmt, inv};
use crate::core_word::truth;
use crate::machine::{self, Mem};
use crate::smtlib::{Script, Sort, and, app, eq, ite, not};
use crate::spec_cert::{SpecError, State, exp, value};
use crate::spec_explain::{Obligation, Phase};
use recant_syntax::check::MAIN;
use recant_syntax::contracts::{LoopSpec, Subject, Term};
use std::collections::{BTreeMap, BTreeSet};

/// The specs of one body's loops, by form number.
type Forms<'a> = BTreeMap<u32, Option<&'a LoopSpec>>;

/// What the unbounded run gives: the exit state, its validity, and the
/// obligations of its loops.
pub(crate) struct Run<'a> {
    pub(crate) out: Out,
    pub(crate) valid: String,
    pub(crate) obligations: Vec<String>,
    pub(crate) witnesses: Vec<Obligation<'a>>,
}

/// The unbounded run of `core`'s `main` from `start`, with the loop specs
/// of `sub`; `entry` is the state `old` reads.
pub(crate) fn run<'a>(
    s: &mut Script,
    core: &Core,
    sub: &'a Subject,
    entry: &State,
    start: Out,
    explain: bool,
) -> Result<Run<'a>, SpecError> {
    let shape = |m: &str| SpecError::Shape(m.to_string());
    if (0..core.procs.len()).any(|p| calls(core, &core.procs[p], p, &mut Vec::new())) {
        return Err(shape(
            "the procedure has a recursive call: give its fuel and budget",
        ));
    }
    let mut lists = Vec::new();
    let mut main = None;
    for (q, l) in sub.program.procs.iter().zip(&sub.loops) {
        match q.name.text == MAIN {
            true => main = Some(l),
            false => lists.push(l),
        }
    }
    let main = main.ok_or_else(|| shape("the subject has no `main`"))?;
    let mut x = Induct {
        x: Exec::new(core, s),
        core,
        main: forms(&core.main, main),
        procs: (core.procs.iter().zip(lists))
            .map(|(b, l)| forms(b, l))
            .collect(),
        entry,
        obligations: Vec::new(),
        witnesses: explain.then(Vec::new),
        heads: 0,
    };
    let (out, valid) = x.run(None, &core.main, &start, "true".to_string())?;
    Ok(Run {
        out,
        valid,
        obligations: x.obligations,
        witnesses: x.witnesses.unwrap_or_default(),
    })
}

/// Does `c` (in the body of procedure `p`) reach a call of `p`?
fn calls(core: &Core, c: &Stmt, p: usize, stack: &mut Vec<usize>) -> bool {
    match c {
        Stmt::Seq(a, b) | Stmt::If { t: a, f: b, .. } | Stmt::Loop { b: a, r: b, .. } => {
            calls(core, a, p, stack) || calls(core, b, p, stack)
        }
        Stmt::Call(q) | Stmt::Uncall(q) => {
            if *q == p {
                return true;
            }
            if stack.contains(q) {
                return false;
            }
            stack.push(*q);
            let found = (core.procs.get(*q)).is_some_and(|b| calls(core, b, p, stack));
            stack.pop();
            found
        }
        _ => false,
    }
}

/// The form numbers of `body`'s loops, in pre-order, to the specs `list`.
fn forms<'a>(body: &Stmt, list: &'a [Option<LoopSpec>]) -> Forms<'a> {
    fn walk<'a>(c: &Stmt, list: &'a [Option<LoopSpec>], n: &mut usize, out: &mut Forms<'a>) {
        match c {
            Stmt::Seq(a, b) | Stmt::If { t: a, f: b, .. } => {
                walk(a, list, n, out);
                walk(b, list, n, out);
            }
            Stmt::Loop { b, r, form, .. } => {
                out.insert(form.k, list.get(*n).and_then(Option::as_ref));
                *n += 1;
                walk(b, list, n, out);
                walk(r, list, n, out);
            }
            _ => {}
        }
    }
    let mut out = Forms::new();
    walk(body, list, &mut 0, &mut out);
    out
}

struct Induct<'c, 's, 'a, 'e> {
    x: Exec<'c, 's>,
    core: &'c Core,
    main: Forms<'a>,
    procs: Vec<Forms<'a>>,
    entry: &'e State<'e>,
    obligations: Vec<String>,
    witnesses: Option<Vec<Obligation<'a>>>,
    heads: usize,
}

/// `a => b`.
fn implies(a: &str, b: &str) -> String {
    app("=>", &[a, b])
}

impl<'a> Induct<'_, '_, 'a, '_> {
    /// The state after `c` (in body `at`: `None` for `main`) from `st` on
    /// a path of validity `valid`, and the validity out.
    fn run(
        &mut self,
        at: Option<usize>,
        c: &Stmt,
        st: &Out,
        valid: String,
    ) -> Result<(Out, String), SpecError> {
        let here = st.fresh();
        match c {
            Stmt::Skip => Ok((st.clone(), valid)),
            Stmt::Seq(a, b) => {
                let (one, v) = self.run(at, a, st, valid)?;
                self.run(at, b, &one, v)
            }
            Stmt::If { c, t, f, d, .. } => {
                let cond = self.x.bool(truth(&self.x.eval(c, &st.store)?))?;
                let events = self.x.check(c, &here, None)?;
                let flows = self
                    .x
                    .bool(and(&[st.ok.clone(), not(&machine::first(&events).0)]))?;
                let go = |b: &str| and(&[valid.clone(), flows.clone(), b.to_string()]);
                let (rt, vt) = self.run(at, t, &here, go(&cond))?;
                let rt = self.x.exit(true, d, &rt)?;
                let (rf, vf) = self.run(at, f, &here, go(&not(&cond)))?;
                let rf = self.x.exit(false, d, &rf)?;
                let picked = self.x.choose(&cond, &rt, &rf)?;
                let r = self.x.gate(&here, &events, picked)?;
                let v = self.x.bool(ite(&flows, &ite(&cond, &vt, &vf), &valid))?;
                Ok((self.x.after(st, r)?, v))
            }
            Stmt::Call(p) | Stmt::Uncall(p) => {
                let body = (self.core.procs.get(*p))
                    .ok_or_else(|| SpecError::Shape(format!("no procedure {p}")))?;
                let body = match c {
                    Stmt::Uncall(_) => inv(body),
                    _ => body.clone(),
                };
                let go = and(&[valid.clone(), st.ok.clone()]);
                let (r, v) = self.run(Some(*p), &body, &here, go)?;
                let v = self.x.bool(ite(&st.ok, &v, &valid))?;
                Ok((self.x.after(st, r)?, v))
            }
            Stmt::Loop { a, b, r, c, form } => {
                let spec = self.spec(at, *form)?;
                self.loop_(at, (a, b, r, c), spec, st, valid)
            }
            _ => Ok((self.x.exec(1, c, 0, true, st)?, valid)),
        }
    }

    /// The spec of loop `form` of body `at`, with both kinds of clause.
    fn spec(&self, at: Option<usize>, form: Form) -> Result<&'a LoopSpec, SpecError> {
        let body = match at {
            None => "`main`".to_string(),
            Some(p) => format!("procedure {p} of the table"),
        };
        let shape = |m: String| SpecError::Shape(format!("loop {} of {body} {m}", form.k));
        if form.inverted {
            return Err(shape("runs inverted (an `uncall`), where its clauses do not hold: give its fuel and budget".to_string()));
        }
        let forms = match at {
            None => &self.main,
            Some(p) => (self.procs.get(p)).ok_or_else(|| shape("is out of the table".into()))?,
        };
        let spec = forms.get(&form.k).copied().flatten();
        let spec = spec.ok_or_else(|| shape("has no `invariant` and no `decreases` clause: an unbounded proof needs both, or give its fuel and budget with a `// run:` line".into()))?;
        match (spec.invariants.is_empty(), spec.decreases.is_some()) {
            (false, true) => Ok(spec),
            (true, _) => Err(shape("has no `invariant` clause: an unbounded proof needs one (and a `decreases` clause), or give its fuel and budget with a `// run:` line".into())),
            (false, false) => Err(shape("has an `invariant` but no `decreases` clause: an unbounded proof needs one to show the loop ends, or give its fuel and budget with a `// run:` line".into())),
        }
    }

    /// `I` (each invariant true), the reads of `I` and `V` in range, and
    /// `V`, on `at`.
    fn clauses(&mut self, spec: &LoopSpec, at: &Out) -> Result<[String; 3], SpecError> {
        let st = State {
            names: self.entry.names,
            words: &at.store,
            mem: at.mem.as_ref(),
            arrays: self.entry.arrays,
        };
        let mut reads = Vec::new();
        let word = |t: &Term, reads: &mut Vec<String>| {
            let mut atoms = Vec::new();
            let e = exp(t, &st, self.entry, reads, &mut atoms)?;
            value(&e, &atoms)
        };
        let mut holds = Vec::new();
        for t in &spec.invariants {
            holds.push(truth(&word(t, &mut reads)?));
        }
        let v = match &spec.decreases {
            Some(t) => word(t, &mut reads)?,
            None => return Err(SpecError::Shape("a loop without a measure".to_string())),
        };
        Ok([
            self.x.bool(and(&holds))?,
            self.x.bool(and(&reads))?,
            self.x.word(v)?,
        ])
    }

    /// Does `e` read no parked word and, with `want`, have that truth?
    fn passes(
        &mut self,
        e: &Exp,
        st: &Out,
        want: Option<bool>,
    ) -> Result<(String, String), SpecError> {
        let events = self.x.check(e, st, want)?;
        let (stops, code) = machine::first(&events);
        Ok((self.x.bool(not(&stops))?, code))
    }

    fn loop_(
        &mut self,
        at: Option<usize>,
        (a, b, r, c): (&Exp, &Stmt, &Stmt, &Exp),
        spec: &'a LoopSpec,
        st: &Out,
        valid: String,
    ) -> Result<(Out, String), SpecError> {
        let reach = self.x.bool(and(&[valid.clone(), st.ok.clone()]))?;
        // entry
        let (a_in, a_code) = self.passes(a, &st.fresh(), Some(true))?;
        let [i_in, r_in, _] = self.clauses(spec, st)?;
        let guard = self
            .witnesses
            .as_ref()
            .map(|_| (a_in.clone(), a_code, spec.guards[0]));
        let holds = implies(&reach, &and(&[a_in, i_in, r_in]));
        if let Some(witnesses) = &mut self.witnesses {
            witnesses.push(Obligation {
                holds: holds.clone(),
                phase: Phase::Entry(spec),
                start: Some(st.clone()),
                end: st.clone(),
                guard,
                stability: None,
            });
        }
        self.obligations.push(holds);
        // the head
        let (mut vars, mut mem) = (BTreeSet::new(), false);
        for s in [b, r] {
            self.writes(s, &mut vars, &mut mem, &mut Vec::new());
        }
        // a slot scoped inside the loop keeps its head word (shown below)
        let mut kept = Vec::new();
        for x in &spec.scoped {
            let at = (self.entry.names.iter()).position(|n| n.text == *x);
            let at = at.ok_or_else(|| SpecError::Shape(format!("no store word `{x}`")))?;
            vars.remove(&at);
            kept.push(at);
        }
        let n = self.heads;
        self.heads += 1;
        let mut head = st.fresh();
        for &v in &vars {
            let w = self.x.script().declare(&format!("h{n}_{v}"), Sort::Bv(32));
            head.store[v] = w;
        }
        if let (true, Some(m)) = (mem, st.mem.as_ref()) {
            let array = self.x.script().declare(&format!("hm{n}"), Sort::Mem);
            head.mem = Some(Mem {
                array,
                size: m.size.clone(),
            });
        }
        let [i_h, r_h, v_h] = self.clauses(spec, &head)?;
        // the body and the exit condition
        let go = self.x.bool(and(&[reach, i_h, r_h]))?;
        let (body, vb) = self.run(at, b, &head, go)?;
        let y = body.fresh();
        let (c_ok, c_code) = self.passes(c, &y, None)?;
        let done = self.x.bool(truth(&self.x.eval(c, &y.store)?))?;
        let holds = implies(&vb, &and(&[body.ok.clone(), c_ok.clone()]));
        if let Some(witnesses) = &mut self.witnesses {
            witnesses.push(Obligation {
                holds: holds.clone(),
                phase: Phase::Body(spec),
                start: Some(head.clone()),
                end: body.clone(),
                guard: Some((c_ok.clone(), c_code, spec.guards[1])),
                stability: None,
            });
        }
        self.obligations.push(holds);
        // the back edge
        let ran = [vb.clone(), body.ok.clone(), c_ok.clone()];
        let go = self
            .x
            .bool(and(&[ran.to_vec(), vec![not(&done)]].concat()))?;
        let (back, vr) = self.run(at, r, &y, go)?;
        let z = back.fresh();
        let (a_back, a_code) = self.passes(a, &z, Some(false))?;
        let parks = (z.parks.iter().zip(&head.parks)).map(|(p, q)| eq(p, q));
        let [i_b, r_b, v_b] = self.clauses(spec, &z)?;
        let guard = self
            .witnesses
            .as_ref()
            .map(|_| (a_back.clone(), a_code, spec.guards[0]));
        let mut step = vec![back.ok.clone(), a_back];
        step.extend(parks);
        step.extend(kept.iter().map(|&v| eq(&z.store[v], &head.store[v])));
        let stability = self.witnesses.as_ref().map(|_| and(&step[2..]));
        step.extend([i_b, r_b, app("bvult", &[&v_b, &v_h])]);
        let holds = implies(&vr, &and(&step));
        if let Some(witnesses) = &mut self.witnesses {
            witnesses.push(Obligation {
                holds: holds.clone(),
                phase: Phase::Back(spec),
                start: Some(head),
                end: back,
                guard,
                stability,
            });
        }
        self.obligations.push(holds);
        // the exit
        let exits = self.x.bool(and(&[ran.to_vec(), vec![done]].concat()))?;
        let v = self.x.bool(ite(&st.ok, &exits, &valid))?;
        let out = Out {
            ok: st.ok.clone(),
            stop: st.stop.clone(),
            ..body
        };
        Ok((out, v))
    }

    /// The words `c` writes (through calls too), and whether it exchanges
    /// with the data memory.
    fn writes(&self, c: &Stmt, vars: &mut BTreeSet<usize>, mem: &mut bool, stack: &mut Vec<usize>) {
        match c {
            Stmt::Upd(_, x, _) | Stmt::Mxor(x, _) | Stmt::Burn(x) => {
                vars.insert(*x);
            }
            Stmt::Exch(x, _) => {
                vars.insert(*x);
                *mem = true;
            }
            Stmt::Seq(a, b) | Stmt::If { t: a, f: b, .. } | Stmt::Loop { b: a, r: b, .. } => {
                self.writes(a, vars, mem, stack);
                self.writes(b, vars, mem, stack);
            }
            Stmt::Call(p) | Stmt::Uncall(p) => {
                if stack.contains(p) {
                    return;
                }
                stack.push(*p);
                if let Some(body) = self.core.procs.get(*p) {
                    self.writes(body, vars, mem, stack);
                }
                stack.pop();
            }
            Stmt::Skip | Stmt::Park(..) | Stmt::Wake(..) | Stmt::Unburn(_) => {}
        }
    }
}
