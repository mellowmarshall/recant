//! The call sites of the structural check (#206): where each call's code
//! ends, which the straight-line check needs, and the lemmas of the call
//! code's straight-line stretches (#396): a call's `ADDI r31`s, near and
//! long (`recant_backend::long`), an exit's `ADDI r31; NEG r31`, a saving
//! entry's and exit's `ADDI r30`, and `main`'s stack start and end.
//!
//! A near call (`call`) is three words. A long call (`call-up`,
//! `call-down`) adds the same two offsets to r31 as the near call's two
//! `ADDI`s, with more of them: its template says so of each of its two
//! stretches ([`recant_backend::rules::flows::LinkAdd`]), and the
//! **lemma** of each placed instance proves it, at its real indices, with
//! its callee's real entry and exit: from any machine at the stretch's
//! start (BR 0, every register and data word a free word), the run
//! reaches the stretch's end with BR 0, r31 plus the offset, and every
//! other register and data word unchanged. So the long call does what the
//! near one does to the link register, both ways (each stretch is
//! straight-line code). The simulation certificates (`backend-sim`,
//! `backend-back-sim`) run each such stretch as its lemma says, with park
//! flags in a memory program where the stretch's register is live (#396);
//! the call code's `SWAPBR`s, link `EXCH`s and `HALT` have their own
//! lemmas ([`crate::backend_transfer`], #418).

use crate::backend_flow::Placed;
use crate::backend_place::words_in;
use crate::cert::{Certificate, Claim, two_checks};
use crate::pisa::{self, Image, Mach, Why};
use crate::pisa_merge::merged;
use crate::pisa_word::{Val, Words as PWords};
use crate::smtlib::{Script, Sort, and, app, eq, not};
use recant_backend::Compiled;
use recant_backend::rules::flows::{Flow, FlowInst, Mark};
use recant_emu::asm_operand::{Labels, eval};
use recant_mir::ir::Dir;
use std::collections::{BTreeMap, HashMap};

/// The call templates: the near call and the two long ones.
pub const CALLS: [&str; 3] = ["call", "call-up", "call-down"];

/// The index of the line of `i`'s piece 0 that defines label role `role`
/// of template `f`, and the piece's length.
fn line_of(f: &Flow, i: &FlowInst, role: &str) -> Result<(u32, u32), String> {
    let name = f
        .labels
        .iter()
        .position(|r| *r == role)
        .map(|k| &i.labels[k])
        .ok_or_else(|| format!("{}: no label role {role}", i.flow))?;
    let lines = i
        .piece_in(f, 0, &|_, _, n| n.to_string())
        .ok_or_else(|| format!("{}: operands", i.flow))?;
    let j = lines
        .iter()
        .position(|(d, _)| d.as_ref() == Some(name))
        .ok_or_else(|| format!("{}: {role} is not defined", i.flow))?;
    Ok((j as u32, lines.len() as u32))
}

/// The labels of `i` (of template `f`) that no line of it defines, each
/// with its index in `labels` (a call's callee entry and exit).
pub fn outside(f: &Flow, i: &FlowInst, labels: &Labels) -> Result<Vec<(String, u32)>, String> {
    let defines = |r: &str| {
        f.pieces
            .iter()
            .flat_map(|p| p.iter())
            .any(|l| l.starts_with(&format!("{{{r}}}:")))
    };
    let names = f.labels.iter().zip(&i.labels).filter(|(r, _)| !defines(r));
    names
        .map(|(_, n)| {
            let at = labels.get(n).copied();
            at.map(|a| (n.clone(), a))
                .ok_or_else(|| format!("no asm label {n}"))
        })
        .collect()
}

/// Where each call's code ends, by the index it starts at: its piece's
/// start (its `site` label less that line's index) and length. The flow
/// check matches the words there ([`crate::backend_flow`]).
pub fn call_ends(p: &Compiled) -> Result<HashMap<u32, u32>, String> {
    let mut out = HashMap::new();
    for fs in p
        .flows
        .iter()
        .filter(|f| CALLS.contains(&f.inst.flow.as_str()))
    {
        let i = &fs.inst;
        let f = recant_backend::rules::flows::flow(&i.flow).ok_or("not in the table")?;
        let (j, len) = line_of(f, i, "site")?;
        let site = i.labels.get(2).and_then(|l| p.program.labels.get(l));
        let start = site
            .and_then(|s| s.checked_sub(j))
            .ok_or_else(|| format!("{}: no site", i.flow))?;
        if out.insert(start, start + len).is_some() {
            return Err(format!("two calls start at {start}"));
        }
    }
    Ok(out)
}

/// One placed stretch of call code ([`stretches`]): from index `from`,
/// BR 0, the run reaches `to` with BR 0 and register `reg` plus `add`
/// (mod 2^32), negated after with `neg`; every other register, flag and
/// data word unchanged.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Stretch {
    /// Where it starts.
    pub from: u32,
    /// Where it ends.
    pub to: u32,
    /// The register it changes.
    pub reg: u32,
    /// What it adds.
    pub add: u32,
    /// Whether it negates the sum.
    pub neg: bool,
}

/// The stretches of `pl` under template `f`, at their real indices (its
/// labels outside it, the callee's entry and exit, at theirs).
pub fn stretches(f: &Flow, pl: &Placed) -> Result<Vec<Stretch>, String> {
    let i = &pl.inst;
    let [at] = pl.at[..] else {
        return Err(format!("{}: not one piece", i.flow));
    };
    let lines = i
        .piece_in(f, 0, &|_, _, n| n.to_string())
        .ok_or_else(|| format!("{}: operands", i.flow))?;
    let mut labels: Labels = pl.outside.iter().cloned().collect();
    for (j, (d, _)) in lines.iter().enumerate() {
        if let Some(d) = d {
            labels.insert(d.clone(), at + j as u32);
        }
    }
    let mut roles: Vec<(&str, &String)> = f.labels.iter().copied().zip(&i.labels).collect();
    roles.sort_by_key(|(r, _)| std::cmp::Reverse(r.len()));
    let mark = |m: Mark| -> Result<u32, String> {
        Ok(match m {
            Mark::Start => at,
            Mark::At(r) => at + line_of(f, i, r)?.0,
            Mark::After(r) => at + line_of(f, i, r)?.0 + 1,
            Mark::End => at + lines.len() as u32,
            Mark::Line(j) => at + j as u32,
        })
    };
    let mut out = Vec::new();
    for l in f.links {
        let mut add = l.add.replace("{k}", &i.k.to_string());
        for (r, n) in &roles {
            add = add.replace(&format!("{{{r}}}"), n);
        }
        let add = eval(&add, &labels).map_err(|e| format!("{}: {e}", i.flow))?;
        let reg = f
            .roles
            .iter()
            .position(|r| *r == l.reg)
            .map(|k| i.regs[k].bits())
            .ok_or_else(|| format!("{}: no role {}", i.flow, l.reg))?;
        out.push(Stretch {
            from: mark(l.from)?,
            to: mark(l.to)?,
            reg,
            add: add as u32,
            neg: l.neg,
        });
    }
    Ok(out)
}

/// The lemma of `pl`'s stretches under template `f` (the table's, or a
/// wrong one: a near miss). `flags`: `None` with every flag live; with a
/// free flag on every register (a program with memory or park flags,
/// #396), `Some(true)` with the stretch's register's live (every flag
/// unchanged too), `Some(false)` with it free as well (a near miss).
pub fn link_lemma(f: &Flow, pl: &Placed, flags: Option<bool>) -> Result<Certificate, String> {
    let i = &pl.inst;
    let name = match flags {
        None => format!("link {} {:?} at {:?}", i.flow, i.labels, pl.at),
        Some(_) => format!("link {} {:?} at {:?} parked", i.flow, i.labels, pl.at),
    };
    let outside: HashMap<&str, u32> = pl.outside.iter().map(|(n, a)| (n.as_str(), *a)).collect();
    let all = words_in(f, pl, &|n| outside.get(n).copied())?;
    let mut s = Script::new();
    s.comment(&format!(
        "recant-smt backend link lemma: {name}\nclaim: from any machine at a stretch's start, BR 0, the code reaches the stretch's end with BR 0, its register plus the offset (negated, for an exit) and every other register and data word unchanged{}\nthe first check-sat must be sat, the second unsat",
        match flags {
            None => "",
            Some(_) => "; with a free park flag on every register and the stretch's register's live, every flag unchanged too",
        }
    ));
    let mut inputs = Vec::new();
    let mut start: Vec<Val> = vec![Val::C(0)];
    for n in 1..32u32 {
        let x = s.declare(&format!("r{n}"), Sort::Bv(32));
        inputs.push(x.clone());
        start.push(Val::T(x));
    }
    let mut mem = BTreeMap::new();
    for a in 0..2u32 {
        let x = s.declare(&format!("word{a}"), Sort::Bv(32));
        inputs.push(x.clone());
        mem.insert(a, x);
    }
    let park = match flags {
        None => crate::pisa_state::live(),
        Some(_) => crate::backend_rules_park::flags(&mut s, &[], &mut inputs),
    };
    let zero = Val::C(0).term();
    let mut claim = Vec::new();
    let mut w = PWords::new(&mut s);
    for st in stretches(f, pl)? {
        let (from, to, r) = (st.from, st.to, st.reg as usize);
        // only the stretch's words: every other word is 0, a HALT
        let mut prog = vec![0; to as usize + 1];
        for (a, wd) in all.iter().filter(|(a, _)| (from..to).contains(a)) {
            prog[*a as usize] = *wd;
        }
        let mut m = Mach::new(from, start.clone());
        m.park.clone_from(&park);
        for (a, x) in &mem {
            m.mem.insert(*a, Val::T(x.clone()));
        }
        let img = Image {
            prog: &prog,
            mem: mem.len(),
            free: &[],
        };
        let live = match flags {
            Some(true) => eq(&park[r], &crate::machine::live()),
            _ => "true".to_string(),
        };
        let stops = pisa::run(&mut w, img, Dir::Forward, vec![(live.clone(), m)])
            .map_err(|e| e.to_string())?;
        let done: Vec<_> = stops
            .iter()
            .filter(|t| t.why == Why::THalt && t.m.pc == to && t.m.br == 0)
            .collect();
        let fin = merged(&mut w, &done);
        let sum = app("bvadd", &[&start[r].term(), &Val::C(st.add).term()]);
        let want = match st.neg {
            true => app("bvneg", &[&sum]),
            false => sum,
        };
        let mut ok = vec![fin.any.clone(), eq(&fin.regs[r], &want)];
        ok.extend(
            (1..32)
                .filter(|n| *n != r)
                .map(|n| eq(&fin.regs[n], &start[n].term())),
        );
        if flags.is_some() {
            ok.extend((0..32).map(|n| eq(&fin.park[n], &park[n])));
        }
        let addrs: Vec<u32> = mem.keys().chain(fin.mem.keys()).copied().collect();
        for a in addrs {
            let got = fin.mem.get(&a).unwrap_or(&zero);
            ok.push(eq(got, mem.get(&a).unwrap_or(&zero)));
        }
        claim.push(match live.as_str() {
            "true" => and(&ok),
            _ => app("=>", &[&live, &and(&ok)]),
        });
    }
    let premises = s.clone();
    s.assert_named("link_fails", &not(&and(&claim)));
    Ok(Certificate {
        lemmas: Vec::new(),
        claim: Claim::BackendFlow,
        name,
        query: two_checks(&premises, &s),
        inputs,
        refine: None,
    })
}
