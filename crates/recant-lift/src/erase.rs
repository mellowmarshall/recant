//! The closed-form erase (#762): a lifted program `C; out ^= r; E` whose
//! erase half `E` gives every ancilla its 0 back from the inputs, the
//! outputs and the ancillas not yet erased, in place of the uncompute half
//! `inv(C)`. It is still the copy contract, `(x, 0, 0) -> (x, f(x), 0)`;
//! only the program that meets it is shorter. `inv(C)` runs the loop again
//! backward, pass by pass; `E` reads the loop's end state once: the counter
//! and the counter phi are closed-form words, the loop's clean temporaries
//! are 0 already, and each other state word is in an output.
//!
//! **When.** The copy contract, no unrolled loop, exactly one in-place loop
//! emitted (no tail-duplicated copy), no stored array word, and the loop's
//! stated pass count ([`crate::trips`]) a counter by 1 to a constant
//! (`1 <= n <=` [`crate::trips::MAX_PASSES`]) or a slice counter to the
//! slice's length. `C` must change no input: the lifter walks the function
//! again with the inputs kept ([`crate::walk::Walk`]'s `preserve_inputs`)
//! when the first walk updated one in place. On any failure here the lifter
//! keeps `inv(C)` of its first walk, so every other program is unchanged.
//!
//! **How.** `C` and the copies run symbolically, path by path (each `if`
//! of `C` forks; its condition and the versions of the variables it reads
//! are recorded). Each variable is a word known as a term (`Known`: an
//! expression over the inputs and the atoms, never another known word), an
//! atom (an input, or a loop state word after its loop: itself), or
//! unknown. A term is the statement's expression with each variable's own
//! term put in, never simplified; an atom `x` is erased only by `x ^= o`
//! with `o` known as `x`, or `x ^= o ^ K` with `o` known as `x ^ K`.
//! A write to an atom makes every term that reads it unknown. After the
//! loop `from k == 0 do B loop R until x == e`: `k` is the pass count (the
//! stated `n`, or the slice's length input), `x` is `e` (the exit test
//! holds), each clean temporary is 0 and each other state word an atom.
//! `E` then mirrors `C` in reverse: each variable is erased after the last
//! statement of its scope that writes it (an `if` of `C` becomes `if c then
//! Et else Ef fi c` on the same condition, each arm erasing the variables
//! only that arm writes), with `x ^= o` for an output `o` known as `x`'s
//! term, `x ^= t` for its term `t`, `x -= t` for the counter and the
//! counter phi, or `x ^= o [^ K]` for an atom `x` that an output holds
//! (masked by `K`). Each erase statement is run on every path and must
//! leave its variable 0; at the end every ancilla must be 0 on every path.
//! A countdown loop (#787, `crate::inplace`) is `from i == 0 do rem -= 1;
//! B loop R until rem == 0`: `i`, the counter phi, is the slice's length
//! after it and `rem` is 0, so only `i -= len` erases.
//!
//! The lifter is untrusted: recant-smt's structural check
//! (`lift_struct_erase`) checks `E` by its own rules, and the `lift-sim`
//! certificate proves the whole program's end state against LLVM.

use crate::llvm::Function;
use crate::ops;
use crate::trips::{Form, MAX_PASSES, Trip};
use crate::walk::{Role, update};
use recant_ast::ast::{BinOp, Expr, ExprKind, Stmt, StmtKind, UpdateOp};
use recant_ast::span::Span;
use std::collections::HashMap;

/// The most paths `C` may fork into.
const MAX_PATHS: usize = 64;
/// The largest term a word may be known as.
const MAX_TERM: usize = 4096;

/// What a word is known as.
#[derive(Clone, Debug, PartialEq)]
enum Sym {
    Known(Expr),
    Atom,
    Unknown,
}

/// An `if` decided: its condition, the versions it read, the arm.
type Decided = (Expr, Vec<(String, u32)>, bool);

/// One path's words.
#[derive(Clone)]
struct State {
    syms: HashMap<String, Sym>,
    ver: HashMap<String, u32>,
    /// Each `if` decided: its condition, the versions it read, the arm.
    decided: Vec<Decided>,
}

/// What [`build`] reads.
pub(crate) struct Input<'a> {
    /// The LLVM parameters, in input order.
    pub(crate) params: Vec<String>,
    pub(crate) inputs: &'a [String],
    pub(crate) outs: &'a [String],
    pub(crate) ancillas: &'a [(String, Role)],
    pub(crate) compute: &'a [Stmt],
    pub(crate) copies: &'a [Stmt],
    pub(crate) trip: &'a Trip,
}

/// The one loop's stated pass count when the erase may apply (module doc).
pub(crate) fn eligible<'t>(f: &Function, tops: usize, trips: &'t [Trip]) -> Option<&'t Trip> {
    let stored = f
        .memory
        .as_ref()
        .is_some_and(|m| m.words.iter().any(|w| w.stored));
    let [t] = trips else { return None };
    let wide = |phi: &str| {
        let mut phis = f.blocks.iter().flat_map(|b| &b.phis);
        phis.any(|p| p.name == phi && p.width == 32)
    };
    // a 32-bit counter phi, as the checker's forms ask (`lift_erase_loop`)
    let ok = match &t.passes.as_ref().ok()?.form {
        Form::Counter { phi, step: 1, .. } => {
            wide(phi) && (1..=MAX_PASSES).contains(&t.passes.as_ref().ok()?.n)
        }
        Form::SliceLen { phi, .. } => wide(phi),
        _ => false,
    };
    (ok && tops == 1 && !stored).then_some(t)
}

/// Does a statement of `body` write an input of `inputs`?
pub(crate) fn writes_input(body: &[Stmt], inputs: &[String]) -> bool {
    writes(body).iter().any(|v| inputs.contains(v))
}

/// The erase half of `inp` (module doc), or `None`.
pub(crate) fn build(inp: &Input<'_>) -> Option<Vec<Stmt>> {
    let count = inp.trip.passes.as_ref().ok()?;
    let k_exit = match &count.form {
        Form::Counter { .. } => ops::lit(u32::try_from(count.n).ok()?),
        Form::SliceLen { len, .. } => {
            ops::var(&inp.inputs[inp.params.iter().position(|p| p == len)?])
        }
        _ => return None,
    };
    let e = Eng { inp, k_exit };
    let mut init = State {
        syms: HashMap::new(),
        ver: HashMap::new(),
        decided: Vec::new(),
    };
    for v in inp.inputs {
        init.syms.insert(v.clone(), Sym::Atom);
    }
    for v in inp.outs.iter().chain(inp.ancillas.iter().map(|(v, _)| v)) {
        init.syms.insert(v.clone(), Sym::Known(ops::lit(0)));
    }
    let paths = e.run(inp.compute, vec![init], false)?;
    let paths = e.run(inp.copies, paths, true)?;
    let (out, paths) = e.synth(inp.compute, paths)?;
    let all_zero = paths
        .iter()
        .all(|st| inp.ancillas.iter().all(|(v, _)| zero(&st.syms[v])));
    all_zero.then_some(out)
}

struct Eng<'a> {
    inp: &'a Input<'a>,
    k_exit: Expr,
}

fn zero(s: &Sym) -> bool {
    matches!(
        s,
        Sym::Known(Expr {
            kind: ExprKind::Lit(0),
            ..
        })
    )
}

/// `e` with no spans.
fn bare(e: &Expr) -> Expr {
    let kind = match &e.kind {
        ExprKind::Lit(v) => ExprKind::Lit(*v),
        ExprKind::Var(n) => return ops::var(&n.text),
        ExprKind::Bin(op, a, b) => ExprKind::Bin(*op, Box::new(bare(a)), Box::new(bare(b))),
        ExprKind::Not(a) => ExprKind::Not(Box::new(bare(a))),
        ExprKind::Shift(op, a, k) => ExprKind::Shift(*op, Box::new(bare(a)), *k),
        ExprKind::Wide(lane, args) => ExprKind::Wide(*lane, Box::new(args.each_ref().map(bare))),
    };
    Expr {
        kind,
        span: Span::default(),
    }
}

/// The variables `e` reads.
fn vars(e: &Expr, out: &mut Vec<String>) {
    match &e.kind {
        ExprKind::Lit(_) => {}
        ExprKind::Var(n) => out.push(n.text.clone()),
        ExprKind::Bin(_, a, b) => {
            vars(a, out);
            vars(b, out);
        }
        ExprKind::Not(a) | ExprKind::Shift(_, a, _) => vars(a, out),
        ExprKind::Wide(_, args) => args.iter().for_each(|a| vars(a, out)),
    }
}

/// The variables `body` writes, its `if`s and loops included.
fn writes(body: &[Stmt]) -> Vec<String> {
    let mut out = Vec::new();
    for s in body {
        match &s.kind {
            StmtKind::Update { x, .. } | StmtKind::Mem { x, .. } => out.push(x.text.clone()),
            StmtKind::Park { x, .. }
            | StmtKind::Wake { x, .. }
            | StmtKind::Burn(x)
            | StmtKind::InExch(x)
            | StmtKind::InEnd(x) => out.push(x.text.clone()),
            StmtKind::Swap(a, b) => out.extend([a.text.clone(), b.text.clone()]),
            StmtKind::If { t, f, .. } => out.extend(writes(t).into_iter().chain(writes(f))),
            StmtKind::Loop { b, r, .. } => out.extend(writes(b).into_iter().chain(writes(r))),
            StmtKind::OutCommit(_) | StmtKind::Skip | StmtKind::Call(_) | StmtKind::Uncall(_) => {}
        }
    }
    out
}

/// `(s ^ K) ^ K` is `s`: only where an atom is erased, `x ^= o ^ K` with
/// `o` known as `x ^ K`.
fn cancel(t: Expr) -> Expr {
    if let ExprKind::Bin(BinOp::Xor, a, b) = &t.kind
        && let ExprKind::Bin(BinOp::Xor, s, k) = &a.kind
        && matches!(k.kind, ExprKind::Lit(_))
        && k == b
    {
        return (**s).clone();
    }
    t
}

fn subst(st: &State, e: &Expr) -> Option<Expr> {
    let kind = match &e.kind {
        ExprKind::Lit(v) => return Some(ops::lit(*v)),
        ExprKind::Var(n) => {
            return match st.syms.get(&n.text)? {
                Sym::Atom => Some(ops::var(&n.text)),
                Sym::Known(t) => Some(t.clone()),
                Sym::Unknown => None,
            };
        }
        ExprKind::Bin(op, a, b) => {
            ExprKind::Bin(*op, Box::new(subst(st, a)?), Box::new(subst(st, b)?))
        }
        ExprKind::Not(a) => ExprKind::Not(Box::new(subst(st, a)?)),
        ExprKind::Shift(op, a, k) => ExprKind::Shift(*op, Box::new(subst(st, a)?), *k),
        ExprKind::Wide(lane, args) => {
            let [a0, a1, b0, b1] = &**args;
            let args = [
                subst(st, a0)?,
                subst(st, a1)?,
                subst(st, b0)?,
                subst(st, b1)?,
            ];
            ExprKind::Wide(*lane, Box::new(args))
        }
    };
    Some(Expr {
        kind,
        span: Span::default(),
    })
}

/// Write `new` into `x` on `st`: a term that read `x` as an atom is unknown.
fn write(st: &mut State, x: &str, new: Sym) {
    if st.syms.get(x) == Some(&Sym::Atom) {
        for s in st.syms.values_mut() {
            if matches!(s, Sym::Known(t) if ops::reads(t, x)) {
                *s = Sym::Unknown;
            }
        }
    }
    st.syms.insert(x.to_string(), new);
    *st.ver.entry(x.to_string()).or_default() += 1;
}

/// `x op= e` on `st`.
fn step(st: &mut State, op: UpdateOp, x: &str, e: &Expr) {
    let t = subst(st, e).filter(|t| ops::size(t) <= MAX_TERM);
    let old = st.syms.get(x).cloned().unwrap_or(Sym::Unknown);
    let new = match (op, &old, t) {
        (UpdateOp::Xor | UpdateOp::Add, o, Some(t)) if zero(o) => Sym::Known(t),
        (UpdateOp::Xor | UpdateOp::Sub, Sym::Known(c), Some(t)) if *c == t => {
            Sym::Known(ops::lit(0))
        }
        (UpdateOp::Xor, Sym::Atom, Some(t)) if cancel(t.clone()) == ops::var(x) => {
            Sym::Known(ops::lit(0))
        }
        _ => Sym::Unknown,
    };
    write(st, x, new);
}

impl Eng<'_> {
    fn role(&self, v: &str) -> Option<Role> {
        self.inp
            .ancillas
            .iter()
            .find(|(a, _)| a == v)
            .map(|(_, r)| *r)
    }

    /// Run `body` on each path (`copy`: the copies, which alone write an
    /// output); `None` on a statement the erase does not take.
    fn run(&self, body: &[Stmt], mut paths: Vec<State>, copy: bool) -> Option<Vec<State>> {
        for s in body {
            let mut next = Vec::new();
            for mut st in paths {
                match &s.kind {
                    StmtKind::OutCommit(_) | StmtKind::Skip => next.push(st),
                    StmtKind::Update { op, x, e } => {
                        let out = self.inp.outs.contains(&x.text);
                        if self.inp.inputs.contains(&x.text) || out != copy {
                            return None;
                        }
                        step(&mut st, *op, &x.text, e);
                        next.push(st);
                    }
                    StmtKind::Mem { x, .. } => {
                        let out = self.inp.outs.contains(&x.text);
                        if self.inp.inputs.contains(&x.text) || out != copy {
                            return None;
                        }
                        write(&mut st, &x.text, Sym::Unknown);
                        next.push(st);
                    }
                    StmtKind::If { c, t, f, d } => next.extend(self.branch(st, (c, t, f, d))?),
                    StmtKind::Loop { a, b, r, c } => {
                        self.summary(&mut st, (a, b, r, c))?;
                        next.push(st);
                    }
                    _ => return None,
                }
            }
            if next.len() > MAX_PATHS {
                return None;
            }
            paths = next;
        }
        Some(paths)
    }

    /// `if c then t else f fi d` of `C` on `st`: both arms, each recorded.
    fn branch(
        &self,
        st: State,
        (c, t, f, d): (&Expr, &[Stmt], &[Stmt], &Expr),
    ) -> Option<Vec<State>> {
        let (c, d) = (bare(c), bare(d));
        let mut read = Vec::new();
        vars(&c, &mut read);
        let snap = |st: &State| -> Vec<(String, u32)> {
            let ver = |v: &String| st.ver.get(v).copied().unwrap_or(0);
            read.iter().map(|v| (v.clone(), ver(v))).collect()
        };
        let at = snap(&st);
        if c != d || st.decided.iter().any(|(e, s, _)| *e == c && *s == at) {
            return None;
        }
        let mut out = Vec::new();
        for (arm, taken) in [(t, true), (f, false)] {
            let mut s = st.clone();
            s.decided.push((c.clone(), at.clone(), taken));
            for end in self.run(arm, vec![s], false)? {
                if snap(&end) != at {
                    return None;
                }
                out.push(end);
            }
        }
        Some(out)
    }

    /// The loop's end state on `st` (module doc).
    fn summary(
        &self,
        st: &mut State,
        (a, b, r, c): (&Expr, &[Stmt], &[Stmt], &Expr),
    ) -> Option<()> {
        let ExprKind::Bin(BinOp::Eq, kv, z) = &a.kind else {
            return None;
        };
        let (ExprKind::Var(k), ExprKind::Lit(0)) = (&kv.kind, &z.kind) else {
            return None;
        };
        let ExprKind::Bin(BinOp::Eq, xv, end) = &c.kind else {
            return None;
        };
        let ExprKind::Var(x) = &xv.kind else {
            return None;
        };
        let mut written = writes(b);
        written.extend(writes(r));
        written.sort();
        written.dedup();
        let mut read = Vec::new();
        vars(end, &mut read);
        let x_exit = subst(st, end)?;
        if !zero(st.syms.get(&k.text)?) || read.iter().any(|v| written.contains(v)) {
            return None;
        }
        for v in &written {
            let new = match self.role(v)? {
                _ if *v == k.text => Sym::Known(self.k_exit.clone()),
                Role::Carried | Role::Down if *v == x.text => Sym::Known(x_exit.clone()),
                Role::Temp => Sym::Known(ops::lit(0)),
                Role::Carried => Sym::Atom,
                _ => return None,
            };
            write(st, v, new);
        }
        Some(())
    }

    /// The erase of `C`'s scope `scope` on `paths` (module doc).
    fn synth(&self, scope: &[Stmt], mut paths: Vec<State>) -> Option<(Vec<Stmt>, Vec<State>)> {
        let mut out = Vec::new();
        let ws: Vec<Vec<String>> = scope
            .iter()
            .map(|s| writes(std::slice::from_ref(s)))
            .collect();
        for idx in (0..scope.len()).rev() {
            let later = |v: &String| ws[idx + 1..].iter().any(|w| w.contains(v));
            if let StmtKind::If { c, t, f, .. } = &scope[idx].kind {
                let elsewhere =
                    |v: &String| (0..scope.len()).any(|j| j != idx && ws[j].contains(v));
                if ws[idx].iter().any(elsewhere) {
                    return None;
                }
                let c = bare(c);
                let (mut pt, mut pf) = (Vec::new(), Vec::new());
                for st in paths {
                    match arm(&st, &c)? {
                        true => pt.push(st),
                        false => pf.push(st),
                    }
                }
                let (et, pt) = self.synth(t, pt)?;
                let (ef, pf) = self.synth(f, pf)?;
                out.push(crate::walk::stmt(StmtKind::If {
                    c: c.clone(),
                    t: et,
                    f: ef,
                    d: c,
                }));
                paths = pt.into_iter().chain(pf).collect();
                continue;
            }
            let mut vs: Vec<String> = Vec::new();
            for v in &ws[idx] {
                if self.role(v).is_some() && !later(v) && !vs.contains(v) {
                    vs.push(v.clone());
                }
            }
            // a loop's state atoms first, then the counter phi, the counter
            if let StmtKind::Loop { a, c, .. } = &scope[idx].kind {
                let named = |e: &Expr, v: &str| matches!(&e.kind, ExprKind::Bin(_, x, _) if matches!(&x.kind, ExprKind::Var(n) if n.text == v));
                vs.sort_by_key(|v| (named(a, v), named(c, v)));
            }
            for v in vs {
                let counted = match &scope[idx].kind {
                    StmtKind::Loop { a, c, .. } => [a, c].iter().any(|e| {
                        matches!(&e.kind, ExprKind::Bin(_, x, _) if matches!(&x.kind, ExprKind::Var(n) if n.text == v))
                    }),
                    _ => false,
                };
                self.erase(&v, counted, &mut paths, &mut out)?;
            }
        }
        Some((out, paths))
    }

    /// The statement that gives `v` its 0 on every path of `paths`, run.
    fn erase(
        &self,
        v: &str,
        counted: bool,
        paths: &mut [State],
        out: &mut Vec<Stmt>,
    ) -> Option<()> {
        if paths.iter().all(|st| zero(&st.syms[v])) {
            return Some(());
        }
        let on_all = |o: &String, t: &Expr| {
            paths
                .iter()
                .all(|st| st.syms.get(o) == Some(&Sym::Known(t.clone())))
        };
        let s = match paths.first()?.syms.get(v)? {
            Sym::Known(t) if counted => update(UpdateOp::Sub, v, t.clone()),
            Sym::Known(t) => match self.inp.outs.iter().find(|o| on_all(o, t)) {
                Some(o) => update(UpdateOp::Xor, v, ops::var(o)),
                None => update(UpdateOp::Xor, v, t.clone()),
            },
            Sym::Atom => {
                let plain = ops::var(v);
                let masked = |o: &String| {
                    paths.first().and_then(|st| match st.syms.get(o) {
                        Some(Sym::Known(Expr {
                            kind: ExprKind::Bin(BinOp::Xor, a, k),
                            ..
                        })) if **a == plain && matches!(k.kind, ExprKind::Lit(_)) => {
                            Some((**k).clone())
                        }
                        _ => None,
                    })
                };
                match self.inp.outs.iter().find(|o| on_all(o, &plain)) {
                    Some(o) => update(UpdateOp::Xor, v, ops::var(o)),
                    None => {
                        let (o, k) = self
                            .inp
                            .outs
                            .iter()
                            .find_map(|o| masked(o).map(|k| (o, k)))?;
                        update(UpdateOp::Xor, v, ops::bin(BinOp::Xor, ops::var(o), k))
                    }
                }
            }
            Sym::Unknown => return None,
        };
        let StmtKind::Update { op, x, e } = &s.kind else {
            return None;
        };
        for st in paths.iter_mut() {
            step(st, *op, &x.text, e);
            if !zero(&st.syms[v]) {
                return None;
            }
        }
        out.push(s);
        Some(())
    }
}

/// The arm `st` took at the `if` on `c` whose read variables are unchanged
/// since.
fn arm(st: &State, c: &Expr) -> Option<bool> {
    st.decided.iter().find_map(|(e, snap, taken)| {
        let same = snap
            .iter()
            .all(|(v, n)| st.ver.get(v).copied().unwrap_or(0) == *n);
        (e == c && same).then_some(*taken)
    })
}
