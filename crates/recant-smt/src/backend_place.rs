//! One flow lemma per template and relative shape, not one per placement
//! (#216). The flow check ([`crate::backend_flow`]) relies on the lemma
//! ([`crate::backend_rules::flow_lemma`]) of each placed pair's
//! **canonical** instance ([`canonical`]): the same template, its pieces
//! moved by one shift so that the first starts at [`BASE`] (the offsets
//! between them kept), its labels named by their roles, and its registers
//! renamed as a rule lemma's are ([`crate::backend_rename`]). This module
//! is trusted code, pinned by the `flows` tests and their mutants; it uses
//! no solver.
//!
//! **The argument (stated once).** Let `c` be the canonical instance of a
//! placed pair `p`, `d` the shift (`p`'s piece starts less `c`'s) and `pi`
//! the map from `c`'s registers to `p`'s. [`moved`] checks that `p` is
//! `c` moved: the same template, so the same paths; every piece start
//! moved by `d`, so every path's start and end, and every word (piece
//! `k`'s line `j` is at its start plus `j`, [`crate::backend_flow::words`]);
//! the registers by `pi`; and the program's words at `p`'s indices are
//! `c`'s ([`crate::backend_flow::words`]), word by word with the same instruction,
//! every register field mapped by `pi` and every other field (the branch
//! offsets) equal ([`crate::backend_rename::renamed`]). In the spec
//! (`spec/isa/isa.bend`) the PC is read only to fetch the word there
//! (`fetch`, `pc_ok`) and to move it (`PC ± delta(BR)`, modulo 2^32); no
//! instruction's checks or effect read it, and none changes DIR. A branch
//! sets BR to its offset and a come-from compares BR with its offset
//! (`br_from`, `come_from`), so `TCome` is relative too. So a run from
//! `c`'s path start that reads only `c`'s words is, moved by `d`, the run
//! from `p`'s path start that reads the words at `p`'s indices, step for
//! step, with the same registers (renamed by `pi`, as in
//! [`crate::backend_rename`]), BR and data words, and the same stops. The
//! lemma's image holds a `HALT` (word 0) at every other index and ends
//! after its last word (`TPc` past it), so a proved lemma's run reads only
//! its instance's words before its path's end (or its `TCome`). So `c`'s
//! lemma, proved, is `p`'s.
//!
//! **What stays at its real indices.** A long call's link stretches
//! ([`crate::backend_link`]) name labels outside the instance (the
//! callee's entry and exit), whose words [`crate::backend_flow::words`]
//! gives as absolute indices, and its claim adds their distance to r31. Its
//! shape is the callee's distance, so each is its own; [`canonical`] keeps
//! it as it is, and [`moved`] refuses it moved.

use crate::backend_flow::{Placed, words};
use crate::backend_rename::{in_order, renamed};
use crate::backend_rules::BASE;
use recant_backend::rules::flows::{FlowInst, flow};
use std::collections::{BTreeMap, BTreeSet};

/// The canonical instance of `pl` (module doc), and the map from each of
/// its registers to `pl`'s.
pub fn canonical(pl: &Placed) -> Result<(Placed, BTreeMap<u32, u32>), String> {
    let i = &pl.inst;
    let f = flow(&i.flow).ok_or_else(|| format!("flow `{}` is not in the table", i.flow))?;
    if !f.links.is_empty() || !pl.outside.is_empty() {
        // it reads absolute label indices: it is its own
        let pi = i.regs.iter().map(|r| (r.bits(), r.bits())).chain([(0, 0)]);
        return Ok((pl.clone(), pi.collect()));
    }
    let (regs, pi) = in_order(&i.regs);
    let low = *pl.at.iter().min().ok_or("no pieces")?;
    let c = Placed {
        inst: FlowInst {
            flow: i.flow.clone(),
            regs,
            labels: f.labels.iter().map(|r| r.to_string()).collect(),
            k: i.k,
        },
        at: pl.at.iter().map(|a| a - low + BASE).collect(),
        outside: Vec::new(),
    };
    Ok((c, pi))
}

/// Check that `got`, placed in a program with words `prog`, is `canon`
/// moved by one shift with its registers renamed by `pi` (module doc).
pub fn moved(
    canon: &Placed,
    got: &Placed,
    pi: &BTreeMap<u32, u32>,
    prog: &[u32],
) -> Result<(), String> {
    let (c, g) = (&canon.inst, &got.inst);
    let f = flow(&g.flow).ok_or_else(|| format!("flow `{}` is not in the table", g.flow))?;
    if c.flow != g.flow {
        return Err(format!("`{}`, not the lemma's `{}`", g.flow, c.flow));
    }
    if (!f.links.is_empty() || !got.outside.is_empty()) && canon != got {
        return Err(format!("{}: not at its real indices", g.flow));
    }
    let (Some(c0), Some(g0)) = (canon.at.first(), got.at.first()) else {
        return Err(format!("{}: no pieces", g.flow));
    };
    let d = g0.wrapping_sub(*c0);
    let at: Vec<u32> = canon.at.iter().map(|a| a.wrapping_add(d)).collect();
    if at != got.at {
        return Err(format!("{}: pieces at {:?}, not {at:?}", g.flow, got.at));
    }
    let regs: Option<Vec<u32>> = c.regs.iter().map(|r| pi.get(&r.bits()).copied()).collect();
    if regs != Some(g.regs.iter().map(|r| r.bits()).collect()) {
        return Err(format!(
            "{}: registers {:?} are not renamed",
            g.flow, g.regs
        ));
    }
    let outside = |n: &str| canon.outside.iter().find(|(m, _)| m == n).map(|x| x.1);
    let (mut cw, mut gw) = (Vec::new(), Vec::new());
    for (a, w) in words(canon, &outside)? {
        let at = a.wrapping_add(d) as usize;
        let here = prog
            .get(at)
            .ok_or_else(|| format!("{}: past the program", g.flow))?;
        cw.push(w);
        gw.push(*here);
    }
    renamed(&cw, &gw, pi).map_err(|e| format!("{}: {e}", g.flow))
}

/// The canonical instances of the placed pairs `placed` of a program with
/// words `prog`, each checked ([`moved`]): the lemmas the flow check
/// relies on.
pub fn lemmas(placed: &BTreeSet<Placed>, prog: &[u32]) -> Result<BTreeSet<Placed>, String> {
    let mut out = BTreeSet::new();
    for pl in placed {
        let (c, pi) = canonical(pl)?;
        moved(&c, pl, &pi, prog)?;
        out.insert(c);
    }
    Ok(out)
}
