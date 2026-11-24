//! The structural check of a compiled program's control flow (#176): its
//! branch pairs and their far forms, calls, entry and exit code and
//! `main`'s stack start and end, checked against the flow template
//! instances the backend recorded (`Compiled::flows`), with no solver.
//! [`crate::backend_struct`] runs it after the straight-line steps.
//!
//! - **Instances.** Each instance cites a template of the table
//!   (`recant_backend::rules::flows::FLOWS`), with operands that fit its roles
//!   (`c` the layout's condition register, `lk` r31, `sp` r30). Each piece
//!   starts at its first labelled line's asm label less that line's index
//!   (an unlabelled piece, `main-start`, at program index 0), every line
//!   that defines a label sits at it, and the program words there are
//!   exactly the instance's ([`words`]). Two pieces never start at one
//!   index.
//! - **Composition.** For every block of every code, from where its body
//!   and tail code end (the straight-line check gives the index, and which
//!   condition the tail computes: `c` or its negation): the template paths
//!   ([`recant_backend::rules::flows::Path`]), followed from piece to piece on the
//!   condition register's two cases, end where R-MIR goes: at the start of
//!   the landing block's head code (its head step, else its body) for the
//!   label R-MIR takes, or with `TCome` where R-MIR's conditional entry
//!   asserts falsely. The landing's head step must clear the condition the
//!   tail computed (the same polarity and form, [`CondForm`]). The begin
//!   block starts after its entry code (`entry`, or `entry-save` when the
//!   code calls; `main`: its `main-start` with `Layout::stack_start` when
//!   it calls and `stack_start > 0`, or nothing at 0), each call is a call
//!   (`call`, or long: `call-up`, `call-down`) of the R-MIR callee at the
//!   body's call words, and an ending tail is the code's exit
//!   (`exit`/`exit-save`, `main-end`/`main-halt`). No piece is left over.
//!
//! Each path of a branch pair is proved once per template and relative
//! shape ([`crate::backend_place`]). The calls, the entry and exit code and
//! the stack are matched here, but what they do to r30, r31 and the stack
//! is the call summary that the simulation certificate (`backend-sim`,
//! [`crate::sim_call`]) proves with Z3; a long call's link stretches are
//! lemmas too ([`crate::backend_link`]).

use crate::backend_flow_pair::is_pair;
use crate::backend_place::words;
use recant_backend::regs::{LINK_WORDS, link, stack};
use recant_backend::rules::flows::{Flow, FlowInst, To, When, flow};
use recant_backend::{At, Compiled, Target};
use recant_emu::isa::Reg;
use recant_mir::ir::{Instr, Link, Module};
use std::collections::{BTreeSet, HashMap};

/// What word a condition step leaves in (or clears from) its register.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CondForm {
    /// The condition (or its negation) itself: 0 or 1, or a resident
    /// variable's word on a direct branch (#692).
    Bool,
    /// `a ^ b` for a condition `a == b` (negated) or `!(a == b)`: nonzero
    /// exactly when `!(a == b)` holds (#769).
    XorDiff,
}

/// A condition step's register, polarity (`true`: negated) and form.
pub type CondFact = (Reg, bool, CondForm);

/// What the straight-line check found of one block.
#[derive(Clone, Debug, Default)]
pub struct BlockFacts {
    /// The index after its body and tail code.
    pub end: u32,
    /// Which register, polarity and form its head code checks/clears.
    pub head: Option<CondFact>,
    /// Which register, polarity and form its tail code computes/tests.
    pub tail: Option<CondFact>,
    /// Its calls: the index of each call's first word, and the callee.
    pub calls: Vec<(u32, Target)>,
}

/// The facts of every block, by code prefix and R-MIR block index.
pub type Facts = HashMap<(String, usize), BlockFacts>;

/// A flow instance placed: where each of its pieces starts.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub struct Placed {
    /// The instance.
    pub inst: FlowInst,
    /// The program index of each piece's first word.
    pub at: Vec<u32>,
    /// The index of each label it names but does not define (a call's
    /// callee entry and exit).
    pub outside: Vec<(String, u32)>,
}

/// The words of template `name`'s first piece.
fn len(name: &str) -> u32 {
    flow(name).map_or(0, |f| f.pieces[0].len() as u32)
}

/// Where a path from a block's tail ends.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum End {
    /// At this index, a head code's start.
    Land(u32),
    /// With `TCome`.
    Stop,
}

/// The check.
pub(crate) struct Flows<'a> {
    pub(crate) p: &'a Compiled,
    placed: Vec<(Target, Placed)>,
    /// Each piece by the index it starts at.
    starts: HashMap<u32, (usize, usize)>,
    used: BTreeSet<(usize, usize)>,
}

/// Check the control flow of `p` (compiled from `m`, codes `targets`)
/// given the straight-line check's `facts`: the instances checked, and
/// the placed instances whose paths are lemmas.
pub fn check(
    m: &Module,
    p: &Compiled,
    targets: &[Target],
    facts: &Facts,
) -> Result<(usize, BTreeSet<Placed>), String> {
    let mut fl = Flows {
        p,
        placed: Vec::new(),
        starts: HashMap::new(),
        used: BTreeSet::new(),
    };
    for fs in &p.flows {
        let pl = fl.place(&fs.inst)?;
        for (k, at) in pl.at.iter().enumerate() {
            if fl.starts.insert(*at, (fl.placed.len(), k)).is_some() {
                return Err(format!("two flow pieces start at {at}"));
            }
        }
        fl.placed.push((fs.target, pl));
    }
    for t in targets {
        let code = t.code(m).ok_or_else(|| format!("{t:?}: no code"))?;
        fl.code(*t, &code, facts)
            .map_err(|e| format!("{} flow: {e}", t.prefix()))?;
    }
    let pieces: usize = fl.placed.iter().map(|(_, pl)| pl.at.len()).sum();
    if fl.used.len() != pieces {
        return Err(format!(
            "{pieces} flow pieces, {} of them on a path of the code",
            fl.used.len()
        ));
    }
    let lemmas = fl
        .placed
        .iter()
        .filter(|(_, pl)| flow(&pl.inst.flow).is_some_and(|f| f.paths.len() + f.links.len() > 0))
        .map(|(_, pl)| pl.clone())
        .collect();
    Ok((fl.placed.len(), lemmas))
}

impl Flows<'_> {
    fn label(&self, l: &str) -> Result<u32, String> {
        self.p
            .program
            .labels
            .get(l)
            .copied()
            .ok_or_else(|| format!("no asm label {l}"))
    }

    /// Place `i` (module doc) and check its words.
    fn place(&self, i: &FlowInst) -> Result<Placed, String> {
        let f = flow(&i.flow).ok_or_else(|| format!("flow `{}` is not in the table", i.flow))?;
        if f.roles.len() != i.regs.len() || f.labels.len() != i.labels.len() {
            return Err(format!("{}: operands {:?} {:?}", i.flow, i.regs, i.labels));
        }
        for (role, reg) in f.roles.iter().zip(&i.regs) {
            match *role {
                // a pair's two registers are home registers (#791)
                "c" | "d" if crate::backend_flow_pair::is_pair(f) => {
                    if !self.p.layout.is_cond_reg(*reg) || *reg == self.p.layout.cond() {
                        return Err(format!("{}: {role} is {reg}, not a home register", i.flow));
                    }
                }
                "c" => {
                    if !self.p.layout.is_cond_reg(*reg) {
                        return Err(format!(
                            "{}: {role} is {reg}, not {}",
                            i.flow,
                            self.p.layout.cond()
                        ));
                    }
                }
                "lk" => {
                    let want = link();
                    if *reg != want {
                        return Err(format!("{}: {role} is {reg}, not {want}", i.flow));
                    }
                }
                "sp" => {
                    let want = stack();
                    if *reg != want {
                        return Err(format!("{}: {role} is {reg}, not {want}", i.flow));
                    }
                }
                r => return Err(format!("{}: role {r}", i.flow)),
            }
        }
        let mut at = Vec::new();
        for k in 0..f.pieces.len() {
            let lines = i
                .piece_with(k, &|_, _, n| n.to_string())
                .ok_or("operands")?;
            let first = lines
                .iter()
                .enumerate()
                .find_map(|(j, (d, _))| d.clone().map(|d| (j, d)));
            let start = match first {
                Some((j, d)) => self.label(&d)?.checked_sub(j as u32).ok_or("before 0")?,
                None => 0,
            };
            for (j, (d, _)) in lines.iter().enumerate() {
                if let Some(d) = d
                    && self.label(d)? != start + j as u32
                {
                    return Err(format!("{}: label {d} is not at its line", i.flow));
                }
            }
            at.push(start);
        }
        let labels = &self.p.program.labels;
        let outside = crate::backend_link::outside(f, i, labels)?;
        let pl = Placed {
            inst: i.clone(),
            at,
            outside,
        };
        let prog = &self.p.program.machine.prog;
        for (pc, w) in words(&pl, &|n| labels.get(n).copied())? {
            if prog.get(pc as usize) != Some(&w) {
                return Err(format!(
                    "{}: the word at {pc} is not the instance's",
                    i.flow
                ));
            }
        }
        Ok(pl)
    }

    /// The piece starting at `pc`, which must be piece `piece` of a `t`
    /// instance of one of `names`; it is used.
    pub(crate) fn take(
        &mut self,
        t: Target,
        pc: u32,
        names: &[&str],
        piece: usize,
    ) -> Result<&FlowInst, String> {
        let &(idx, k) = self
            .starts
            .get(&pc)
            .ok_or_else(|| format!("no flow code at {pc}, want {names:?}"))?;
        let (tt, pl) = &self.placed[idx];
        if *tt != t || k != piece || !names.contains(&pl.inst.flow.as_str()) {
            return Err(format!(
                "at {pc}: {} piece {k}, want {names:?}",
                pl.inst.flow
            ));
        }
        self.used.insert((idx, k));
        Ok(&self.placed[idx].1.inst)
    }

    /// Follow the paths from `pc` (leaving block with head `self_head`) with
    /// the condition registers and their cases `x` (each register, and
    /// whether it is not 0; empty: unknown) until a head code's start in
    /// `heads`.
    pub(crate) fn follow(
        &mut self,
        t: Target,
        mut pc: u32,
        x: &[(Reg, bool)],
        heads: &BTreeSet<u32>,
        self_head: u32,
    ) -> Result<End, String> {
        for step in 0..8 {
            if (step > 0 || pc != self_head) && heads.contains(&pc) {
                return Ok(End::Land(pc));
            }
            let &(idx, k) = self
                .starts
                .get(&pc)
                .ok_or_else(|| format!("control at {pc} is in no flow code or block"))?;
            let (tt, pl) = &self.placed[idx];
            let f = flow(&pl.inst.flow).ok_or("not in the table")?;
            let case = cases(f, pl, (k, pc), x)?;
            let holds = |w: When, b: Option<bool>| match w {
                When::Any => true,
                When::NonZero => b == Some(true),
                When::Zero => b == Some(false),
            };
            let path = f
                .paths
                .iter()
                .find(|p| p.from == (k, 0) && holds(p.when, case[0]) && holds(p.also, case[1]));
            let Some(path) = path else {
                return Err(format!(
                    "{} piece {k} at {pc}: no path for {x:?}",
                    pl.inst.flow
                ));
            };
            if *tt != t {
                return Err(format!("{} at {pc}: another code's", pl.inst.flow));
            }
            self.used.insert((idx, k));
            match path.to {
                To::Come { .. } => return Ok(End::Stop),
                To::Land(q, j) => {
                    self.used.insert((idx, q));
                    pc = self.placed[idx].1.at[q] + j as u32;
                }
            }
        }
        Err(format!("control from {pc} does not land"))
    }

    fn code(
        &mut self,
        t: Target,
        code: &recant_mir::ir::Proc,
        facts: &Facts,
    ) -> Result<(), String> {
        let fact = |k: usize| {
            facts
                .get(&(t.prefix(), k))
                .ok_or_else(|| format!("block {k}: no facts"))
        };
        let th = crate::backend_flow_pair::threaded(self.p, t, code)?;
        let mut heads = Vec::new();
        for k in 0..code.blocks.len() {
            if th.contains_key(&k) {
                // no code: no index (`backend_flow_pair`)
                heads.push(u32::MAX - k as u32);
                continue;
            }
            let h = match fact(k)?.head {
                Some(_) => self.label(&t.step(k, At::Head))?,
                None => self.label(&t.body(k))?,
            };
            heads.push(h);
        }
        let all: BTreeSet<u32> = heads
            .iter()
            .enumerate()
            .filter(|(k, _)| !th.contains_key(k))
            .map(|(_, h)| *h)
            .collect();
        if all.len() + th.len() != heads.len() {
            return Err("two blocks start at one index".into());
        }
        let calls = code
            .blocks
            .iter()
            .any(|b| b.body.iter().any(|i| matches!(i, Instr::Call { .. })));
        let dst = |l| {
            code.blocks
                .iter()
                .position(|b| b.head.labels().contains(&l))
        };
        for (k, b) in code.blocks.iter().enumerate() {
            if th.contains_key(&k) {
                continue;
            }
            let fk = fact(k)?.clone();
            for (pc, callee) in &fk.calls {
                let i = self.take(t, *pc, &crate::backend_link::CALLS, 0)?;
                if i.labels[..2] != [callee.entry(), callee.exit()] {
                    return Err(format!("block {k}: the call at {pc} is not of {callee:?}"));
                }
            }
            if let Link::Ends(_) = b.head {
                let at = match (t, self.p.layout.stack_start()) {
                    (Target::Main, s) if s > 0 && calls => {
                        let i = self.take(t, 0, &["main-start"], 0)?;
                        if i.k != s {
                            return Err(format!("main's stack starts at {}, not {s}", i.k));
                        }
                        len("main-start")
                    }
                    (Target::Main, _) => 0,
                    _ => {
                        let pc = self.label(&t.entry())?;
                        let name = if calls { "entry-save" } else { "entry" };
                        let i = self.take(t, pc, &[name], 0)?;
                        if i.labels != [t.entry()] || i.k != if calls { LINK_WORDS } else { 0 } {
                            return Err(format!("the entry {i:?}"));
                        }
                        pc + len(name)
                    }
                };
                if heads[k] != at {
                    return Err(format!("the begin block starts at {}, not {at}", heads[k]));
                }
            }
            let e = fk.end;
            let wrong = |what: &str| Err(format!("block {k}: {what}"));
            match &b.tail {
                Link::Ends(_) => {
                    let ss = self.p.layout.stack_start();
                    let (name, want, k) = match t {
                        Target::Main if ss > 0 && calls => ("main-end", vec![t.exit()], ss),
                        Target::Main => ("main-halt", vec![t.exit()], 0),
                        _ if calls => ("exit-save", vec![t.exit(), t.entry()], LINK_WORDS),
                        _ => ("exit", vec![t.exit(), t.entry()], 0),
                    };
                    let i = self.take(t, e, &[name], 0)?;
                    if i.labels != want || i.k != k {
                        return wrong(&format!("the exit {i:?}"));
                    }
                }
                Link::Jump(l, _) => {
                    let d = dst(*l).ok_or("no landing")?;
                    match &code.blocks[d].head {
                        Link::Fork(g) => {
                            let tail = fk.tail.ok_or("no tail code before a conditional entry")?;
                            let (want_c, p, _) = tail;
                            if fact(d)?.head != Some(tail) {
                                return wrong(
                                    "the entry clears another condition than the jump computes",
                                );
                            }
                            for x in [true, false] {
                                let c = x ^ p;
                                let holds = if *l == g.labels[0] { c } else { !c };
                                let want = if holds {
                                    End::Land(heads[d])
                                } else {
                                    End::Stop
                                };
                                if self.follow(t, e, &[(want_c, x)], &all, heads[k])? != want {
                                    return wrong(&format!("with X {x}, not {want:?}"));
                                }
                            }
                        }
                        _ => {
                            if self.follow(t, e, &[], &all, heads[k])? != End::Land(heads[d]) {
                                return wrong("the jump lands elsewhere");
                            }
                        }
                    }
                }
                Link::Fork(f) => {
                    let tail = fk.tail.ok_or("no tail code before a conditional jump")?;
                    let (want_c, p, _) = tail;
                    for x in [true, false] {
                        let l = if x ^ p { f.labels[0] } else { f.labels[1] };
                        let d = dst(l).ok_or("no landing")?;
                        // a threaded block's label: through it (#791)
                        if let Some(th) = th.get(&d) {
                            let to = dst(th.entry).ok_or("no landing")?;
                            let Link::Fork(g) = &code.blocks[to].head else {
                                return wrong("a threaded block into no conditional entry");
                            };
                            let at = (e, heads[k], &all);
                            let into = (*th, g, heads[to], fact(to)?.head);
                            crate::backend_flow_pair_check::through(self, t, at, (tail, x), into)
                                .map_err(|m| format!("block {k}: {m}"))?;
                            continue;
                        }
                        if fact(d)?.head != Some(tail) {
                            return wrong(
                                "the landing clears another condition than the jump computes",
                            );
                        }
                        if self.follow(t, e, &[(want_c, x)], &all, heads[k])? != End::Land(heads[d])
                        {
                            return wrong(&format!("with X {x}, it does not land at {l:?}"));
                        }
                    }
                }
            }
        }
        Ok(())
    }
}

/// What each role a path from piece `k` (at `pc`) of `pl` reads (`c`,
/// then `d`) is in `x`: whether its register is not 0; `None` where no
/// path from there reads the role.
fn cases(
    f: &Flow,
    pl: &Placed,
    (k, pc): (usize, u32),
    x: &[(Reg, bool)],
) -> Result<[Option<bool>; 2], String> {
    let mut case = [None, None];
    for (n, role) in ["c", "d"].into_iter().enumerate() {
        let Some(r_idx) = f.roles.iter().position(|r| *r == role) else {
            continue;
        };
        let got = pl.inst.regs[r_idx];
        let known = x.iter().find(|(r, _)| *r == got).map(|(_, b)| *b);
        // `c` as before #791: checked wherever the template has it, but a
        // pair's `c` only where a path from here reads it; a pair's `d`
        // may be unknown (then no path that reads it is taken)
        let here = f.paths.iter().filter(|p| p.from == (k, 0));
        let reads = |w: When| w != When::Any;
        if n == 1 || (is_pair(f) && !here.clone().any(|p| reads(p.when))) {
            case[n] = known;
            continue;
        }
        case[n] = match (x.iter().find(|(r, _)| *r == got), x.first()) {
            (Some((_, b)), _) => Some(*b),
            (None, Some((want, _))) => {
                return Err(format!(
                    "{} piece {k} at {pc}: {role} is {got}, not {want}",
                    pl.inst.flow
                ));
            }
            (None, None) => {
                return Err(format!(
                    "{} piece {k} at {pc}: conditional flow on unconditional jump",
                    pl.inst.flow
                ));
            }
        };
    }
    Ok(case)
}
