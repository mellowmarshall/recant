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
//!   tail computed (the same polarity). The begin block starts after its
//!   entry code (`entry`, or `entry-save` when the code calls; `main`: its
//!   `main-start` with `Layout::stack_start`, or nothing at 0), each call
//!   is a call (`call`, or long: `call-up`, `call-down`) of the R-MIR
//!   callee at the body's call words, and an
//!   ending tail is the code's exit (`exit`/`exit-save`, `main-end`/
//!   `main-halt`). No piece is left over.
//!
//! Each path of a branch pair is proved once of each instance, at its real
//! indices ([`crate::backend_rules::flow_lemma`]). The calls, the entry and
//! exit code and the stack are matched here, but what they do to r30, r31
//! and the stack is the call summary that the simulation certificate
//! (`backend-sim`, [`crate::sim_call`]) proves with Z3; a long call's link
//! stretches are lemmas too ([`crate::backend_link`]).

use recant_backend::regs::{LINK_WORDS, link, stack};
use recant_backend::rules::flows::{FlowInst, When, flow};
use recant_backend::{At, Compiled, Target};
use recant_emu::asm::assemble;
use recant_mir::ir::{Instr, Link, Module};
use std::collections::{BTreeSet, HashMap};

/// What the straight-line check found of one block.
#[derive(Clone, Debug, Default)]
pub struct BlockFacts {
    /// The index after its body and tail code.
    pub end: u32,
    /// Which condition its head code clears (`true`: the negation).
    pub head: Option<bool>,
    /// Which condition its tail code computes (`true`: the negation).
    pub tail: Option<bool>,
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

/// The program words of `pl`, by index: its lines assembled with each
/// label operand as the number the assembler gives it (a branch's
/// `label - here`, a come-from's `here - label`, else the label's index).
/// A label the instance defines is at its line; any other is `outside`'s.
pub fn words(
    pl: &Placed,
    outside: &dyn Fn(&str) -> Option<u32>,
) -> Result<Vec<(u32, u32)>, String> {
    let i = &pl.inst;
    let f = flow(&i.flow).ok_or_else(|| format!("flow `{}` is not in the table", i.flow))?;
    if pl.at.len() != f.pieces.len() {
        return Err(format!("{}: {} pieces placed", i.flow, pl.at.len()));
    }
    let mut defs = HashMap::new();
    for (k, at) in pl.at.iter().enumerate() {
        let lines = i
            .piece_with(k, &|_, _, n| n.to_string())
            .ok_or("operands")?;
        for (j, (d, _)) in lines.iter().enumerate() {
            if let Some(d) = d
                && defs.insert(d.clone(), at + j as u32).is_some()
            {
                return Err(format!("{}: label {d} defined twice", i.flow));
            }
        }
    }
    let pos = |n: &str| defs.get(n).copied().or_else(|| outside(n));
    let mut out = Vec::new();
    for (k, at) in pl.at.iter().enumerate() {
        let missing = std::cell::Cell::new(false);
        let put = |l: &str, j: usize, n: &str| {
            let here = i64::from(at + j as u32);
            let Some(p) = pos(n).map(i64::from) else {
                missing.set(true);
                return "0".to_string();
            };
            match l.split_whitespace().next() {
                Some("BNZ" | "BRA" | "BGTZ") => (p - here).to_string(),
                Some("CBNZ" | "CBRA" | "CBGTZ") => (here - p).to_string(),
                _ => p.to_string(),
            }
        };
        let lines = i.piece_with(k, &put).ok_or("operands")?;
        if missing.get() {
            return Err(format!("{}: a label it names is not defined", i.flow));
        }
        for (j, (_, ins)) in lines.iter().enumerate() {
            let p = assemble(&format!("    {ins}\n")).map_err(|e| format!("{}: {e}", i.flow))?;
            match p.machine.prog.as_slice() {
                [w] => out.push((at + j as u32, *w)),
                _ => return Err(format!("{}: `{ins}` is not one word", i.flow)),
            }
        }
    }
    Ok(out)
}

/// The paths of the placed pairs in `lemmas` whose every path lands (no
/// false assertion): by start index, each case of the condition register
/// and where it lands. The simulation runs these as their lemma says.
pub fn jumps(lemmas: &BTreeSet<Placed>) -> Jumps {
    let mut out = Jumps::new();
    for pl in lemmas {
        let Some(f) = flow(&pl.inst.flow) else {
            continue;
        };
        if f.paths.iter().any(|p| p.to.is_none()) {
            continue;
        }
        let c = f
            .roles
            .iter()
            .position(|r| *r == "c")
            .map(|k| pl.inst.regs[k]);
        for p in f.paths {
            if let Some((q, j)) = p.to {
                let start = pl.at[p.from.0] + p.from.1 as u32;
                let e = out.entry(start).or_insert((c, Vec::new()));
                e.1.push((p.when, pl.at[q] + j as u32));
            }
        }
    }
    out
}

/// Landing paths by start index: the condition register (if any) and each
/// case with its end ([`jumps`]).
pub type Jumps = std::collections::BTreeMap<u32, (Option<recant_emu::isa::Reg>, Vec<(When, u32)>)>;

/// The words of template `name`'s first piece.
fn len(name: &str) -> u32 {
    flow(name).map_or(0, |f| f.pieces[0].len() as u32)
}

/// Where a path from a block's tail ends.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum End {
    /// At this index, a head code's start.
    Land(u32),
    /// With `TCome`.
    Stop,
}

/// The check.
struct Flows<'a> {
    p: &'a Compiled,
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
            let want = match *role {
                "c" => self.p.layout.cond(),
                "lk" => link(),
                "sp" => stack(),
                r => return Err(format!("{}: role {r}", i.flow)),
            };
            if *reg != want {
                return Err(format!("{}: {role} is {reg}, not {want}", i.flow));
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
    fn take(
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

    /// Follow the paths from `pc` with the condition register's case `x`
    /// (`None`: unknown) until a head code's start in `heads`.
    fn follow(
        &mut self,
        t: Target,
        mut pc: u32,
        x: Option<bool>,
        heads: &BTreeSet<u32>,
    ) -> Result<End, String> {
        for _ in 0..8 {
            if heads.contains(&pc) {
                return Ok(End::Land(pc));
            }
            let &(idx, k) = self
                .starts
                .get(&pc)
                .ok_or_else(|| format!("control at {pc} is in no flow code or block"))?;
            let (tt, pl) = &self.placed[idx];
            let f = flow(&pl.inst.flow).ok_or("not in the table")?;
            let path = f.paths.iter().find(|p| {
                p.from == (k, 0)
                    && match p.when {
                        When::Any => true,
                        When::NonZero => x == Some(true),
                        When::Zero => x == Some(false),
                    }
            });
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
                None => return Ok(End::Stop),
                Some((q, j)) => {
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
        let mut heads = Vec::new();
        for k in 0..code.blocks.len() {
            let h = match fact(k)?.head {
                Some(_) => self.label(&t.step(k, At::Head))?,
                None => self.label(&t.body(k))?,
            };
            heads.push(h);
        }
        let all: BTreeSet<u32> = heads.iter().copied().collect();
        if all.len() != heads.len() {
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
            let fk = fact(k)?.clone();
            for (pc, callee) in &fk.calls {
                let i = self.take(t, *pc, &crate::backend_link::CALLS, 0)?;
                if i.labels[..2] != [callee.entry(), callee.exit()] {
                    return Err(format!("block {k}: the call at {pc} is not of {callee:?}"));
                }
            }
            if let Link::Ends(_) = b.head {
                let at = match (t, self.p.layout.stack_start()) {
                    (Target::Main, 0) => 0,
                    (Target::Main, s) => {
                        let i = self.take(t, 0, &["main-start"], 0)?;
                        if i.k != s {
                            return Err(format!("main's stack starts at {}, not {s}", i.k));
                        }
                        len("main-start")
                    }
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
                        Target::Main if ss == 0 => ("main-halt", vec![t.exit()], 0),
                        Target::Main => ("main-end", vec![t.exit()], ss),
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
                            let p = fk.tail.ok_or("no tail code before a conditional entry")?;
                            if fact(d)?.head != Some(p) {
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
                                if self.follow(t, e, Some(x), &all)? != want {
                                    return wrong(&format!("with X {x}, not {want:?}"));
                                }
                            }
                        }
                        _ => {
                            if self.follow(t, e, None, &all)? != End::Land(heads[d]) {
                                return wrong("the jump lands elsewhere");
                            }
                        }
                    }
                }
                Link::Fork(f) => {
                    let p = fk.tail.ok_or("no tail code before a conditional jump")?;
                    for x in [true, false] {
                        let l = if x ^ p { f.labels[0] } else { f.labels[1] };
                        let d = dst(l).ok_or("no landing")?;
                        if fact(d)?.head != Some(p) {
                            return wrong(
                                "the landing clears another condition than the jump computes",
                            );
                        }
                        if self.follow(t, e, Some(x), &all)? != End::Land(heads[d]) {
                            return wrong(&format!("with X {x}, it does not land at {l:?}"));
                        }
                    }
                }
            }
        }
        Ok(())
    }
}
