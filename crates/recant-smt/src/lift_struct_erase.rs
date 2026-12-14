//! The closed-form erase in the structural lift check (#762,
//! [`crate::lift_struct`]): a lifted program `C; out op= r; E` whose last
//! half `E` is no `inv(C)` (`Lifted::erased`, recant-lift's `erase`).
//! Trusted code, pinned by the `lift_erase` tests. `C` and the copies are
//! checked against LLVM as for every copy program; this file checks that
//! `E` leaves every ancilla 0 and changes no input, by its own rules,
//! written apart from the lifter's.
//!
//! **What it refuses.** An unrolled loop, other than one stated loop
//! header, a stored or run-time-written array word, a memory exchange or
//! write to an input in `C`, an `E` that holds a loop, a call, a memory
//! access, a park, a wake, a burn or a swap, or that writes an input or an
//! output, and a loop that is in neither form of [`crate::lift_erase_loop`]
//! (read from the checker's own reading; the lifter's stated pass count is
//! never read).
//!
//! **The rules.** `C`, the copies and `E` run symbolically, path by path.
//! Each variable is `Known(t)` (its word is the term `t`'s, over inputs and
//! atoms only), an atom (an input, or a loop state word after its loop:
//! its word is itself), or unknown; the inputs start as atoms, every other
//! variable as `Known(0)`.
//! - `x ^= e` (or `x += e`) on a `Known(0)` `x` makes it `Known(e')`, `e'`
//!   being `e` with each variable's term put in (no algebraic
//!   simplification: terms are compared by exact syntactic equality). So an
//!   exit fact `x == t` holds only for an `x` that was 0 before its write.
//! - `x ^= e` or `x -= e` on a `Known(t)` `x` with `e' == t` makes it
//!   `Known(0)`; on an atom `x`, `x ^= o` with `o` known as `x`, or
//!   `x ^= o ^ K` with `o` known as `x ^ K` (`K` a literal), does. Any other
//!   update makes `x` unknown.
//! - A write to an atom makes each term that reads it unknown: a term's
//!   variables are unchanged from the fact to its use, and none is erased.
//! - The loop `from k == 0 do B loop R until x == e` (`k` the checker's own
//!   counter, [`crate::lift_loop`]): after it, `k` is the count of the loop's
//!   form (the lemma, [`crate::lift_erase_loop::lemma`], into the lemmas);
//!   `x`, a state variable, is `e'` (the exit test holds); each clean
//!   temporary is 0 (the loop's check gives it back its 0 each pass); every
//!   other state variable is an atom. `B` and `R` write nothing else.
//! - The countdown loop `from i == 0 do rem -= 1; B loop R until rem == 0`
//!   of a slice loop (#787, [`crate::lift_loop_down`]), `rem` `Known(len)`
//!   on entry: after it, `i` (the counter phi's ancilla) is the length and
//!   `rem` is 0 (the lemma, [`crate::lift_erase_loop::down_lemma`]); the
//!   rest as above.
//! - `if c then T else F fi c` in `C` forks: each path records `c` and the
//!   writes so far of each variable `c` reads. In `E` an `if c` takes the
//!   arm its path took at that record, and only when no variable `c` reads
//!   was written since; `E` branches on nothing else. In both, no arm writes
//!   a variable `c` reads, so `fi c` holds.
//!
//! At the end of `E`, every ancilla (each variable after the outputs) must
//! be `Known(0)` on every path. By core's semantics each rule keeps every
//! fact true, so the run ends with the inputs as they were, `out` the copy
//! of the result (`C` neither reads nor writes it, `E` does not write it)
//! and every ancilla 0.

use crate::lift_erase_loop::{self, Form};
use crate::lift_struct_path::St;
use recant_ast::ast::{BinOp, Expr, ExprKind, MemOp, Stmt, StmtKind, UpdateOp};
use recant_lift::ops;
use std::collections::{HashMap, HashSet};

/// The most paths the check follows.
const MAX_PATHS: usize = 64;
/// The largest term it keeps.
const MAX_TERM: usize = 4096;

/// An in-place loop the check met ([`crate::lift_loop`]): its counter, its
/// state variables, its clean temporaries and, in the countdown form
/// ([`crate::lift_loop_down`]), its countdown (the counter is then the
/// counter phi's ancilla, a state variable).
#[derive(Clone, Debug)]
pub(crate) struct Seen {
    pub(crate) k: String,
    pub(crate) state: HashSet<String>,
    pub(crate) temps: Vec<String>,
    pub(crate) down: Option<String>,
}

#[derive(Clone, Debug, PartialEq)]
enum Sym {
    Known(Expr),
    Atom,
    Unknown,
}

#[derive(Clone, Copy, PartialEq)]
enum Phase {
    Compute,
    Copy,
    Erase,
}

/// An `if` of `C`: its condition, the writes it read, its arm.
type Took = (Expr, Vec<(String, usize)>, bool);

#[derive(Clone)]
struct Run {
    syms: HashMap<String, Sym>,
    writes: HashMap<String, usize>,
    /// Each `if` of `C`: its condition, the writes it read, its arm.
    took: Vec<Took>,
}

struct Ck<'a> {
    inputs: &'a [&'a str],
    outs: &'a [&'a str],
    seen: &'a Seen,
    /// The loop's exit test's right side and the counter's exit term.
    end: Expr,
    count: Expr,
}

/// Check `E` (`erase`) after `C` (`c`) and the copies (`copies`) of the
/// erased `st.l` (module doc); `n` inputs, `k` outputs.
pub(crate) fn check(
    st: &mut St<'_>,
    (n, k): (usize, usize),
    c: &[Stmt],
    copies: &[Stmt],
    erase: &[Stmt],
) -> Result<(), String> {
    let (f, l) = (st.f, st.l);
    if !l.unrolled.is_empty() || l.headers.len() != 1 {
        return Err("an erased program has one in-place loop and no unrolled loop".into());
    }
    if f.memory
        .as_ref()
        .is_some_and(|m| m.written() || m.words.iter().any(|w| w.stored))
    {
        return Err("an erased program stores an array word".into());
    }
    let [seen] = st.seen.as_slice() else {
        return Err("an erased program's loop is not met once".into());
    };
    let h = &l.headers[0];
    let b = *st
        .index
        .get(h.block.as_str())
        .ok_or_else(|| format!("no block `%{}`", h.block))?;
    let form = lift_erase_loop::form(f, b, &h.facts)
        .ok_or("the erased program's loop is in no form of a closed-form exit")?;
    let (end, count) = match &form {
        Form::SliceLen { len, .. } => {
            let i = f
                .params
                .iter()
                .position(|p| p.name == *len)
                .ok_or("the slice's length is no parameter")?;
            (ops::var(st.vars[i]), ops::var(st.vars[i]))
        }
        Form::Counter { end, trips, .. } => (ops::lit(*end), ops::lit(*trips)),
    };
    let lemma = match (&seen.down, &form) {
        (None, _) => lift_erase_loop::lemma(&form)?,
        (Some(_), Form::SliceLen { .. }) => lift_erase_loop::down_lemma(1)?,
        (Some(_), _) => return Err("a countdown loop is no slice loop".into()),
    };
    st.lemmas.entry(lemma.query.clone()).or_insert(lemma);
    let vars = st.vars.clone();
    let ck = Ck {
        inputs: &vars[..n],
        outs: &vars[n..n + k],
        seen,
        end,
        count,
    };
    let mut start = Run {
        syms: HashMap::new(),
        writes: HashMap::new(),
        took: Vec::new(),
    };
    for (i, v) in vars.iter().enumerate() {
        let s = if i < n {
            Sym::Atom
        } else {
            Sym::Known(ops::lit(0))
        };
        start.syms.insert(v.to_string(), s);
    }
    let runs = ck.all(c, vec![start], Phase::Compute)?;
    let runs = ck.all(copies, runs, Phase::Copy)?;
    let runs = ck.all(erase, runs, Phase::Erase)?;
    for r in &runs {
        for v in &vars[n + k..] {
            if !zero(&r.syms[*v]) {
                return Err(format!("the erase half leaves `{v}` not 0"));
            }
        }
    }
    Ok(())
}

fn zero(s: &Sym) -> bool {
    matches!(s, Sym::Known(e) if e.kind == ExprKind::Lit(0))
}

fn reads(e: &Expr, out: &mut Vec<String>) {
    match &e.kind {
        ExprKind::Lit(_) => {}
        ExprKind::Var(n) => out.push(n.text.clone()),
        ExprKind::Bin(_, a, b) => {
            reads(a, out);
            reads(b, out);
        }
        ExprKind::Not(a) | ExprKind::Shift(_, a, _) => reads(a, out),
        ExprKind::Wide(_, args) => args.iter().for_each(|a| reads(a, out)),
    }
}

/// Every variable `body` writes, at any depth.
fn written(body: &[Stmt], out: &mut Vec<String>) {
    for s in body {
        match &s.kind {
            StmtKind::Update { x, .. } | StmtKind::Mem { x, .. } => out.push(x.text.clone()),
            StmtKind::Park { x, .. }
            | StmtKind::Wake { x, .. }
            | StmtKind::Burn(x)
            | StmtKind::InExch(x)
            | StmtKind::InEnd(x) => out.push(x.text.clone()),
            StmtKind::Swap(a, b) => out.extend([a.text.clone(), b.text.clone()]),
            StmtKind::If { t, f, .. } => {
                written(t, out);
                written(f, out);
            }
            StmtKind::Loop { b, r, .. } => {
                written(b, out);
                written(r, out);
            }
            StmtKind::OutCommit(_) | StmtKind::Skip | StmtKind::Call(_) | StmtKind::Uncall(_) => {}
        }
    }
}

/// `e` with each variable's term on `r` put in (`None`: one is unknown).
fn term(r: &Run, e: &Expr) -> Option<Expr> {
    Some(match &e.kind {
        ExprKind::Lit(v) => ops::lit(*v),
        ExprKind::Var(x) => match r.syms.get(&x.text)? {
            Sym::Atom => ops::var(&x.text),
            Sym::Known(t) => t.clone(),
            Sym::Unknown => return None,
        },
        ExprKind::Bin(op, a, b) => ops::bin(*op, term(r, a)?, term(r, b)?),
        ExprKind::Not(a) => ops::not(term(r, a)?),
        ExprKind::Shift(op, a, k) => Expr {
            kind: ExprKind::Shift(*op, Box::new(term(r, a)?), *k),
            span: Default::default(),
        },
        ExprKind::Wide(..) => return None,
    })
    .filter(|t| ops::size(t) <= MAX_TERM)
}

/// `x` gets `new` on `r`; a term that read the atom `x` is unknown.
fn set(r: &mut Run, x: &str, new: Sym) {
    if r.syms.get(x) == Some(&Sym::Atom) {
        for s in r.syms.values_mut() {
            if let Sym::Known(t) = s
                && ops::reads(t, x)
            {
                *s = Sym::Unknown;
            }
        }
    }
    r.syms.insert(x.to_string(), new);
    *r.writes.entry(x.to_string()).or_default() += 1;
}

/// Is `e` on `r` the template that erases the atom `x`: `o` known as `x`,
/// or `o ^ K` with `o` known as `x ^ K`?
fn erases_atom(r: &Run, x: &str, e: &Expr) -> bool {
    let known = |o: &str, want: &Expr| r.syms.get(o) == Some(&Sym::Known(want.clone()));
    match &e.kind {
        ExprKind::Var(o) => known(&o.text, &ops::var(x)),
        ExprKind::Bin(BinOp::Xor, o, k) => match (&o.kind, &k.kind) {
            (ExprKind::Var(o), ExprKind::Lit(_)) => {
                known(&o.text, &ops::bin(BinOp::Xor, ops::var(x), (**k).clone()))
            }
            _ => false,
        },
        _ => false,
    }
}

impl Ck<'_> {
    /// Run `body` in `phase` on each path.
    fn all(&self, body: &[Stmt], mut runs: Vec<Run>, phase: Phase) -> Result<Vec<Run>, String> {
        for s in body {
            let mut next = Vec::new();
            for r in runs {
                next.extend(self.one(s, r, phase)?);
            }
            if next.len() > MAX_PATHS {
                return Err(format!("more than {MAX_PATHS} paths"));
            }
            runs = next;
        }
        Ok(runs)
    }

    fn one(&self, s: &Stmt, mut r: Run, phase: Phase) -> Result<Vec<Run>, String> {
        let erase = phase == Phase::Erase;
        match &s.kind {
            StmtKind::OutCommit(_) | StmtKind::Skip => {}
            StmtKind::Update { op, x, e } => {
                let x = x.text.as_str();
                if self.inputs.contains(&x) {
                    return Err(format!("`{x}`, an input, is written"));
                }
                if self.outs.contains(&x) != (phase == Phase::Copy) {
                    return Err(format!(
                        "`{x}` is written outside the copies or is no output"
                    ));
                }
                let t = term(&r, e);
                let old = r.syms.get(x).cloned().unwrap_or(Sym::Unknown);
                let new = match (op, &old, t) {
                    (UpdateOp::Xor | UpdateOp::Add, o, Some(t)) if zero(o) => Sym::Known(t),
                    (UpdateOp::Xor | UpdateOp::Sub, Sym::Known(w), Some(t)) if *w == t => {
                        Sym::Known(ops::lit(0))
                    }
                    (UpdateOp::Xor, Sym::Atom, _) if erases_atom(&r, x, e) => {
                        Sym::Known(ops::lit(0))
                    }
                    _ => Sym::Unknown,
                };
                set(&mut r, x, new);
            }
            StmtKind::Mem {
                op: MemOp::Xor, x, ..
            } if !erase => {
                let x = x.text.as_str();
                if self.inputs.contains(&x) || self.outs.contains(&x) != (phase == Phase::Copy) {
                    return Err(format!("the memory statement writes `{x}`"));
                }
                set(&mut r, x, Sym::Unknown);
            }
            StmtKind::If { c, t, f, d } if phase != Phase::Copy => {
                return self.branch(r, (c, t, f, d), phase);
            }
            StmtKind::Loop { a, b, r: back, c } if phase == Phase::Compute => {
                self.summary(&mut r, (a, b, back, c))?;
            }
            _ => {
                return Err(format!(
                    "the {} holds a statement the erase rules do not take",
                    if erase { "erase half" } else { "compute half" }
                ));
            }
        }
        Ok(vec![r])
    }

    fn branch(
        &self,
        r: Run,
        (c, t, f, d): (&Expr, &[Stmt], &[Stmt], &Expr),
        phase: Phase,
    ) -> Result<Vec<Run>, String> {
        if c != d {
            return Err("an `if` asserts another condition at its `fi`".into());
        }
        let mut names = Vec::new();
        reads(c, &mut names);
        let snap = |r: &Run| -> Vec<(String, usize)> {
            let n = |v: &String| r.writes.get(v).copied().unwrap_or(0);
            names.iter().map(|v| (v.clone(), n(v))).collect()
        };
        let at = snap(&r);
        let prior = r
            .took
            .iter()
            .find(|(e, s, _)| e == c && *s == at)
            .map(|x| x.2);
        let arms: Vec<(bool, &[Stmt])> = match (phase, prior) {
            (Phase::Erase, Some(taken)) => vec![(taken, if taken { t } else { f })],
            (Phase::Erase, None) => {
                return Err(
                    "the erase half branches on a condition the compute half did not".into(),
                );
            }
            (_, Some(_)) => return Err("the compute half branches twice on one condition".into()),
            _ => vec![(true, t), (false, f)],
        };
        let mut out = Vec::new();
        for (taken, arm) in arms {
            let mut s = r.clone();
            if phase == Phase::Compute {
                s.took.push((c.clone(), at.clone(), taken));
            }
            for end in self.all(arm, vec![s], phase)? {
                if snap(&end) != at {
                    return Err("an arm writes a variable its condition reads".into());
                }
                out.push(end);
            }
        }
        Ok(out)
    }

    /// The loop's end state on `r` (module doc).
    fn summary(
        &self,
        r: &mut Run,
        (a, b, back, c): (&Expr, &[Stmt], &[Stmt], &Expr),
    ) -> Result<(), String> {
        let sn = self.seen;
        if *a != ops::bin(BinOp::Eq, ops::var(&sn.k), ops::lit(0)) || !zero(&r.syms[&sn.k]) {
            return Err("the loop is not the one the check met, from a fresh counter".into());
        }
        let (x, x_end) = match &sn.down {
            Some(rem) => {
                let len = term(r, &self.end).map(Sym::Known);
                if r.syms.get(rem) != len.as_ref() {
                    return Err("the countdown is not the slice's length on entry".into());
                }
                if *c != ops::bin(BinOp::Eq, ops::var(rem), ops::lit(0)) {
                    return Err("the countdown loop's exit test is not `rem == 0`".into());
                }
                (rem.clone(), Some(ops::lit(0)))
            }
            None => match &c.kind {
                ExprKind::Bin(BinOp::Eq, x, e) if **e == self.end => match &x.kind {
                    ExprKind::Var(x) if sn.state.contains(&x.text) => (x.text.clone(), None),
                    _ => return Err("the loop's exit test reads no state variable".into()),
                },
                _ => return Err("the loop's exit test is not its form's".into()),
            },
        };
        let mut ws = Vec::new();
        written(b, &mut ws);
        written(back, &mut ws);
        let mut read = Vec::new();
        reads(&self.end, &mut read);
        if read.iter().any(|v| ws.contains(v)) {
            return Err("the loop writes its exit's bound".into());
        }
        let x_end = match x_end {
            Some(z) => z,
            None => term(r, &self.end).ok_or("the loop's exit bound is unknown")?,
        };
        ws.sort();
        ws.dedup();
        for v in ws {
            let new = if v == sn.k {
                Sym::Known(self.count.clone())
            } else if v == x {
                Sym::Known(x_end.clone())
            } else if sn.temps.contains(&v) {
                Sym::Known(ops::lit(0))
            } else if sn.state.contains(&v) {
                Sym::Atom
            } else {
                return Err(format!(
                    "the loop writes `{v}`, no state, counter or temporary"
                ));
            };
            set(r, &v, new);
        }
        Ok(())
    }
}
