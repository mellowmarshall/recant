//! The `lower-sim` certificate: the R-MIR that `recant_mir::lower` makes of
//! a procedure against the core terms that `recant_syntax::lower` makes of
//! it, the semantics of record (spec/core/core.bend `exec`), loops and
//! recursion included; by simulation (crate README, Slice 5).
//!
//! **The cut points are stated, never inferred.** On the core side they are
//! the way the term nests ([`crate::core_seg`]); on the R-MIR side they are
//! the labels. The lowering states which labels each form has
//! ([`recant_mir::lower::if_labels`], [`recant_mir::lower::loop_labels`]
//! for its `k`-th form): a [`Pairing`]. The inverse of a procedure
//! ([`recant_mir::invert::proc`]) has the same labels with each block's head
//! and tail swapped, and core.bend's `inv` keeps each form's arms and
//! bodies, so for an inverted form the roles of the entries and exits swap
//! (an `if` arm's start is the label of the forward arm's end; a loop's
//! entry is the forward loop's way out, its return to the top the forward
//! return body's start). **The relation** at every label is the store: the
//! link passes word `i` for variable `i` (the lowering's documentation:
//! every link passes the values of all variables in store order).
//!
//! **The claim**, for every block of the procedure and of its inverse, from
//! free words and a free entry: the R-MIR block and the core segment from
//! the cut point its head names stop exactly together, for the same reason
//! (`SAssert`, or the reason of a call that stops); when they do not stop,
//! they leave by the same label (or both end) with the same words. A call
//! is cut at its site: an R-MIR call gives free words and a free outcome; a
//! core call of the same procedure in the same direction on the same words
//! has that outcome, by the callee's own certificate (induction over call
//! depth: a callee runs with one unit of fuel less). Each claim is checked
//! alone ([`crate::cert`]'s `each_check`).
//!
//! **Fuel and budget** are checked here, in code, not by the solver: every
//! loop form's labels must be an R-MIR loop's top (a head with labels
//! `[entry, back]`) and exit (a tail with labels `[out, ret]`), and every
//! R-MIR loop fork must be one of these. The interpreter's loop frames then
//! open and close exactly where the core run enters and leaves a loop, so
//! two runs that pass the same labels nest the same loops: the same fuel at
//! each point, the same budget at each loop, the same `SFuel` stops (crate
//! README). `SCheck` cannot happen on either side (both are checked).

use crate::cert::{Certificate, Claim, each_check};
use crate::core_exec::{ExecError, Out};
use crate::core_seg::{self, Cut, Exit as CExit, Role, Start};
use crate::core_terms::{Core, Form, ReadError, Stmt, inv, read};
use crate::rmir::{EncodeError, Target};
use crate::rmir_block::{Blocks, Called, Calls, Exit, Via};
use crate::smtlib::{Script, Sort, and, app, eq, ite, not, or};
use recant_mir::invert;
use recant_mir::ir::{Dir, Label, Link, Proc, Region};
use recant_mir::lower::{IfLabels, LoopLabels, if_labels, loop_labels};
use recant_mir::wf::Checked;
use recant_syntax::lower::CoreTerms;
use std::collections::HashMap;
use std::fmt;

/// Why a `lower` certificate is not made.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum LowerError {
    /// The core terms are not read.
    Read(ReadError),
    /// A core segment is not encoded.
    Seg(core_seg::SegError),
    /// The R-MIR is not encoded.
    Rmir(EncodeError),
    /// The core run is not encoded.
    Exec(ExecError),
    /// The two programs, or the pairing, do not have the shape the claim
    /// needs (the fuel argument fails, a label has no cut point, ...).
    Shape(String),
}

impl fmt::Display for LowerError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            LowerError::Read(e) => write!(f, "{e}"),
            LowerError::Seg(e) => write!(f, "{e}"),
            LowerError::Rmir(e) => write!(f, "R-MIR: {e}"),
            LowerError::Exec(e) => write!(f, "core run: {e}"),
            LowerError::Shape(m) => write!(f, "not the lowering's shape: {m}"),
        }
    }
}

impl std::error::Error for LowerError {}

impl From<ReadError> for LowerError {
    fn from(e: ReadError) -> Self {
        LowerError::Read(e)
    }
}

impl From<core_seg::SegError> for LowerError {
    fn from(e: core_seg::SegError) -> Self {
        LowerError::Seg(e)
    }
}

impl From<ExecError> for LowerError {
    fn from(e: ExecError) -> Self {
        LowerError::Exec(e)
    }
}

impl From<EncodeError> for LowerError {
    fn from(e: EncodeError) -> Self {
        LowerError::Rmir(e)
    }
}

/// The labels of one form, as the lowering states them.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Labels {
    /// An `if`'s.
    If(IfLabels),
    /// A loop's.
    Loop(LoopLabels),
}

/// The labels of every form of a procedure, by its number.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Pairing {
    /// Form `k`'s labels.
    pub forms: HashMap<u32, Labels>,
}

impl Pairing {
    /// The lowering's labels for the forms of `body`.
    pub fn of(body: &Stmt) -> Pairing {
        let forms = Cut::of(body)
            .forms()
            .filter_map(|s| match s {
                Stmt::If { form, .. } => Some((form.k, Labels::If(if_labels(form.k)))),
                Stmt::Loop { form, .. } => Some((form.k, Labels::Loop(loop_labels(form.k)))),
                _ => None,
            })
            .collect();
        Pairing { forms }
    }

    /// The label of cut point `role` of `form` (inverted forms swap their
    /// entries and exits, the module documentation).
    pub fn label(&self, form: Form, role: Role) -> Option<Label> {
        let inv = form.inverted;
        Some(match (self.forms.get(&form.k)?, role) {
            (Labels::If(l), Role::ThenIn) => [l.then_in, l.then_out][usize::from(inv)],
            (Labels::If(l), Role::ElseIn) => [l.else_in, l.else_out][usize::from(inv)],
            (Labels::If(l), Role::ThenOut) => [l.then_out, l.then_in][usize::from(inv)],
            (Labels::If(l), Role::ElseOut) => [l.else_out, l.else_in][usize::from(inv)],
            (Labels::Loop(l), Role::Entry) => [l.entry, l.out][usize::from(inv)],
            (Labels::Loop(l), Role::Back) => [l.back, l.ret][usize::from(inv)],
            (Labels::Loop(l), Role::Out) => [l.out, l.entry][usize::from(inv)],
            (Labels::Loop(l), Role::Ret) => [l.ret, l.back][usize::from(inv)],
            _ => return None,
        })
    }
}

/// The roles of each kind of form.
const IF_ROLES: [Role; 4] = [Role::ThenIn, Role::ElseIn, Role::ThenOut, Role::ElseOut];
const LOOP_ROLES: [Role; 4] = [Role::Entry, Role::Back, Role::Out, Role::Ret];

/// The claim of [`lower_sim`].
macro_rules! lower_sim_claim {
    () => {
        "For every block of the procedure's R-MIR and of its inverse, from free words and a free entry: the block and the core.bend segment from the cut point its head's labels name (the lowering's labels of each if and loop; the inverse's with each form's entries and exits swapped) stop exactly together and for the same reason, and otherwise leave by the same label, or both end, with the same words (word i for store variable i). A call may assume the callee's certificate: a core call of the same procedure, the same direction and the same words as an R-MIR call has its outcome."
    };
}

/// The `lower-sim` certificate of `target`: its R-MIR in `c` against its
/// core terms `terms`, with the lowering's labels.
#[doc = lower_sim_claim!()]
/// The premise, which must be `sat`, is that every R-MIR block can run.
pub fn lower_sim(
    terms: &CoreTerms,
    c: &Checked,
    target: Target,
    name: &str,
) -> Result<Certificate, LowerError> {
    let core = read(terms)?;
    let body = body(&core, target)?;
    lower_sim_with(&core, c, target, &Pairing::of(body), name)
}

/// The body of `target` in `core`.
pub(crate) fn body(core: &Core, target: Target) -> Result<&Stmt, LowerError> {
    match target {
        Target::Main => Ok(&core.main),
        Target::Proc(i) => core
            .procs
            .get(i)
            .ok_or_else(|| LowerError::Shape(format!("the core table has no procedure {i}"))),
    }
}

/// The R-MIR procedure of `target` in `c`.
pub(crate) fn proc<'m>(c: &Checked<'m>, target: Target) -> Result<&'m Proc, LowerError> {
    let m = c.module();
    match target {
        Target::Main => Ok(&m.main),
        Target::Proc(i) => m
            .procs
            .get(i)
            .ok_or_else(|| LowerError::Shape(format!("the R-MIR table has no procedure {i}"))),
    }
}

/// The `lower-sim` certificate of `target` with the labels `pairing` (the
/// claim of [`lower_sim`]).
pub fn lower_sim_with(
    core: &Core,
    c: &Checked,
    target: Target,
    pairing: &Pairing,
    name: &str,
) -> Result<Certificate, LowerError> {
    let m = c.module();
    if core.vars != m.vars.len() || core.procs.len() != m.procs.len() {
        return Err(LowerError::Shape(format!(
            "{} variables and {} procedures in the core terms, {} and {} in R-MIR",
            core.vars,
            core.procs.len(),
            m.vars.len(),
            m.procs.len()
        )));
    }
    let p = proc(c, target)?;
    let fwd = body(core, target)?;
    let mut s = Script::new();
    s.comment(&format!(
        "recant-smt lower certificate (simulation): {name}\nclaim: {}\nthe first check-sat (every block can run) must be sat, each other unsat",
        lower_sim_claim!()
    ));
    let mut q = Query {
        blocks: Blocks::default(),
        inputs: Vec::new(),
        runs: Vec::new(),
        claims: Vec::new(),
    };
    for (tag, rp, term) in [
        ("f", p.clone(), fwd.clone()),
        ("b", invert::proc(p), inv(fwd)),
    ] {
        let cut = Cut::of(&term);
        frames(&rp, &cut, pairing)?;
        let roles = roles(&cut, pairing)?;
        for k in 0..rp.blocks.len() {
            q.block(
                &mut s,
                &format!("{tag}{k}"),
                (&rp, k),
                (&cut, pairing, &roles),
            )?;
        }
    }
    let mut premises = s.clone();
    premises.assert_named("every_block_can_run", &and(&q.runs));
    Ok(Certificate {
        claim: Claim::LowerSim,
        name: name.to_string(),
        query: each_check(&premises, &s, &q.claims),
        inputs: q.inputs,
    })
}

/// Each label of the pairing with its form and role.
fn roles(cut: &Cut, pairing: &Pairing) -> Result<HashMap<Label, (Form, Role)>, LowerError> {
    let mut out = HashMap::new();
    for s in cut.forms() {
        let (form, all) = match s {
            Stmt::If { form, .. } => (form, IF_ROLES),
            Stmt::Loop { form, .. } => (form, LOOP_ROLES),
            _ => continue,
        };
        for role in all {
            let l = pairing.label(*form, role).ok_or_else(|| {
                LowerError::Shape(format!("the pairing has no {role:?} for form {}", form.k))
            })?;
            if out.insert(l, (*form, role)).is_some() {
                return Err(LowerError::Shape(format!("L{} names two cut points", l.0)));
            }
        }
    }
    Ok(out)
}

/// The fuel argument's condition (the module documentation): every loop
/// form's top and exit are R-MIR loop forks with its labels, and every
/// R-MIR loop fork is one of these.
fn frames(p: &Proc, cut: &Cut, pairing: &Pairing) -> Result<(), LowerError> {
    let loops: Vec<Form> = cut
        .forms()
        .filter_map(|s| match s {
            Stmt::Loop { form, .. } => Some(*form),
            _ => None,
        })
        .collect();
    let mut want = Vec::new();
    for f in &loops {
        let l = |r| pairing.label(*f, r);
        let (Some(e), Some(b), Some(o), Some(r)) =
            (l(Role::Entry), l(Role::Back), l(Role::Out), l(Role::Ret))
        else {
            return Err(LowerError::Shape(format!("loop {} has no labels", f.k)));
        };
        want.push((true, [e, b]));
        want.push((false, [o, r]));
    }
    let mut got: Vec<(bool, [Label; 2])> = Vec::new();
    for b in &p.blocks {
        for (head, link) in [(true, &b.head), (false, &b.tail)] {
            if let Link::Fork(f) = link
                && f.region == Region::Loop
            {
                got.push((head, f.labels));
            }
        }
    }
    let key = |x: &(bool, [Label; 2])| (x.0, x.1[0].0, x.1[1].0);
    want.sort_by_key(key);
    got.sort_by_key(key);
    match want == got {
        true => Ok(()),
        false => Err(LowerError::Shape(format!(
            "{}: the loop forks are {got:?}, the loop forms' labels {want:?}",
            p.name
        ))),
    }
}

/// The query under construction.
struct Query {
    blocks: Blocks,
    inputs: Vec<String>,
    runs: Vec<String>,
    claims: Vec<String>,
}

/// A `Bool`: `true` or `false`.
fn flag(b: bool) -> String {
    b.to_string()
}

/// Whether a run that reaches cut point `role` from there comes from the
/// then-branch or enters the loop (a join's and a top's entry flag).
fn entering(role: Role) -> bool {
    matches!(role, Role::ThenOut | Role::Entry)
}

/// The core segment's start at cut point `role` of form `k`, with the
/// entry flag `first` (for a join or a top).
fn start(k: u32, role: Role, first: String) -> Start {
    match role {
        Role::ThenIn => Start::Arm(k, true),
        Role::ElseIn => Start::Arm(k, false),
        Role::ThenOut | Role::ElseOut => Start::Join(k, first),
        Role::Entry | Role::Back => Start::Top(k, first),
        Role::Out => Start::Out(k),
        Role::Ret => Start::Ret(k),
    }
}

/// Whether a run stopped, and when it did, whether for `SAssert`: from the
/// start's assertion and each call's outcome (`ok`, `SAssert`), in order.
fn stops(entered: &str, calls: &[(String, String)]) -> (String, String) {
    let mut oks = vec![entered.to_string()];
    oks.extend(calls.iter().map(|(ok, _)| ok.clone()));
    let mut why = flag(false);
    for (ok, assert) in calls.iter().rev() {
        why = ite(ok, &why, assert);
    }
    (not(&and(&oks)), ite(entered, &why, &flag(true)))
}

impl Query {
    fn declare(&mut self, s: &mut Script, name: String, sort: Sort) -> String {
        let n = s.declare(&name, sort);
        self.inputs.push(n.clone());
        n
    }

    /// The claim of block `k` of `p` against the core segment its head
    /// names.
    fn block(
        &mut self,
        s: &mut Script,
        tag: &str,
        (p, k): (&Proc, usize),
        (cut, pairing, roles): (&Cut, &Pairing, &HashMap<Label, (Form, Role)>),
    ) -> Result<(), LowerError> {
        let blk = &p.blocks[k];
        let role = |l: &Label| {
            roles.get(l).copied().ok_or_else(|| {
                LowerError::Shape(format!("{}: L{} is no form's label", p.name, l.0))
            })
        };
        let words: Vec<String> = (0..blk.head.values().len())
            .map(|i| self.declare(s, format!("{tag}_x{i}"), Sort::Bv(32)))
            .collect();
        let (via, at) = match &blk.head {
            Link::Ends(_) => (Via::Begin, Start::Begin),
            Link::Jump(l, _) => {
                let (f, r) = role(l)?;
                (Via::Label(*l), start(f.k, r, flag(entering(r))))
            }
            Link::Fork(fk) => {
                let first = self.declare(s, format!("{tag}_first"), Sort::Bool);
                let ((f0, r0), (f1, r1)) = (role(&fk.labels[0])?, role(&fk.labels[1])?);
                let pair = [entering(r0), entering(r1)];
                let same = f0 == f1
                    && matches!(
                        (r0, r1),
                        (Role::ThenOut, Role::ElseOut)
                            | (Role::ElseOut, Role::ThenOut)
                            | (Role::Entry, Role::Back)
                            | (Role::Back, Role::Entry)
                    );
                if !same {
                    return Err(LowerError::Shape(format!(
                        "{}: a conditional entry by {r0:?} of form {} and {r1:?} of form {}",
                        p.name, f0.k, f1.k
                    )));
                }
                let came = match pair {
                    [true, false] => first.clone(),
                    _ => not(&first),
                };
                (Via::First(first), start(f0.k, r0, came))
            }
        };
        let entered_r = self.blocks.assertion(s, &p.name, &blk.head, &via, &words)?;
        let mut rec = Record {
            tag: tag.to_string(),
            made: Vec::new(),
            inputs: Vec::new(),
        };
        let r = self.blocks.run(s, &mut rec, &p.name, blk, &words)?;
        let mut core = Match {
            tag: tag.to_string(),
            made: &rec.made,
            inputs: Vec::new(),
        };
        let c = cut.run(s, &mut core, &at, &words)?;
        self.inputs.append(&mut rec.inputs);
        self.inputs.append(&mut core.inputs);
        let calls_r: Vec<_> = r
            .calls
            .iter()
            .map(|x| (x.ok.clone(), x.assert.clone()))
            .collect();
        let calls_c: Vec<_> = c
            .calls
            .iter()
            .map(|x| (x.out.ok.clone(), x.out.assert.clone()))
            .collect();
        let (stop_r, why_r) = stops(&entered_r, &calls_r);
        let (stop_c, why_c) = stops(&c.entered, &calls_c);
        let (stop_r, stop_c) = (
            s.define("g", Sort::Bool, &stop_r),
            s.define("g", Sort::Bool, &stop_c),
        );
        let mut same = Vec::new();
        for (g, exit, ws) in &c.exits {
            let to = match exit {
                CExit::End => leaves(&r.exit, None),
                CExit::At(f, role) => {
                    let l = pairing.label(*f, *role).ok_or_else(|| {
                        LowerError::Shape(format!("form {} has no {role:?}", f.k))
                    })?;
                    leaves(&r.exit, Some(l))
                }
            };
            let mut there = vec![to];
            there.extend(r.words.iter().zip(ws).map(|(a, b)| eq(a, b)));
            same.push(app("=>", &[g, &and(&there)]));
        }
        let claim = and(&[
            eq(&stop_r, &stop_c),
            app("=>", &[&stop_r, &eq(&why_r, &why_c)]),
            app("=>", &[&not(&stop_r), &and(&same)]),
        ]);
        self.claims.push(claim);
        self.runs.push(not(&stop_r));
        Ok(())
    }
}

/// A `Bool`: the R-MIR block leaves by `exit` to label `to` (none: it ends).
fn leaves(exit: &Exit, to: Option<Label>) -> String {
    match (exit, to) {
        (Exit::End, None) => flag(true),
        (Exit::Jump(l), Some(t)) => flag(*l == t),
        (Exit::Fork { labels, first, .. }, Some(t)) => {
            let mut ways = Vec::new();
            if labels[0] == t {
                ways.push(first.clone());
            }
            if labels[1] == t {
                ways.push(not(first));
            }
            or(&ways)
        }
        _ => flag(false),
    }
}

/// The R-MIR block's calls: free words and a free outcome each.
struct Record {
    tag: String,
    /// Each call made: its procedure, direction, words in, outcome.
    made: Vec<(usize, Dir, Vec<String>, Called)>,
    inputs: Vec<String>,
}

impl Calls for Record {
    fn call(
        &mut self,
        s: &mut Script,
        dir: Dir,
        proc: usize,
        args: &[String],
    ) -> Result<Called, EncodeError> {
        let n = self.made.len();
        let mut decl = |name: String, sort| {
            let d = s.declare(&name, sort);
            self.inputs.push(d.clone());
            d
        };
        let ok = decl(format!("{}_c{n}_ok", self.tag), Sort::Bool);
        let why = decl(format!("{}_c{n}_assert", self.tag), Sort::Bool);
        let results = (0..args.len())
            .map(|i| decl(format!("{}_c{n}_r{i}", self.tag), Sort::Bv(32)))
            .collect();
        let c = Called {
            assert: and(&[not(&ok), why]),
            ok,
            results,
        };
        self.made.push((proc, dir, args.to_vec(), c.clone()));
        Ok(c)
    }
}

/// The core segment's calls: a call of the same procedure in the same
/// direction on the same words as an R-MIR call has its outcome (the
/// callee's certificate); any other has free words and a free outcome.
struct Match<'r> {
    tag: String,
    made: &'r [(usize, Dir, Vec<String>, Called)],
    inputs: Vec<String>,
}

impl core_seg::Calls for Match<'_> {
    fn call(
        &mut self,
        s: &mut Script,
        uncall: bool,
        proc: usize,
        args: &[String],
    ) -> core_seg::Called {
        let n = self.inputs.len();
        let mut decl = |name: String, sort| {
            let d = s.declare(&name, sort);
            self.inputs.push(d.clone());
            d
        };
        let mut ok = decl(format!("{}_m{n}_ok", self.tag), Sort::Bool);
        let mut assert = decl(format!("{}_m{n}_assert", self.tag), Sort::Bool);
        let mut results: Vec<String> = (0..args.len())
            .map(|i| decl(format!("{}_m{n}_r{i}", self.tag), Sort::Bv(32)))
            .collect();
        let dir = match uncall {
            true => Dir::Backward,
            false => Dir::Forward,
        };
        for (p, d, a, c) in self.made.iter().rev() {
            if *p != proc || *d != dir || a.len() != args.len() {
                continue;
            }
            let same = and(&a
                .iter()
                .zip(args)
                .map(|(x, y)| eq(x, y))
                .collect::<Vec<_>>());
            ok = ite(&same, &c.ok, &ok);
            assert = ite(&same, &c.assert, &assert);
            results = results
                .iter()
                .zip(&c.results)
                .map(|(mine, theirs)| ite(&same, theirs, mine))
                .collect();
        }
        core_seg::Called {
            out: Out {
                assert: and(&[not(&ok), assert]),
                ok,
                store: results,
            },
        }
    }
}
