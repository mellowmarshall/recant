//! The structural lift check (#178, #180): a lifted program is checked
//! against this crate's own LLVM reading ([`crate::llvm_ir`]) with no
//! solver; each rule instance it uses is a lemma ([`crate::lift_rules`]).
//! Loops: in place ([`crate::lift_loop`]), and unrolled by the lifter's
//! statement, which the check unrolls itself ([`crate::llvm_unroll`]; the
//! marks, stops and bound: [`crate::lift_marks`]). Trusted code, pinned by
//! the `lift_checker` and `lift_loops` tests.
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
pub use crate::lift_cfg::inv;
use crate::lift_cfg::{defined, ipdoms};
use crate::lift_rules::{self, Matched, Template, operand, scratch};
use crate::llvm_ir::{Arg as LArg, Func, Kind, Term};
use crate::llvm_unroll::label;
use recant_lift::Lifted;
use recant_lift::ops;
use recant_syntax::ast::{Expr, ExprKind, Stmt, StmtKind, UpdateOp};
use std::collections::{BTreeMap, HashMap, HashSet};

/// What a check found.
#[derive(Clone, Debug, Default)]
pub struct Found {
    /// The lemmas of the rule instances, one per distinct query.
    pub lemmas: Vec<Certificate>,
    /// Rule instances matched (each emission, with tail duplication).
    pub instances: usize,
}

/// The walk's state.
pub(crate) struct St<'a> {
    pub(crate) f: &'a Func,
    pub(crate) l: &'a Lifted,
    pub(crate) index: HashMap<&'a str, usize>,
    ipdom: Vec<Option<usize>>,
    pub(crate) ancillas: HashSet<String>,
    pub(crate) scratch: HashSet<String>,
    pub(crate) value_vars: HashSet<String>,
    pub(crate) lemmas: BTreeMap<String, Certificate>,
    pub(crate) instances: usize,
    /// The store's variables, in order, and the inputs' count.
    pub(crate) vars: Vec<&'a str>,
    /// The headers (`Lifted::headers`) matched to a loop the walk met.
    pub(crate) met: Vec<usize>,
    /// Each unrolled iteration's copy of its loop's header: the header
    /// and the iteration.
    marks: HashMap<String, (String, usize)>,
}

/// Where an LLVM value of the path is.
#[derive(Clone, Debug, PartialEq)]
pub(crate) enum Loc {
    /// In this variable (while it holds it, for a loop's state variable).
    Var(String),
    /// Nowhere: instruction `(block, i)` of a loop body, its rule's
    /// template rebuilt at each read.
    Pure(usize, usize),
}

/// One path's facts.
#[derive(Clone)]
pub(crate) struct Path {
    pub(crate) env: HashMap<String, Loc>,
    /// Each loop state variable and the LLVM value it holds now.
    pub(crate) cur: HashMap<String, String>,
    pub(crate) written: HashSet<String>,
    /// The LLVM value each variable holds, where it is one.
    pub(crate) held: HashMap<String, String>,
    /// The branches taken: the condition and its arm.
    pub(crate) facts: Vec<(String, bool)>,
    /// The path stops the run (past an unrolling): it reaches no join.
    pub(crate) stopped: bool,
}

pub(crate) fn xor(x: &str, e: Expr) -> Stmt {
    recant_lift::walk::update(UpdateOp::Xor, x, e)
}

fn renamed(s: &Stmt, to: &dyn Fn(&str) -> Option<Expr>) -> Result<Stmt, String> {
    match &s.kind {
        StmtKind::Update { op, x, e } => {
            let x = match to(&x.text).map(|e| e.kind) {
                Some(ExprKind::Var(v)) => v.text,
                _ => return Err(format!("`{}` is not renamed", x.text)),
            };
            Ok(recant_lift::walk::update(*op, &x, lift_rules::subst(e, to)))
        }
        _ => Err("a template step is not an update".into()),
    }
}

impl St<'_> {
    pub(crate) fn read(&self, p: &Path, a: &LArg) -> Result<Expr, String> {
        let n = match a {
            LArg::Local(n) => n,
            LArg::Int(k) => return Ok(ops::lit(*k as u32)),
            LArg::Poison | LArg::Undef => return Ok(ops::lit(0)),
        };
        match p.env.get(n).ok_or(format!("`%{n}` is not defined"))? {
            Loc::Var(x) => match p.cur.get(x) {
                Some(v) if v != n => Err(format!("`%{n}` is read after `{x}` was updated")),
                _ => Ok(ops::var(x)),
            },
            Loc::Pure(b, i) => {
                let i = &self.f.blocks[*b].insts[*i];
                let m = lift_rules::matched(i).map_err(|e| format!("`%{n}`: {e}"))?;
                let Template::Expr(e) = &m.template else {
                    return Err(format!("`%{n}`: a division in a loop"));
                };
                let map = self.operands(p, &m)?;
                Ok(lift_rules::subst(e, &|x| map.get(x).cloned()))
            }
        }
    }

    /// The reads of `m`'s local operands, by placeholder.
    pub(crate) fn operands(&self, p: &Path, m: &Matched) -> Result<HashMap<String, Expr>, String> {
        let mut map = HashMap::new();
        for (j, (a, _)) in m.args.iter().enumerate() {
            if let LArg::Local(_) = a {
                map.insert(operand(j), self.read(p, a)?);
            }
        }
        Ok(map)
    }

    /// The ancilla of LLVM value `n`, checked fresh on path `p`.
    pub(crate) fn fresh(&self, p: &Path, n: &str) -> Result<String, String> {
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

    pub(crate) fn next<'s>(
        &self,
        stmts: &'s [Stmt],
        at: &mut usize,
        what: &str,
    ) -> Result<&'s Stmt, String> {
        let s = stmts.get(*at).ok_or(format!("no statement for {what}"))?;
        *at += 1;
        Ok(s)
    }

    /// The copies of the edge from block `from` into block `to`.
    pub(crate) fn copies(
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
            p.held.insert(v.clone(), phi.name.clone());
            p.env.insert(phi.name.clone(), Loc::Var(v));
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
        if let Kind::NoPanic { c, on, callee } = &i.kind {
            return crate::llvm_panic::stated(self.l, &self.f.blocks[b].label, (c, *on), callee);
        }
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
        let mut map = self.operands(p, &m)?;
        match &m.template {
            Template::Expr(e) => {
                let e = lift_rules::subst(e, &|x| map.get(x).cloned());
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
                        || map.values().any(|v| ops::reads(v, s));
                    if bad {
                        return Err(format!(
                            "`%{name}`: scratch `{s}` is not a fresh scratch ancilla"
                        ));
                    }
                    map.insert(scratch(w - 1 - j), ops::var(s));
                    self.scratch.insert(s.clone());
                }
                let to = |x: &str| map.get(x).cloned();
                let fwd: Vec<Stmt> = steps
                    .iter()
                    .map(|s| renamed(s, &to))
                    .collect::<Result<_, _>>()?;
                let mut want = fwd.clone();
                want.push(xor(&t, lift_rules::subst(result, &to)));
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
        for c in lift_rules::lemmas(i, &m).map_err(|e| format!("`%{name}`: {e}"))? {
            self.lemmas.entry(c.query.clone()).or_insert(c);
        }
        p.written.insert(t.clone());
        p.held.insert(t.clone(), name.clone());
        p.env.insert(name.clone(), Loc::Var(t));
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
            if let Some((head, j)) = self.marks.get(&self.f.blocks[cur].label).cloned() {
                self.mark(p, (&head, j), stmts, at)?;
            }
            if crate::lift_cfg::self_loop(self.f, cur) {
                let exit = self.in_place(p, cur, stmts, at)?;
                self.copies(p, (cur, exit), stmts, at)?;
                cur = exit;
                continue;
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
                Term::Beyond if stop.is_some() => {
                    self.stop(p, stmts, at)?;
                    return Ok(None);
                }
                Term::Ret(_) | Term::Beyond => {
                    return Err(format!(
                        "`%{}`: a return inside a branch, or a stop outside one",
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
                    let fact = match c {
                        LArg::Local(n) => Some(n.clone()),
                        _ => None,
                    };
                    let (c, s) = self.cond(p, c, fact.as_deref(), stmts, at)?;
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
                    let mut helds = Vec::new();
                    for (to, arm, taken) in [(t, ta, true), (fb, fa, false)] {
                        let mut q = p.clone();
                        if let Some(n) = &fact {
                            q.facts.push((n.clone(), taken));
                        }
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
                        if !q.stopped {
                            helds.push(q.held);
                        }
                    }
                    p.written = written;
                    // a variable holds an LLVM value after the branch when
                    // it holds it after both arms (an arm that stops
                    // reaches no join)
                    p.held = match helds.as_slice() {
                        [h] => h.clone(),
                        [t, f] => t
                            .iter()
                            .filter(|(x, v)| f.get(*x) == Some(v))
                            .map(|(x, v)| (x.clone(), v.clone()))
                            .collect(),
                        _ => return Err(format!("`%{}`: both arms stop", blk.label)),
                    };
                    for phi in &self.f.blocks[join].phis {
                        let v = self
                            .l
                            .values
                            .get(&phi.name)
                            .ok_or(format!("`%{}` has no ancilla", phi.name))?;
                        p.env.insert(phi.name.clone(), Loc::Var(v.clone()));
                    }
                    cur = join;
                }
            }
        }
    }
}

/// Check the lifted `l` against `f` (the reading of the same function):
/// the lemmas it rests on, or why it is refused.
pub fn check(f: &Func, l: &Lifted) -> Result<Found, String> {
    // the loops the lifter states it unrolled, unrolled by the checker;
    // the bound by steps where stated (`crate::lift_steps`)
    let mut found = check_unrolled(&crate::llvm_unroll::by(f, &l.unrolled)?, l)?;
    crate::lift_steps::attach(f, &l.unrolled, &mut found.lemmas);
    Ok(found)
}

/// [`check`] on `f` already unrolled as `l` states.
pub fn check_unrolled(f: &Func, l: &Lifted) -> Result<Found, String> {
    let widths: Vec<u32> = f.params.iter().map(|p| p.width).collect();
    if widths != l.inputs || f.ret_width != l.out_width || f.params.iter().any(|p| !p.noundef) {
        return Err("the signature is not the function's".into());
    }
    crate::llvm_panic::all_stated(f, l)?;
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
        vars: vars.clone(),
        met: Vec::new(),
        marks: l
            .unrolled
            .iter()
            .flat_map(|u| (0..u.times).map(|j| (label(&u.block, j), (u.block.clone(), j))))
            .collect(),
    };
    let inputs = || f.params.iter().zip(&vars);
    let mut p = Path {
        env: inputs()
            .map(|(q, v)| (q.name.clone(), Loc::Var(v.to_string())))
            .collect(),
        cur: HashMap::new(),
        written: HashSet::new(),
        held: inputs()
            .map(|(q, v)| (v.to_string(), q.name.clone()))
            .collect(),
        facts: Vec::new(),
        stopped: false,
    };
    let body = &main.body;
    let mut at = 0;
    let ret = st
        .region(&mut p, 0, None, body, &mut at)?
        .ok_or("no return")?;
    if !l.unrolled.is_empty() {
        // the in-place shift loops summarized (`crate::llvm_summary`)
        let c = crate::lift_marks::bound(&crate::llvm_summary::summarized(f), &f.name)?;
        st.lemmas.insert(c.query.clone(), c);
    }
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
    st.met.sort_unstable();
    if st.met != (0..l.headers.len()).collect::<Vec<_>>() {
        return Err(format!(
            "the loops met are headers {:?} of the {} stated",
            st.met,
            l.headers.len()
        ));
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
        refine: None,
    })
}
