//! The word rules' lemmas with park flags (#358): in a module with memory
//! or park flags, a statement's code runs as its effect in the simulation
//! certificates ([`crate::sim_backend`]) only on the lemmas of its
//! instances that allow a parked register, as well as their words.
//!
//! **The claim**, of a canonical instance of a word rule (its lemma
//! [`crate::backend_rules::lemma`] with a free flag on every register but
//! the temporaries, which are live): forward from the code's first word,
//! - when no register the code names (the spec's operands, but the
//!   temporaries) is parked, the run reaches the code's end with the
//!   rule's meaning (as the words' lemma states it) and every flag
//!   unchanged;
//! - when the first line of the code's straight-line prefix (the lines
//!   before its first branch or come-from) that names a parked register
//!   is line `j`, the run stops with `TPark` at line `j`, with every
//!   register but the temporaries, every flag and every data word as at
//!   the start.
//!
//! A register named only after the prefix (`rotlv`'s `d`, which a branch
//! may skip) is in neither case; the structural check takes an instance
//! only where every such register was named, live, by an earlier
//! instance ([`crate::backend_struct`], the stop discipline). The backward
//! run needs no lemma of its own: from the end with no named register
//! parked, R-STEP undoes the forward run ([`crate::sim_back`]).

use crate::machine;
use crate::pisa::{Mach, Stop, Why};
use crate::pisa_decode::decode;
use crate::pisa_merge::Merged;
use crate::smtlib::{Script, and, app, eq, lit, or};
use std::collections::BTreeSet;

/// One line of a rule's code: the registers it names, and whether it is a
/// branch or a come-from (it has an offset field).
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Line {
    pub(crate) regs: Vec<u32>,
    pub(crate) branch: bool,
}

/// The lines of the code `words`, one instruction each.
pub(crate) fn lines(words: &[u32]) -> Result<Vec<Line>, String> {
    words
        .iter()
        .map(|w| {
            let d = decode(*w)?;
            let regs = crate::pisa_operands::operands(d.name)?
                .iter()
                .map(|f| d.field(f))
                .collect::<Result<Vec<u32>, String>>()?;
            Ok(Line {
                regs,
                branch: d.field("off").is_ok(),
            })
        })
        .collect()
}

/// The number of lines of the straight-line prefix: before the first
/// branch or come-from.
pub(crate) fn prefix(lines: &[Line]) -> usize {
    lines.iter().position(|l| l.branch).unwrap_or(lines.len())
}

/// The backward check line of a code (#433): the last line that names a
/// register other than r0 and the temporaries `temps`, where no line at or
/// past it is a branch or a come-from (so every backward path meets it
/// first); `None` where there is no such line.
pub(crate) fn back_line(lines: &[Line], temps: &[u32]) -> Option<usize> {
    let names = |l: &Line| l.regs.iter().any(|r| *r != 0 && !temps.contains(r));
    let j = lines.iter().rposition(names)?;
    match lines[j..].iter().any(|l| l.branch) {
        true => None,
        false => Some(j),
    }
}

/// The free flags of a parked lemma: one per register but r0 and the
/// temporaries (live), declared in `s` and added to `inputs`.
pub(crate) fn flags(s: &mut Script, temps: &[u32], inputs: &mut Vec<String>) -> Vec<String> {
    let mut park = vec![machine::live()];
    for n in 1..32u32 {
        match temps.contains(&n) {
            true => park.push(machine::live()),
            false => {
                let f = s.declare(&format!("f{n}"), machine::PARK);
                inputs.push(f.clone());
                park.push(f);
            }
        }
    }
    park
}

/// The claims of a parked lemma (module doc): `done` the words' claim on
/// the merged end `fin`, the code `code` at `base`, the start `m0` (its
/// flags free), the runs' stops, and the temporaries.
pub(crate) fn claims(
    code: &[u32],
    base: u32,
    (m0, temps): (&Mach, &[u32]),
    (done, fin): (Vec<String>, &Merged),
    stops: &[Stop],
) -> Result<Vec<String>, String> {
    let ls = lines(code)?;
    let named = |l: &Line| -> Vec<u32> {
        l.regs
            .iter()
            .copied()
            .filter(|r| *r != 0 && !temps.contains(r))
            .collect()
    };
    let parked = |rs: &[u32]| {
        let ps: Vec<String> = rs
            .iter()
            .map(|r| machine::parked(&m0.park[*r as usize]))
            .collect();
        machine::any(&ps)
    };
    let all: BTreeSet<u32> = ls.iter().flat_map(named).collect();
    let all: Vec<u32> = all.into_iter().collect();
    let mut end = done;
    end.extend((0..32).map(|n| eq(&fin.park[n], &m0.park[n])));
    let mut out = vec![app("=>", &[&crate::smtlib::not(&parked(&all)), &and(&end)])];
    let mut earlier: Vec<u32> = Vec::new();
    for (j, l) in ls.iter().take(prefix(&ls)).enumerate() {
        let here = named(l);
        if here.is_empty() {
            continue;
        }
        let first = and(&[parked(&here), crate::smtlib::not(&parked(&earlier))]);
        let at = base + j as u32;
        let each: Vec<String> = stops
            .iter()
            .filter(|t| t.why == Why::TPark && t.m.next(recant_mir::ir::Dir::Forward) == at)
            .map(|t| and(&[t.guard.clone(), unchanged(t, m0, temps)]))
            .collect();
        out.push(app("=>", &[&first, &or(&each)]));
        earlier.extend(here);
    }
    Ok(out)
}

/// The claim of a backward stop lemma (#433): backward from the code's end
/// `m0` (the code `code` at `base`, its flags free), when a register that
/// its backward check line ([`back_line`]) names is parked, the run stops
/// with `TPark` there, the machine as at the end but the temporaries.
pub(crate) fn back_claims(
    code: &[u32],
    base: u32,
    (m0, temps): (&Mach, &[u32]),
    stops: &[Stop],
) -> Result<Vec<String>, String> {
    let ls = lines(code)?;
    let j = back_line(&ls, temps).ok_or("no backward check line")?;
    let ps: Vec<String> = ls[j]
        .regs
        .iter()
        .filter(|r| **r != 0 && !temps.contains(r))
        .map(|r| machine::parked(&m0.park[*r as usize]))
        .collect();
    let at = base + j as u32;
    let each: Vec<String> = stops
        .iter()
        .filter(|t| t.why == Why::TPark && t.m.next(recant_mir::ir::Dir::Backward) == at)
        .map(|t| and(&[t.guard.clone(), unchanged(t, m0, temps)]))
        .collect();
    Ok(vec![app("=>", &[&machine::any(&ps), &or(&each)])])
}

/// A `Bool`: the machine of stop `t` is `m0` but the temporaries' words.
fn unchanged(t: &Stop, m0: &Mach, temps: &[u32]) -> String {
    let mut all: Vec<String> = (1..32u32)
        .filter(|n| !temps.contains(n))
        .map(|n| eq(&t.m.reg(n).term(), &m0.reg(n).term()))
        .collect();
    all.extend((0..32).map(|n| eq(&t.m.park[n], &m0.park[n])));
    let zero = lit(32, 0);
    let addrs: BTreeSet<u32> = t.m.mem.keys().chain(m0.mem.keys()).copied().collect();
    for a in addrs {
        all.push(eq(&t.m.word(a).term(), &m0.word(a).term()));
    }
    if let (Some(x), Some(y)) = (&t.m.stack, &m0.stack) {
        let offs: BTreeSet<u32> = x.words.keys().chain(y.words.keys()).copied().collect();
        let at = |s: &crate::pisa_stack::Stack, k: u32| {
            s.words.get(&k).map_or_else(|| zero.clone(), |v| v.term())
        };
        all.extend(offs.into_iter().map(|k| eq(&at(x, k), &at(y, k))));
    }
    and(&all)
}
