//! The structural lift check (#178): a loop-free lifted program is checked
//! against this crate's own LLVM reading ([`crate::llvm_ir`]) with no
//! solver; each rule instance it uses is a lemma ([`crate::lift_rules`]).
//! Trusted code, pinned by the `lift_checker` tests.
//!
//! **What it checks.** The program is one procedure, `C; out ^= r;
//! inv(C)`, with `inv` core.bend's (written here again, apart from the
//! lifter). `C` is walked in step with the function's control flow from
//! the entry:
//! - each instruction (`llvm.assume` aside, a precondition of the
//!   reading) is matched to its rule; the rule the lifter cites must be
//!   that rule; its statement must be exactly the rule's template on the
//!   operands' variables, into the value's own ancilla (a division: its
//!   steps on distinct scratch ancillas, the copy, the steps undone);
//! - each edge into a block copies each phi's incoming value into the
//!   phi's ancilla (a 0 incoming value: no copy, the ancilla is 0);
//! - a conditional branch is `if c then T else F fi c` on the condition's
//!   read; each arm is the edge's copies and the blocks up to the branch's
//!   immediate post-dominator, computed here;
//! - the return is at the top level, and `r` is its operand's read.
//!
//! On each path every ancilla is written at most once and only from 0
//! (`^=`), and a statement reads only values defined on the path, so each
//! ancilla holds its value's word from its write on: by each lemma, the
//! reading's bits zero-extended. The branch takes LLVM's arm (a poison
//! condition is undefined behaviour, a precondition of the reading) and
//! leaves its condition unchanged, so `fi c` holds. `out` gets the result;
//! `C` neither reads nor writes `out` or the inputs, so `inv(C)` (core's
//! inverse theorem) gives back the inputs and every ancilla 0.
//!
//! **Trusted beyond this file.** The lowering to R-MIR: the module must
//! equal `recant_mir::lower` of the program (the `lower` certificates
//! prove the lowering against core.bend).

use crate::cert::{Certificate, Claim};
use crate::lift_rules::{self, Matched, Template, operand, scratch};
use crate::llvm_ir::{Arg as LArg, Func, Term};
use recant_lift::Lifted;
use recant_lift::ops;
use recant_syntax::ast::{Expr, Stmt, StmtKind, UpdateOp};
use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};

/// What a check found.
#[derive(Clone, Debug, Default)]
pub struct Found {
    /// The lemmas of the rule instances, one per distinct query.
    pub lemmas: Vec<Certificate>,
    /// Rule instances matched (each emission, with tail duplication).
    pub instances: usize,
}

/// The walk's state.
struct St<'a> {
    f: &'a Func,
    l: &'a Lifted,
    index: HashMap<&'a str, usize>,
    ipdom: Vec<Option<usize>>,
    ancillas: HashSet<String>,
    scratch: HashSet<String>,
    value_vars: HashSet<String>,
    lemmas: BTreeMap<String, Certificate>,
    instances: usize,
}

/// One path's facts.
#[derive(Clone)]
struct Path {
    env: HashMap<String, String>,
    written: HashSet<String>,
}

/// The immediate post-dominator of each block of the acyclic `f`;
/// refused on a cycle.
fn ipdoms(f: &Func, index: &HashMap<&str, usize>) -> Result<Vec<Option<usize>>, String> {
    let n = f.blocks.len();
    let succ = |b: usize| -> Result<Vec<usize>, String> {
        let ls: Vec<&String> = match &f.blocks[b].term {
            Term::Br(l) => vec![l],
            Term::CondBr(_, t, e) => vec![t, e],
            Term::Ret(_) | Term::Beyond => vec![],
        };
        ls.iter()
            .map(|l| {
                index
                    .get(l.as_str())
                    .copied()
                    .ok_or(format!("no block `%{l}`"))
            })
            .collect()
    };
    // post-order by depth-first search, refusing a back edge
    let (mut state, mut post) = (vec![0u8; n], Vec::new());
    let mut stack = vec![(0usize, false)];
    while let Some((b, done)) = stack.pop() {
        if done {
            state[b] = 2;
            post.push(b);
            continue;
        }
        match state[b] {
            1 => return Err(format!("a cycle through `%{}`", f.blocks[b].label)),
            2 => continue,
            _ => {}
        }
        state[b] = 1;
        stack.push((b, true));
        for s in succ(b)? {
            match state[s] {
                1 => return Err(format!("a loop at `%{}`", f.blocks[s].label)),
                0 => stack.push((s, false)),
                _ => {}
            }
        }
    }
    let mut pdom: Vec<BTreeSet<usize>> = vec![BTreeSet::new(); n + 1];
    pdom[n].insert(n);
    for &b in &post {
        let ss = succ(b)?;
        let mut set = match ss.first() {
            None => pdom[n].clone(),
            Some(&s0) => ss.iter().fold(pdom[s0].clone(), |acc, s| {
                acc.intersection(&pdom[*s]).copied().collect()
            }),
        };
        set.insert(b);
        pdom[b] = set;
    }
    Ok((0..n)
        .map(|b| {
            pdom[b]
                .iter()
                .filter(|p| **p != b)
                .max_by_key(|p| pdom[**p].len())
                .copied()
                .filter(|p| *p != n)
        })
        .collect())
}

/// core.bend's `inv` of a statement list: each inverted, in reverse.
pub fn inv(body: &[Stmt]) -> Vec<Stmt> {
    body.iter()
        .rev()
        .map(|s| Stmt {
            span: s.span,
            kind: match &s.kind {
                StmtKind::Update { op, x, e } => StmtKind::Update {
                    op: match op {
                        UpdateOp::Add => UpdateOp::Sub,
                        UpdateOp::Sub => UpdateOp::Add,
                        UpdateOp::Xor => UpdateOp::Xor,
                        UpdateOp::Rotl => UpdateOp::Rotr,
                        UpdateOp::Rotr => UpdateOp::Rotl,
                    },
                    x: x.clone(),
                    e: e.clone(),
                },
                StmtKind::If { c, t, f, d } => StmtKind::If {
                    c: d.clone(),
                    t: inv(t),
                    f: inv(f),
                    d: c.clone(),
                },
                StmtKind::Loop { a, b, r, c } => StmtKind::Loop {
                    a: c.clone(),
                    b: inv(b),
                    r: inv(r),
                    c: a.clone(),
                },
                StmtKind::Call(p) => StmtKind::Uncall(p.clone()),
                StmtKind::Uncall(p) => StmtKind::Call(p.clone()),
                k @ (StmtKind::Skip | StmtKind::Swap(..)) => k.clone(),
            },
        })
        .collect()
}

fn xor(x: &str, e: Expr) -> Stmt {
    recant_lift::walk::update(UpdateOp::Xor, x, e)
}

fn renamed(s: &Stmt, to: &dyn Fn(&str) -> Option<String>) -> Result<Stmt, String> {
    match &s.kind {
        StmtKind::Update { op, x, e } => {
            let x = to(&x.text).ok_or(format!("`{}` is not renamed", x.text))?;
            Ok(recant_lift::walk::update(
                *op,
                &x,
                lift_rules::rename(e, to),
            ))
        }
        _ => Err("a template step is not an update".into()),
    }
}

impl St<'_> {
    fn read(&self, p: &Path, a: &LArg) -> Result<Expr, String> {
        Ok(match a {
            LArg::Local(n) => ops::var(p.env.get(n).ok_or(format!("`%{n}` is not defined"))?),
            LArg::Int(k) => ops::lit(*k as u32),
            LArg::Poison | LArg::Undef => ops::lit(0),
        })
    }

    /// The ancilla of LLVM value `n`, checked fresh on path `p`.
    fn fresh(&self, p: &Path, n: &str) -> Result<String, String> {
        let v = self
            .l
            .values
            .get(n)
            .ok_or(format!("`%{n}` has no ancilla"))?;
        if !self.ancillas.contains(v) || self.scratch.contains(v) || p.written.contains(v) {
            return Err(format!("`%{n}`'s ancilla `{v}` is not a fresh ancilla"));
        }
        Ok(v.clone())
    }

    fn next<'s>(&self, stmts: &'s [Stmt], at: &mut usize, what: &str) -> Result<&'s Stmt, String> {
        let s = stmts.get(*at).ok_or(format!("no statement for {what}"))?;
        *at += 1;
        Ok(s)
    }

    /// The copies of the edge from block `from` into block `to`.
    fn copies(
        &self,
        p: &mut Path,
        (from, to): (usize, usize),
        stmts: &[Stmt],
        at: &mut usize,
    ) -> Result<(), String> {
        let label = &self.f.blocks[from].label;
        for phi in &self.f.blocks[to].phis {
            let (a, _) = phi
                .incoming
                .iter()
                .find(|(_, l)| l == label)
                .ok_or(format!("`%{}` has no entry for `%{label}`", phi.name))?;
            let v = self.fresh(p, &phi.name)?;
            let e = self.read(p, a)?;
            if ops::eval(&e) != Some(0) {
                let want = xor(&v, e);
                let got = self.next(stmts, at, &format!("the copy into `%{}`", phi.name))?;
                if *got != want {
                    return Err(format!(
                        "the copy into `%{}` from `%{label}` is not `{v} ^= ` its value",
                        phi.name
                    ));
                }
            }
            p.written.insert(v.clone());
            p.env.insert(phi.name.clone(), v);
        }
        Ok(())
    }

    fn inst(
        &mut self,
        p: &mut Path,
        b: usize,
        k: usize,
        stmts: &[Stmt],
        at: &mut usize,
    ) -> Result<(), String> {
        let i = &self.f.blocks[b].insts[k];
        let Some(name) = &i.name else {
            return Ok(()); // llvm.assume: a precondition of the reading
        };
        let m: Matched = lift_rules::matched(i).map_err(|e| format!("`%{name}`: {e}"))?;
        let cited = self.l.rules.get(name).copied();
        if cited != Some(m.rule.name) {
            return Err(format!(
                "`%{name}`: the lifter cites {cited:?}, the rule is {}",
                m.rule.name
            ));
        }
        let t = self.fresh(p, name)?;
        let reads: Vec<Expr> = m
            .args
            .iter()
            .map(|(a, _)| self.read(p, a))
            .collect::<Result<_, _>>()?;
        let mut map: HashMap<String, String> = HashMap::new();
        for (j, e) in reads.iter().enumerate() {
            if let recant_syntax::ast::ExprKind::Var(n) = &e.kind {
                map.insert(operand(j), n.text.clone());
            }
        }
        match &m.template {
            Template::Expr(e) => {
                let e = lift_rules::rename(e, &|x| map.get(x).cloned());
                let ok = !ops::reads(&e, &t)
                    && *self.next(stmts, at, &format!("`%{name}`"))? == xor(&t, e);
                if !ok {
                    return Err(format!(
                        "`%{name}`: not its rule {}'s instance",
                        m.rule.name
                    ));
                }
            }
            Template::Divide(steps, result) => {
                let w = steps.len();
                for (j, st) in stmts.get(*at..*at + w).unwrap_or(&[]).iter().enumerate() {
                    let StmtKind::Update { x, .. } = &st.kind else {
                        return Err(format!("`%{name}`: a division step is not an update"));
                    };
                    let s = &x.text;
                    // an ancilla of no value, distinct from the operands
                    // and from the other steps' (every division's steps
                    // end with their scratch 0 again: their inverse)
                    let bad = !self.ancillas.contains(s)
                        || p.written.contains(s)
                        || self.value_vars.contains(s)
                        || map.values().any(|v| v == s);
                    if bad {
                        return Err(format!(
                            "`%{name}`: scratch `{s}` is not a fresh scratch ancilla"
                        ));
                    }
                    map.insert(scratch(w - 1 - j), s.clone());
                    self.scratch.insert(s.clone());
                }
                let to = |x: &str| map.get(x).cloned();
                let fwd: Vec<Stmt> = steps
                    .iter()
                    .map(|s| renamed(s, &to))
                    .collect::<Result<_, _>>()?;
                let mut want = fwd.clone();
                want.push(xor(&t, lift_rules::rename(result, &to)));
                want.extend(inv(&fwd));
                if stmts.get(*at..*at + want.len()) != Some(&want[..]) {
                    return Err(format!(
                        "`%{name}`: not its rule {}'s instance",
                        m.rule.name
                    ));
                }
                *at += want.len();
            }
        }
        self.instances += 1;
        let c = lift_rules::lemma(i, &m).map_err(|e| format!("`%{name}`: {e}"))?;
        self.lemmas.entry(c.query.clone()).or_insert(c);
        p.written.insert(t.clone());
        p.env.insert(name.clone(), t);
        Ok(())
    }

    /// The blocks from `cur` up to `stop` against `stmts` (from `at`); the
    /// returned operand's read at the return.
    fn region(
        &mut self,
        p: &mut Path,
        mut cur: usize,
        stop: Option<usize>,
        stmts: &[Stmt],
        at: &mut usize,
    ) -> Result<Option<Expr>, String> {
        loop {
            if Some(cur) == stop {
                return Ok(None);
            }
            for k in 0..self.f.blocks[cur].insts.len() {
                self.inst(p, cur, k, stmts, at)?;
            }
            let blk = &self.f.blocks[cur];
            let target = |l: &String| {
                self.index
                    .get(l.as_str())
                    .copied()
                    .ok_or(format!("no block `%{l}`"))
            };
            match &blk.term {
                Term::Ret(a) if stop.is_none() => return Ok(Some(self.read(p, a)?)),
                Term::Ret(_) | Term::Beyond => {
                    return Err(format!(
                        "`%{}`: a return inside a branch, or past an unrolling",
                        blk.label
                    ));
                }
                Term::Br(l) => {
                    let t = target(l)?;
                    self.copies(p, (cur, t), stmts, at)?;
                    cur = t;
                }
                Term::CondBr(c, tl, fl) => {
                    let (t, fb) = (target(tl)?, target(fl)?);
                    let join =
                        self.ipdom[cur].ok_or(format!("`%{}`: the arms never meet", blk.label))?;
                    let c = self.read(p, c)?;
                    let s = self.next(stmts, at, &format!("the branch of `%{}`", blk.label))?;
                    let StmtKind::If {
                        c: sc,
                        t: ta,
                        f: fa,
                        d,
                    } = &s.kind
                    else {
                        return Err(format!("`%{}`: the branch is not an `if`", blk.label));
                    };
                    if *sc != c || *d != c {
                        return Err(format!(
                            "`%{}`: the `if` is not on the condition",
                            blk.label
                        ));
                    }
                    let mut written = p.written.clone();
                    for (to, arm) in [(t, ta), (fb, fa)] {
                        let mut q = p.clone();
                        let mut j = 0;
                        self.copies(&mut q, (cur, to), arm, &mut j)?;
                        self.region(&mut q, to, Some(join), arm, &mut j)?;
                        if j != arm.len() {
                            return Err(format!(
                                "`%{}`: an arm has statements left over",
                                blk.label
                            ));
                        }
                        written.extend(q.written);
                    }
                    p.written = written;
                    for phi in &self.f.blocks[join].phis {
                        let v = self
                            .l
                            .values
                            .get(&phi.name)
                            .ok_or(format!("`%{}` has no ancilla", phi.name))?;
                        p.env.insert(phi.name.clone(), v.clone());
                    }
                    cur = join;
                }
            }
        }
    }
}

/// Check the loop-free lifted `l` against `f` (the reading of the same
/// function): the rule lemmas it rests on, or why it is refused.
pub fn check(f: &Func, l: &Lifted) -> Result<Found, String> {
    if !l.headers.is_empty() || !l.unrolled.is_empty() {
        return Err("the lifted program holds a loop".into());
    }
    let widths: Vec<u32> = f.params.iter().map(|p| p.width).collect();
    if widths != l.inputs || f.ret_width != l.out_width || f.params.iter().any(|p| !p.noundef) {
        return Err("the signature is not the function's".into());
    }
    let index: HashMap<&str, usize> = f
        .blocks
        .iter()
        .enumerate()
        .map(|(i, b)| (b.label.as_str(), i))
        .collect();
    let ipdom = ipdoms(f, &index)?;
    let [main] = l.program.procs.as_slice() else {
        return Err("not one procedure".into());
    };
    let n = l.inputs.len();
    let vars: Vec<&str> = l.program.vars.iter().map(|v| v.text.as_str()).collect();
    let out = *vars.get(n).ok_or("no output variable")?;
    let mut st = St {
        f,
        l,
        index,
        ipdom,
        ancillas: vars.iter().skip(n + 1).map(|v| v.to_string()).collect(),
        scratch: HashSet::new(),
        value_vars: defined(f)
            .filter_map(|n| l.values.get(n).cloned())
            .collect(),
        lemmas: BTreeMap::new(),
        instances: 0,
    };
    let mut p = Path {
        env: f
            .params
            .iter()
            .zip(&vars)
            .map(|(q, v)| (q.name.clone(), v.to_string()))
            .collect(),
        written: HashSet::new(),
    };
    let body = &main.body;
    let mut at = 0;
    let ret = st
        .region(&mut p, 0, None, body, &mut at)?
        .ok_or("no return")?;
    let c = &body[..at];
    if body.get(at) != Some(&xor(out, ret)) {
        return Err("the copy of the result into `out` is not there".into());
    }
    if body[at + 1..] != inv(c)[..] {
        return Err("the uncompute half is not the compute half inverted".into());
    }
    let reads_out = |e: &Expr| ops::reads(e, out);
    if mentions(c, out, &reads_out) {
        return Err("the compute half reads or writes `out`".into());
    }
    let lowered = recant_mir::lower::lower(&l.program).map_err(|d| format!("{d:?}"))?;
    if lowered != l.module {
        return Err("the module is not the program lowered".into());
    }
    Ok(Found {
        lemmas: st.lemmas.into_values().collect(),
        instances: st.instances,
    })
}

/// The values `f` defines.
fn defined(f: &Func) -> impl Iterator<Item = &String> {
    f.blocks.iter().flat_map(|b| {
        b.phis
            .iter()
            .map(|p| &p.name)
            .chain(b.insts.iter().filter_map(|i| i.name.as_ref()))
    })
}

/// Does a statement of `body` write `x`, or read it (`reads`)?
fn mentions(body: &[Stmt], x: &str, reads: &dyn Fn(&Expr) -> bool) -> bool {
    body.iter().any(|s| match &s.kind {
        StmtKind::Update { x: y, e, .. } => y.text == x || reads(e),
        StmtKind::If { c, t, f, d } => {
            reads(c) || reads(d) || mentions(t, x, reads) || mentions(f, x, reads)
        }
        StmtKind::Loop { a, b, r, c } => {
            reads(a) || reads(c) || mentions(b, x, reads) || mentions(r, x, reads)
        }
        StmtKind::Swap(a, b) => a.text == x || b.text == x,
        _ => false,
    })
}

/// The structural lift certificate: its query holds no claim of its own
/// (premises `true`, claim `true`), so it is proved exactly when each of
/// its rule lemmas is.
pub fn certificate(f: &Func, l: &Lifted, name: &str) -> Result<Certificate, String> {
    let found = check(f, l).map_err(|e| format!("{name}: {e}"))?;
    Ok(Certificate {
        claim: Claim::LiftStruct,
        name: name.to_string(),
        query: "; recant-smt structural lift certificate: proved when its rule lemmas are\n(check-sat)\n(reset)\n(assert false)\n(check-sat)\n".into(),
        inputs: Vec::new(),
        lemmas: found.lemmas,
    })
}
