//! The threaded pairs (#791): a `cond-pair` instance
//! (`recant_backend::flow::thread`) is a conditional jump `s: BNZ c, t`
//! straight into a conditional entry `t: CBNZ d, s`, through an empty
//! R-MIR block `B` that has no code.
//!
//! - **Which blocks** ([`threaded`]). Each `cond-pair` instance of a code
//!   names a block `B` of its R-MIR: the one whose head label `L` has the
//!   asm label `s` (`P_sL`) and whose tail label `M` has `t` (`P_tM`). `B`
//!   must have a jump head and tail with equal values and an empty body,
//!   in a module with stops (memory or park flags: `Layout::stops`); `L`
//!   comes from a fork tail (`A`) and `M` goes to a fork head (`C`). So
//!   `B` runs no statement and passes every word as it got it: the R-MIR
//!   run `A, B, C` is the run `A, C` with `A`'s label `L` read as `M`.
//! - **The view** ([`view`]). The simulation certificates run that R-MIR:
//!   `A`'s fork names `M` for `L`, and `B` names fresh labels that no
//!   link names, so it is reached by no run; `B` has no segment and no
//!   cut point (its body label is not in the program).
//! - **The runs** ([`runs`]): forward from `s` and from `t` (BR 0), and
//!   backward from each place a forward run ends but its own start, each
//!   case on `c`, `d` and their flags with where it ends, every register,
//!   flag and data word unchanged. Where `c` is `d` (an empty `if` arm), a
//!   case that needs both 0 and not 0 (or live and parked) is no case: it
//!   is left out, not proved from a false premise. The lemma
//!   ([`crate::backend_flow_pair_lemma`]) proves every case on the words
//!   at their real indices; the simulation ([`Pairs`]) takes them.

use crate::backend_flow::Placed;
use crate::pisa::{Mach, Why};
use crate::pisa_hook::Replaced;
use crate::pisa_word::{Cond, Val};
use crate::smtlib::{and, eq, not};
use recant_backend::flow::thread::{Thread, shape};
use recant_backend::rules::flows::Flow;
use recant_backend::{Compiled, Target};
use recant_emu::isa::Reg;
use recant_mir::ir::{Label, Link, Proc};
use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;

/// The template's name.
pub const PAIR: &str = "cond-pair";

/// Does template `f` read a second condition register (`d`)?
pub fn is_pair(f: &Flow) -> bool {
    f.roles.contains(&"d")
}

/// The threaded blocks of code `t` (R-MIR `code`) of `p` (module doc),
/// by block index.
pub fn threaded(p: &Compiled, t: Target, code: &Proc) -> Result<BTreeMap<usize, Thread>, String> {
    let named: BTreeSet<(String, String)> = p
        .flows
        .iter()
        .filter(|f| f.target == t && f.inst.flow == PAIR)
        .map(|f| match f.inst.labels.as_slice() {
            [s, t] => Ok((s.clone(), t.clone())),
            l => Err(format!("{PAIR}: labels {l:?}")),
        })
        .collect::<Result<_, String>>()?;
    // the simulation takes a pair's runs only with memory or flags
    if !named.is_empty() && !p.uses_memory() {
        return Err(format!(
            "{}: a {PAIR} in a module without stops",
            t.prefix()
        ));
    }
    let mut out = BTreeMap::new();
    let mut found = BTreeSet::new();
    for (k, b) in code.blocks.iter().enumerate() {
        let (Link::Jump(l, _), Link::Jump(m, _)) = (&b.head, &b.tail) else {
            continue;
        };
        let key = (t.link('s', *l), t.link('t', *m));
        if !named.contains(&key) {
            continue;
        }
        let th = shape(b, p.layout).ok_or_else(|| {
            format!("block {k}: a {PAIR} through a block with code, or in a module without stops")
        })?;
        let tail = code.blocks.iter().any(|x| match &x.tail {
            Link::Fork(f) => f.labels.contains(l),
            _ => false,
        });
        let head = code.blocks.iter().any(|x| match &x.head {
            Link::Fork(g) => g.labels.contains(m),
            _ => false,
        });
        if !tail || !head {
            return Err(format!("block {k}: a {PAIR} not from a fork into a fork"));
        }
        found.insert(key);
        out.insert(k, th);
    }
    if found != named {
        return Err(format!("{}: a {PAIR} names no threaded block", t.prefix()));
    }
    Ok(out)
}

/// The R-MIR `code` the simulation runs with its threaded blocks `th`
/// (module doc).
pub fn view(code: &Proc, th: &BTreeMap<usize, Thread>) -> Result<Proc, String> {
    let mut blocks: Vec<_> = code.blocks.iter().map(|b| (**b).clone()).collect();
    let used: BTreeSet<u32> = blocks
        .iter()
        .flat_map(|b| b.head.labels().iter().chain(b.tail.labels()).map(|l| l.0))
        .collect();
    for (i, (k, x)) in th.iter().enumerate() {
        for b in blocks.iter_mut() {
            if let Link::Fork(f) = &mut b.tail {
                for l in f.labels.iter_mut().filter(|l| **l == x.jump) {
                    *l = x.entry;
                }
            }
        }
        let fresh = |j: u32| Label(u32::MAX - 2 * i as u32 - j);
        let (a, z) = (fresh(0), fresh(1));
        if used.contains(&a.0) || used.contains(&z.0) {
            return Err(format!("block {k}: no fresh label"));
        }
        let b = &mut blocks[*k];
        if let (Link::Jump(l, _), Link::Jump(m, _)) = (&mut b.head, &mut b.tail) {
            (*l, *m) = (a, z);
        }
    }
    Ok(Proc {
        borrowed: Vec::new(),
        name: code.name.clone(),
        blocks: blocks.into_iter().map(Arc::new).collect(),
    })
}

/// One fact a case reads of its start machine.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Atom {
    /// The register is 0 (`true`) or not.
    Zero(Reg, bool),
    /// The register's flag is live (`true`) or not.
    Live(Reg, bool),
}

/// Where a case's run ends: at this PC with BR 0, or a stop (why, and
/// the machine's PC and BR there).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Out {
    /// It reaches this PC with BR 0.
    Land(u32),
    /// It stops so, the PC and BR as there.
    Stop(Why, u32, u32),
}

/// One case: from a machine where every atom holds, the run ends as
/// `out` says, every register, flag and data word unchanged.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Case {
    /// What it reads.
    pub atoms: Vec<Atom>,
    /// Where it ends.
    pub out: Out,
}

/// The runs of one placed pair (module doc): forward from each start
/// (its PC, BR 0), backward from each end (its PC and BR).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Runs {
    /// Forward, by start.
    pub fwd: Vec<(u32, Vec<Case>)>,
    /// Backward, by end.
    pub back: Vec<((u32, u32), Vec<Case>)>,
}

/// `atoms` with each atom once; `None` where two contradict (`c` is `d`).
fn simplify(atoms: &[Atom]) -> Option<Vec<Atom>> {
    let mut out: Vec<Atom> = Vec::new();
    for a in atoms {
        let clash = out.iter().any(|b| match (a, b) {
            (Atom::Zero(r, x), Atom::Zero(q, y)) | (Atom::Live(r, x), Atom::Live(q, y)) => {
                r == q && x != y
            }
            _ => false,
        });
        if clash {
            return None;
        }
        if !out.contains(a) {
            out.push(*a);
        }
    }
    Some(out)
}

/// The runs of the placed pair `pl` (module doc).
pub fn runs(pl: &Placed) -> Result<Runs, String> {
    let ([c, d], [s, t]) = (pl.inst.regs.as_slice(), pl.at.as_slice()) else {
        return Err(format!("{}: not a pair placed", pl.inst.flow));
    };
    let (c, d, s, t) = (*c, *d, *s, *t);
    let off = t.wrapping_sub(s);
    use Atom::{Live, Zero};
    use Out::{Land, Stop};
    let (lc, pc, ld, pd) = (Live(c, true), Live(c, false), Live(d, true), Live(d, false));
    let (zc, nc, zd, nd) = (Zero(c, true), Zero(c, false), Zero(d, true), Zero(d, false));
    let park = |pc: u32, br: u32| Stop(Why::TPark, pc, br);
    let come = |pc: u32, br: u32| Stop(Why::TCome, pc, br);
    let table = |rows: Vec<(Vec<Atom>, Out)>| -> Vec<Case> {
        rows.into_iter()
            .filter_map(|(a, out)| {
                Some(Case {
                    atoms: simplify(&a)?,
                    out,
                })
            })
            .collect()
    };
    let (s1, t1) = (s.wrapping_add(1), t.wrapping_add(1));
    let fwd = vec![
        (
            s,
            table(vec![
                (vec![pc], park(s, 0)),
                (vec![lc, zc], Land(s1)),
                (vec![lc, nc, pd], park(t, off)),
                (vec![lc, nc, ld, zd], come(t, off)),
                (vec![lc, nc, ld, nd], Land(t1)),
            ]),
        ),
        (
            t,
            table(vec![
                (vec![pd], park(t, 0)),
                (vec![ld, zd], Land(t1)),
                (vec![ld, nd], come(t, 0)),
            ]),
        ),
    ];
    let all_back = vec![
        (
            (t1, 0),
            table(vec![
                (vec![pd], park(t1, 0)),
                (vec![ld, zd], Land(t)),
                (vec![ld, nd, pc], park(t, off)),
                (vec![ld, nd, lc, zc], come(t, off)),
                (vec![ld, nd, lc, nc], Land(s)),
            ]),
        ),
        (
            (s1, 0),
            table(vec![
                (vec![pc], park(s1, 0)),
                (vec![lc, zc], Land(s)),
                (vec![lc, nc], come(s1, 0)),
            ]),
        ),
        (
            (t, off),
            table(vec![
                (vec![pc], park(t, off)),
                (vec![lc, zc], come(t, off)),
                (vec![lc, nc], Land(s)),
            ]),
        ),
    ];
    // backward from every forward end but a stop at its own start
    let mut ends = BTreeSet::new();
    for (start, cases) in &fwd {
        for x in cases {
            match x.out {
                Land(p) => _ = ends.insert((p, 0)),
                Stop(_, p, br) if (p, br) != (*start, 0) => _ = ends.insert((p, br)),
                Stop(..) => {}
            }
        }
    }
    let back: Vec<_> = all_back
        .into_iter()
        .filter(|(at, _)| ends.contains(at))
        .collect();
    if back.len() != ends.len() {
        return Err(format!("{}: an end with no backward run", pl.inst.flow));
    }
    let starts = fwd
        .iter()
        .map(|(k, v)| ((*k, 0), v))
        .chain(back.iter().map(|(k, v)| (*k, v)));
    for (at, cases) in starts {
        once_each(&[c, d], cases).map_err(|e| format!("{} from {at:?}: {e}", pl.inst.flow))?;
    }
    Ok(Runs { fwd, back })
}

/// Does exactly one of `cases` hold of every machine? Each register of
/// `regs` (one, where `c` is `d`) live or parked and 0 or not: every
/// combination (4 per register) is checked, so a case left out (or two
/// that overlap) is refused, not silently dropped.
pub fn once_each(regs: &[Reg], cases: &[Case]) -> Result<(), String> {
    let mut regs = regs.to_vec();
    regs.dedup();
    let n = regs.len();
    for bits in 0..(1u32 << (2 * n)) {
        // register `k`: live at bit 2k, 0 at bit 2k + 1
        let on = |r: Reg, b: u32| {
            let k = regs.iter().position(|q| *q == r);
            k.map(|k| bits >> (2 * k + b as usize) & 1 == 1)
        };
        let holds = |x: &Case| {
            x.atoms.iter().all(|a| match *a {
                Atom::Live(r, l) => on(r, 0) == Some(l),
                Atom::Zero(r, z) => on(r, 1) == Some(z),
            })
        };
        let k = cases.iter().filter(|x| holds(x)).count();
        if k != 1 {
            return Err(format!(
                "{k} cases hold of the machine {bits:#b} on {regs:?}"
            ));
        }
    }
    Ok(())
}

/// `r` moved by `d` (every PC; BR is relative) and its registers renamed
/// by `pi` (canonical to real, by bits).
fn moved(r: &Runs, d: u32, pi: &BTreeMap<u32, u32>) -> Option<Runs> {
    let reg = |x: Reg| pi.get(&x.bits()).map(|b| Reg::from_bits(*b));
    let case = |x: &Case| -> Option<Case> {
        let atoms = x.atoms.iter().map(|a| match *a {
            Atom::Zero(q, z) => Some(Atom::Zero(reg(q)?, z)),
            Atom::Live(q, l) => Some(Atom::Live(reg(q)?, l)),
        });
        let out = match x.out {
            Out::Land(p) => Out::Land(p.wrapping_add(d)),
            Out::Stop(w, p, br) => Out::Stop(w, p.wrapping_add(d), br),
        };
        Some(Case {
            atoms: atoms.collect::<Option<_>>()?,
            out,
        })
    };
    let cases = |v: &[Case]| v.iter().map(case).collect::<Option<Vec<_>>>();
    let fwd = r
        .fwd
        .iter()
        .map(|(k, v)| Some((k.wrapping_add(d), cases(v)?)));
    let back = r
        .back
        .iter()
        .map(|((k, br), v)| Some(((k.wrapping_add(d), *br), cases(v)?)));
    Some(Runs {
        fwd: fwd.collect::<Option<_>>()?,
        back: back.collect::<Option<_>>()?,
    })
}

/// The runs of every placed pair, for the simulation (module doc): by
/// start forward, by end (PC and BR) backward.
#[derive(Clone, Debug, Default)]
pub struct Pairs {
    pub(crate) fwd: BTreeMap<u32, Vec<Case>>,
    pub(crate) back: BTreeMap<(u32, u32), Vec<Case>>,
}

/// The [`Pairs`] of the placed instances `placed` (the pairs among them).
pub fn pairs(placed: &BTreeSet<Placed>) -> Result<Pairs, String> {
    let mut out = Pairs::default();
    for pl in placed.iter().filter(|pl| pl.inst.flow == PAIR) {
        let r = runs(pl)?;
        // the runs the canonical lemma proves, moved and renamed, are these
        let (canon, pi) = crate::backend_place::canonical(pl)?;
        let (Some(&c0), Some(&g0)) = (canon.at.first(), pl.at.first()) else {
            return Err(format!("{PAIR}: no pieces"));
        };
        if moved(&runs(&canon)?, g0.wrapping_sub(c0), &pi).as_ref() != Some(&r) {
            return Err(format!(
                "{PAIR} at {:?}: its runs are not its lemma's",
                pl.at
            ));
        }
        for (k, v) in r.fwd {
            if out.fwd.insert(k, v).is_some() {
                return Err(format!("two pairs start at {k}"));
            }
        }
        for (k, v) in r.back {
            if out.back.insert(k, v).is_some() {
                return Err(format!("two pairs end at {k:?}"));
            }
        }
    }
    Ok(out)
}

/// The condition of `a` on machine `m`: a literally live flag folds
/// (no split where nothing is parked, as [`crate::sim_jumps`]).
fn atom(m: &Mach, a: Atom) -> Cond {
    let zero = Val::C(0).term();
    match a {
        Atom::Zero(r, z) => {
            let x = eq(&m.regs[r.index()].term(), &zero);
            Cond::S(if z { x } else { not(&x) })
        }
        Atom::Live(r, l) => {
            let f = &m.park[r.index()];
            match (*f == crate::machine::live(), l) {
                (true, x) => Cond::K(x),
                (false, true) => Cond::S(eq(f, &crate::machine::live())),
                (false, false) => Cond::S(crate::machine::parked(f)),
            }
        }
    }
}

/// The outcomes of `cases` from `m`, each under its atoms.
fn outcomes(m: &Mach, cases: &[Case]) -> Vec<(Cond, Replaced)> {
    let mut out = Vec::new();
    for x in cases {
        let mut terms = Vec::new();
        let mut never = false;
        for a in &x.atoms {
            match atom(m, *a) {
                Cond::K(true) => {}
                Cond::K(false) => never = true,
                Cond::S(s) => terms.push(s),
            }
        }
        if never {
            continue;
        }
        let g = match terms.len() {
            0 => Cond::K(true),
            1 => Cond::S(terms.remove(0)),
            _ => Cond::S(and(&terms)),
        };
        let mut here = m.clone();
        let r = match x.out {
            Out::Land(p) => {
                (here.pc, here.br) = (p, 0);
                Replaced::Run(here)
            }
            Out::Stop(why, p, br) => {
                (here.pc, here.br) = (p, br);
                Replaced::Stop(why, here)
            }
        };
        out.push((g, r));
    }
    out
}

impl Pairs {
    /// Forward from `m` (at its PC, BR 0): its pair's cases, if a pair
    /// starts there.
    pub(crate) fn ran(&self, m: &Mach) -> Option<Vec<(Cond, Replaced)>> {
        let cases = self.fwd.get(&m.pc).filter(|_| m.br == 0)?;
        Some(outcomes(m, cases))
    }

    /// Backward from `m`, whose own PC is `pc`: its pair's cases, if a
    /// pair ends there with `m`'s BR.
    pub(crate) fn undone(&self, pc: u32, m: &Mach) -> Option<Vec<(Cond, Replaced)>> {
        let cases = self.back.get(&(pc, m.br))?;
        Some(outcomes(m, cases))
    }
}
