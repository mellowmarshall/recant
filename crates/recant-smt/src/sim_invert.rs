//! The `invert` certificate by simulation, for every procedure, loops and
//! recursion included (crate README, Simulation certificates).
//!
//! The relation comes from the inverter's structure: the inverse of a
//! procedure ([`recant_mir::invert::proc`]) has the same labels, each
//! block's head and tail swapped. So a run of the procedure at label `L`
//! with words `w` is related to a run of the inverse at `L` with `w`; the
//! cut points are the labels, and each segment between two of them is one
//! block. For every block `b`, from free words and a free entry, the
//! solver proves: if `b` runs (its entry assertion holds and its calls
//! end), the block of the inverse entered where `b` leaves runs, and it
//! leaves where `b` was entered with the words `b` was entered with. The
//! same with the procedure and the inverse swapped.
//!
//! **Calls, by induction over depth.** Each call is cut: a call of `q` in
//! direction `d` gives free words and a free `Bool` that it ends. A call
//! of `q` in the other direction in the mirrored block may assume `q`'s
//! own claim: if its words are the ones the first call gave, it ends with
//! the words the first call had. Each certificate proves that claim for
//! its procedure, assuming it for every call, so it holds at every depth:
//! a callee runs with one unit of fuel less (core.bend `exec`).
//!
//! **Park flags and memory** (#332). In a module with a memory, park or
//! burn statement, each block is entered with a free park flag per value
//! and a free memory (its array and size) as well; "b runs" also means
//! that no instruction, entry or call of it stops, and the mirrored block
//! must run without a stop and give back the flags and the memory too, or
//! stop with `SHorizon` (the inverse of a `burn` is a horizon,
//! R-HORIZON: the inverse run of a procedure that burns stops there). A
//! block that must stop (`crate::machine::must_stop`, an `unburn`) is left
//! out of the premise that every block can run.
//! A call's outcome then has its flags and memory (`crate::sim_invert_calls`).
//!
//! **Fuel and budget.** The proof is about words and labels; fuel and the
//! iteration budget follow from the structure, which this module checks
//! (not the solver): the mirrored block of every link has the same labels
//! and the same region (`if` or loop). A forward run that ends passes a
//! sequence of labels; the inverse run from its end passes the same labels
//! in reverse, so it enters the same loops at the same depth, returns to
//! each loop's top as often, and makes the same calls at the same fuel. It
//! therefore ends with the same fuel and budget. A run that stops (fuel,
//! budget, an assertion) or never ends is outside the claim.

use crate::cert::{Certificate, Claim, two_checks};
use crate::machine::{self, Mem};
use crate::rmir::{EncodeError, Target};
use crate::rmir_block::{Blocks, Exit, Via};
use crate::rmir_state::Side;
use crate::sim_invert_calls::{Match, Record};
use crate::smtlib::{Script, Sort, and, app, eq, not};
use recant_mir::invert;
use recant_mir::ir::{Instr, Label, Link, Proc};
use recant_mir::wf::Checked;
use std::collections::HashMap;
use std::fmt;

/// Why an `invert` simulation certificate is not made.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum InvertError {
    /// The R-MIR is not as a checked module has it.
    Rmir(EncodeError),
    /// The inverse is not the mirror of the procedure at a link (the
    /// labels or the region differ), so the fuel argument fails.
    NotMirror(String),
}

impl fmt::Display for InvertError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            InvertError::Rmir(e) => write!(f, "R-MIR: {e}"),
            InvertError::NotMirror(m) => write!(f, "not a mirror: {m}"),
        }
    }
}

impl std::error::Error for InvertError {}

impl From<EncodeError> for InvertError {
    fn from(e: EncodeError) -> Self {
        InvertError::Rmir(e)
    }
}

/// The claim of [`invert`].
macro_rules! invert_claim {
    () => {
        "For every block b of the procedure and of its inverse, every entry and all words: if b runs from its entry (its entry assertion holds and its calls end), the mirrored block, entered where b leaves with b's end words, runs and leaves where b was entered with the words b was entered with. A call may assume the callee's claim at the words the mirrored call gave."
    };
}

/// A procedure and its inverse, with the label of the inverse that each
/// label of the procedure is.
#[derive(Clone, Debug)]
pub struct Mirror<'p> {
    /// The procedure.
    pub forward: &'p Proc,
    /// Its inverse.
    pub inverse: &'p Proc,
    /// The inverse's label for each of the procedure's labels.
    pub labels: HashMap<Label, Label>,
    /// Runs have park flags and memory (the module has a memory, park or
    /// burn statement); else words alone.
    pub machine: bool,
}

/// The `invert` certificate of `target` of `c`: the inverse is
/// [`invert::proc`], with the same labels.
#[doc = invert_claim!()]
/// The premise, which must be `sat`, is that every block can run.
pub fn invert(c: &Checked, target: Target, name: &str) -> Result<Certificate, InvertError> {
    let m = c.module();
    let p = match target {
        Target::Main => &m.main,
        Target::Proc(i) => m.procs.get(i).ok_or_else(|| {
            InvertError::Rmir(EncodeError::Malformed {
                proc: name.to_string(),
                msg: format!("no procedure {i}"),
            })
        })?,
    };
    let q = invert::proc(p);
    let machine = std::iter::once(&m.main)
        .chain(&m.procs)
        .flat_map(|p| &p.blocks)
        .flat_map(|b| &b.body)
        .any(|i| matches!(i, Instr::Mem { .. } | Instr::Flag { .. }));
    let labels = p
        .blocks
        .iter()
        .flat_map(|b| b.head.labels())
        .map(|l| (*l, *l))
        .collect();
    mirror(
        &Mirror {
            forward: p,
            inverse: &q,
            labels,
            machine,
        },
        name,
    )
}

/// The `invert` certificate of a procedure against an inverse with its
/// label map (the claim of [`invert`]).
pub fn mirror(m: &Mirror, name: &str) -> Result<Certificate, InvertError> {
    let mut s = Script::new();
    s.comment(&format!(
        "recant-smt invert certificate (simulation): {name}\nclaim: {}\nthe first check-sat (every block can run) must be sat, the second unsat",
        invert_claim!()
    ));
    let q = mirrored(&mut s, m, "")?;
    let mut premises = s.clone();
    premises.assert_named("every_block_can_run", &and(&q.runs));
    s.assert_named("mirror_fails", &not(&and(&q.claims)));
    Ok(Certificate {
        lemmas: Vec::new(),
        claim: Claim::InvertSim,
        name: name.to_string(),
        query: two_checks(&premises, &s),
        inputs: q.inputs,
        refine: None,
    })
}

/// The claims of [`mirror`] in `s`, their names prefixed with `prefix`:
/// for every block, the `Bool` that it runs, and the claim that its mirror
/// undoes it.
pub(crate) fn mirrored(s: &mut Script, m: &Mirror, prefix: &str) -> Result<Query, InvertError> {
    let back: HashMap<Label, Label> = m.labels.iter().map(|(a, b)| (*b, *a)).collect();
    let mut q = Query {
        blocks: Blocks::default(),
        inputs: Vec::new(),
        runs: Vec::new(),
        claims: Vec::new(),
    };
    for (tag, a, b, map) in [
        ("f", m.forward, m.inverse, &m.labels),
        ("b", m.inverse, m.forward, &back),
    ] {
        for k in 0..a.blocks.len() {
            let tag = format!("{prefix}{tag}{k}");
            match m.machine {
                true => q.machine_block(s, &tag, a, k, b, map)?,
                false => q.block(s, &tag, a, k, b, map)?,
            }
        }
    }
    Ok(q)
}

/// The query under construction.
pub(crate) struct Query {
    blocks: Blocks,
    /// Every declared input, for the counterexample.
    pub(crate) inputs: Vec<String>,
    /// For each block: the `Bool` that it runs.
    pub(crate) runs: Vec<String>,
    /// For each block: its claim.
    pub(crate) claims: Vec<String>,
}

impl Query {
    fn declare(&mut self, s: &mut Script, name: String, sort: Sort) -> String {
        let n = s.declare(&name, sort);
        self.inputs.push(n.clone());
        n
    }

    /// The obligation of block `k` of `a`, mirrored in `b` by `map`.
    fn block(
        &mut self,
        s: &mut Script,
        tag: &str,
        a: &Proc,
        k: usize,
        b: &Proc,
        map: &HashMap<Label, Label>,
    ) -> Result<(), InvertError> {
        let blk = &a.blocks[k];
        let words: Vec<String> = (0..blk.head.values().len())
            .map(|i| self.declare(s, format!("{tag}_x{i}"), Sort::Bv(32)))
            .collect();
        let via = match &blk.head {
            Link::Ends(_) => Via::Begin,
            Link::Jump(l, _) => Via::Label(*l),
            Link::Fork(_) => Via::First(self.declare(s, format!("{tag}_first"), Sort::Bool)),
        };
        let entered = self.blocks.assertion(s, &a.name, &blk.head, &via, &words)?;
        let mut first = Record {
            tag: tag.to_string(),
            made: Vec::new(),
            inputs: Vec::new(),
        };
        let one = self.blocks.run(s, &mut first, &a.name, blk, &words)?;
        self.inputs.append(&mut first.inputs);
        let mut runs = vec![entered];
        runs.extend(one.calls.iter().map(|c| c.ok.clone()));
        let runs = and(&runs);
        // the mirrored block, entered where this one leaves
        let (k2, via2) = enter(b, &one.exit, map)?;
        let blk2 = &b.blocks[k2];
        let entered2 = self
            .blocks
            .assertion(s, &b.name, &blk2.head, &via2, &one.words)?;
        let mut second = Match {
            tag: tag.to_string(),
            made: &first.made,
            inputs: Vec::new(),
        };
        let two = self.blocks.run(s, &mut second, &b.name, blk2, &one.words)?;
        self.inputs.append(&mut second.inputs);
        let mut back = vec![entered2, left_by(&two.exit, &blk.head, &via, map)?];
        back.extend(two.calls.iter().map(|c| c.ok.clone()));
        back.extend(two.words.iter().zip(&words).map(|(x, y)| eq(x, y)));
        self.claims.push(app("=>", &[&runs, &and(&back)]));
        self.runs.push(runs);
        Ok(())
    }
}

impl Query {
    /// [`Query::block`] in a run with park flags and memory.
    fn machine_block(
        &mut self,
        s: &mut Script,
        tag: &str,
        a: &Proc,
        k: usize,
        b: &Proc,
        map: &HashMap<Label, Label>,
    ) -> Result<(), InvertError> {
        let blk = &a.blocks[k];
        let n = blk.head.values().len();
        let words: Vec<String> = (0..n)
            .map(|i| self.declare(s, format!("{tag}_x{i}"), Sort::Bv(32)))
            .collect();
        let parks: Vec<String> = (0..n)
            .map(|i| self.declare(s, format!("{tag}_p{i}"), machine::PARK))
            .collect();
        // an array is no counterexample input (the model reader reads words)
        let mem = Mem {
            array: s.declare(&format!("{tag}_mem"), Sort::Mem),
            size: self.declare(s, format!("{tag}_msize"), Sort::Bv(32)),
        };
        let via = match &blk.head {
            Link::Ends(_) => Via::Begin,
            Link::Jump(l, _) => Via::Label(*l),
            Link::Fork(_) => Via::First(self.declare(s, format!("{tag}_first"), Sort::Bool)),
        };
        let mut events = self
            .blocks
            .entry(s, &a.name, (&blk.head, &via), &words, &parks)?;
        let mut first = Record {
            tag: tag.to_string(),
            made: Vec::new(),
            inputs: Vec::new(),
        };
        let side = Side::machine(blk.head.values(), &parks, Some(mem.clone()));
        let one = self
            .blocks
            .run_in(s, &mut first, &a.name, blk, &words, side)?;
        self.inputs.append(&mut first.inputs);
        events.extend(one.events.iter().cloned());
        let runs = not(&machine::first(&events).0);
        let must_stop = machine::must_stop(&events);
        let (k2, via2) = enter(b, &one.exit, map)?;
        let blk2 = &b.blocks[k2];
        let mut events2 =
            self.blocks
                .entry(s, &b.name, (&blk2.head, &via2), &one.words, &one.parks)?;
        let mut second = Match {
            tag: tag.to_string(),
            made: &first.made,
            inputs: Vec::new(),
        };
        let mem2 = Mem {
            array: one.mem.clone().unwrap_or_else(|| mem.array.clone()),
            size: mem.size.clone(),
        };
        let side2 = Side::machine(blk2.head.values(), &one.parks, Some(mem2));
        let two = self
            .blocks
            .run_in(s, &mut second, &b.name, blk2, &one.words, side2)?;
        self.inputs.append(&mut second.inputs);
        events2.extend(two.events.iter().cloned());
        let mut back = vec![
            not(&machine::first(&events2).0),
            left_by(&two.exit, &blk.head, &via, map)?,
        ];
        back.extend(two.words.iter().zip(&words).map(|(x, y)| eq(x, y)));
        back.extend(two.parks.iter().zip(&parks).map(|(x, y)| eq(x, y)));
        back.extend(two.mem.iter().map(|m| eq(m, &mem.array)));
        // or the mirror stops at a horizon (an `unburn`, R-HORIZON)
        let (stops, code) = machine::first(&events2);
        let horizon = and(&[stops, eq(&code, &machine::Code::Horizon.lit())]);
        let undone = crate::smtlib::or(&[and(&back), horizon]);
        self.claims.push(app("=>", &[&runs, &undone]));
        if !must_stop {
            self.runs.push(runs);
        }
        Ok(())
    }
}

/// The block of `b` a run enters when it leaves by `exit`, and how.
fn enter(b: &Proc, exit: &Exit, map: &HashMap<Label, Label>) -> Result<(usize, Via), InvertError> {
    let at = |l: &Label| {
        map.get(l)
            .copied()
            .ok_or_else(|| InvertError::NotMirror(format!("L{} has no mirrored label", l.0)))
    };
    let find = |want: &dyn Fn(&Link) -> bool| {
        b.blocks.iter().position(|x| want(&x.head)).ok_or_else(|| {
            InvertError::NotMirror(format!("no block of the mirror enters at {exit:?}"))
        })
    };
    Ok(match exit {
        Exit::End => (find(&|h| matches!(h, Link::Ends(_)))?, Via::Begin),
        Exit::Jump(l) => {
            let l = at(l)?;
            (
                find(&|h| matches!(h, Link::Jump(m, _) if *m == l))?,
                Via::Label(l),
            )
        }
        Exit::Fork {
            labels,
            region,
            first,
        } => {
            let ls = [at(&labels[0])?, at(&labels[1])?];
            let k = find(&|h| matches!(h, Link::Fork(f) if f.labels == ls && f.region == *region))?;
            (k, Via::First(first.clone()))
        }
    })
}

/// A `Bool`: the mirrored block leaves by `exit` where the first block
/// was entered (at `head` by `via`).
fn left_by(
    exit: &Exit,
    head: &Link,
    via: &Via,
    map: &HashMap<Label, Label>,
) -> Result<String, InvertError> {
    let at = |l: &Label| map.get(l).copied();
    let wrong = || {
        InvertError::NotMirror(format!(
            "the mirror leaves by {exit:?}, not back at {head:?}"
        ))
    };
    match (exit, head, via) {
        (Exit::End, Link::Ends(_), _) => Ok("true".to_string()),
        (Exit::Jump(m), Link::Jump(l, _), _) if at(l) == Some(*m) => Ok("true".to_string()),
        (
            Exit::Fork {
                labels,
                region,
                first,
            },
            Link::Fork(f),
            Via::First(v),
        ) if f.region == *region
            && at(&f.labels[0]) == Some(labels[0])
            && at(&f.labels[1]) == Some(labels[1]) =>
        {
            Ok(eq(first, v))
        }
        _ => Err(wrong()),
    }
}
