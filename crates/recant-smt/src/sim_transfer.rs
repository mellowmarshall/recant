//! The call code's transfers as the simulation certificates run them
//! (#418): a call's `SWAPBR`s into its callee and back, and `main`'s
//! `HALT`, each by its lemma ([`crate::backend_transfer`]), with no word
//! of it run.
//!
//! **Forward** ([`Transfers::ran`]). At a call's site with BR 0, outside
//! calls, `c - p` in r31 and r31's flag the live literal, the hook puts
//! the path at the callee's begin `c + 1` with the site on the calls in
//! progress (where the call summary takes it, [`crate::sim_call`]); at
//! the callee's exit inside that call, with `p - e` in r31, at `p + 1`
//! with the site taken off; at `main`'s `HALT` with BR 0 it stops there
//! with `THalt`. **Backward** ([`Transfers::undone`]). At `p + 1` with
//! BR 0 outside calls, or at `c + 1` inside the site's call, with the same
//! link and flag, the hook puts the path at the transfer's start: by the
//! lemma the forward run from that machine reaches this one, every step
//! running, none a horizon, so by R-STEP (`fwd_then_bwd`,
//! spec/isa/LAWS.bend) the backward run from here gives it back, as for a
//! stretch ([`crate::sim_links`]). Elsewhere the words run, counted
//! ([`crate::sim_backend::fallbacks`]); so are the link `EXCH`s of a
//! saving entry and exit, which have no lemma yet.

use crate::backend_flow::Placed;
use crate::backend_transfer::Transfer;
use crate::pisa::{Mach, Why};
use crate::pisa_hook::Replaced;
use crate::pisa_word::{Cond, Val};
use recant_backend::regs::link;
use recant_backend::rules::flows::flow;
use std::collections::{BTreeMap, BTreeSet};

/// The transfers of a program's call code, by where each starts and ends.
#[derive(Clone, Debug, Default)]
pub(crate) struct Transfers {
    /// By site: into the callee.
    into: BTreeMap<u32, Transfer>,
    /// By the callee's exit and the site: back.
    back: BTreeMap<(u32, u32), Transfer>,
    /// Backward, by `p + 1`: back undone.
    back_end: BTreeMap<u32, Transfer>,
    /// Backward, by `c + 1` and the site: into undone.
    into_end: BTreeMap<(u32, u32), Transfer>,
    /// `main`'s `HALT`.
    halt: Option<u32>,
    /// The link `EXCH`s of the saving entries and exits (run by the
    /// encoding, counted).
    pub(crate) exchs: BTreeSet<u32>,
}

/// The transfers of the placed call code `placed` and `main`'s `HALT` at
/// `halt`.
pub(crate) fn transfers(placed: &BTreeSet<Placed>, halt: u32) -> Result<Transfers, String> {
    let mut t = Transfers {
        halt: Some(halt),
        ..Transfers::default()
    };
    for x in crate::backend_transfer::transfers(placed)? {
        t.into.insert(x.site, x);
        t.back.insert((x.exit, x.site), x);
        t.back_end.insert(x.site + 1, x);
        t.into_end.insert((x.entry + 1, x.site), x);
    }
    for pl in placed {
        let line = match pl.inst.flow.as_str() {
            "entry-save" => 2,
            "exit-save" => 0,
            _ => continue,
        };
        if flow(&pl.inst.flow).is_some()
            && let Some(at) = pl.at.first()
        {
            t.exchs.insert(at + line);
        }
    }
    Ok(t)
}

/// Is `m` where a transfer runs as its lemma says: BR 0, `l` in r31 and
/// r31's flag the live literal?
fn takes(m: &Mach, l: u32) -> bool {
    let lk = link().index();
    m.br == 0 && m.regs[lk] == Val::C(l) && m.park[lk] == crate::machine::live()
}

/// What a hook does at a transfer: run it as its lemma says, or not
/// (its words run: counted when it is one).
pub(crate) enum Taken {
    Ran(Vec<(Cond, Replaced)>),
    Words,
    No,
}

impl Transfers {
    /// Forward, at `m` (its PC the next index).
    pub(crate) fn ran(&self, m: &Mach) -> Taken {
        let site = m.calls.last().copied();
        let (t, l, to) = match site {
            None if self.halt == Some(m.pc) => {
                return match m.br == 0 {
                    true => Taken::Ran(vec![(Cond::K(true), Replaced::Stop(Why::THalt, m.clone()))]),
                    false => Taken::No,
                };
            }
            None => match self.into.get(&m.pc) {
                Some(t) => (t, t.into(), t.entry + 1),
                None => return Taken::No,
            },
            Some(s) => match self.back.get(&(m.pc, s)) {
                Some(t) => (t, t.back(), t.site + 1),
                None => return Taken::No,
            },
        };
        if !takes(m, l) {
            return if m.br == 0 { Taken::Words } else { Taken::No };
        }
        let mut out = m.clone();
        out.pc = to;
        match site {
            None => out.calls.push(t.site),
            Some(_) => _ = out.calls.pop(),
        }
        Taken::Ran(vec![(Cond::K(true), Replaced::Run(out))])
    }

    /// Backward, at `m` whose own PC is `pc` (past the index it undoes
    /// next).
    pub(crate) fn undone(&self, m: &Mach, pc: u32) -> Taken {
        let site = m.calls.last().copied();
        let (t, l, to) = match site {
            None => match self.back_end.get(&pc) {
                Some(t) => (t, t.back(), t.exit),
                None => return Taken::No,
            },
            Some(s) => match self.into_end.get(&(pc, s)) {
                Some(t) => (t, t.into(), t.site),
                None => return Taken::No,
            },
        };
        if !takes(m, l) {
            return if m.br == 0 { Taken::Words } else { Taken::No };
        }
        let mut out = m.clone();
        out.pc = to;
        match site {
            None => out.calls.push(t.site),
            Some(_) => _ = out.calls.pop(),
        }
        Taken::Ran(vec![(Cond::K(true), Replaced::Run(out))])
    }
}
