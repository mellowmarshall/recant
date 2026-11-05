//! The lowering-rule lemmas (#170): each rule of recant-backend's table
//! (`recant_backend::rules::RULES`) is proved once, as a QF_BV identity of
//! its PISA-T words, read with the spec's encoding ([`crate::pisa`]),
//! against its R-MIR meaning ([`crate::rmir_word`]).
//!
//! A lemma is about one **instance** as the programs use it: the rule, its
//! registers and its immediate (an `exch` with the data address it uses as
//! its `k`), deduplicated over the programs and cached, so no fact about
//! renaming registers or moving addresses is taken on trust. Its code is
//! placed at [`BASE`], not 0, so a relative branch inside it (`rotlv`'s
//! `BNZ`/`CBNZ`) is proved where code really sits: away from index 0.
//!
//! **The claim.** From any machine at the code's first word (BR 0, every
//! register and every data word a free word, the temporaries `w`, `m` and
//! `c` 0), the run reaches the code's end (its `HALT`, BR 0) on every path,
//! with `d` (for `swap`, `d` and `a`; for `exch`, `d` and the data word) as
//! the meaning says and every other register, the temporaries included,
//! and every other data word unchanged. The machine has two data words
//! (an `exch`: its address + 1), all free: code that reaches past them stops with `TMem`, so its lemma
//! fails. A template names no register but its roles' ([`words`]).

use crate::backend_flow::Placed;
use crate::cert::{Certificate, Claim, two_checks};
use crate::pisa::{self, Image, Mach, Why};
use crate::pisa_merge::merged;
use crate::pisa_word::{Val, Words as PWords};
use crate::rmir_word::{Words, update};
use crate::smtlib::{Script, Sort, and, app, eq, not, or};
use recant_backend::rules::flows::{Flow, When, flow};
use recant_backend::rules::{Inst, Meaning, Rule, rule};
use recant_emu::asm::assemble;
use recant_mir::ir::{Dir, Value};
use std::collections::{BTreeMap, BTreeSet, HashMap};

/// The program index of a lemma's first word.
pub const BASE: u32 = 64;

/// The program words of instance `i`, assembled from its rule's template;
/// refused when the template names a register other than by a role.
pub fn words(i: &Inst) -> Result<Vec<u32>, String> {
    let r = rule(&i.rule).ok_or_else(|| format!("{}: not a rule of the table", i.rule))?;
    words_of(r, i)
}

/// The program words of instance `i` under rule `r` ([`words`]).
fn words_of(r: &Rule, i: &Inst) -> Result<Vec<u32>, String> {
    let literal =
        |w: &str| w.len() > 1 && w.starts_with('r') && w[1..].bytes().all(|b| b.is_ascii_digit());
    let named = r
        .code
        .iter()
        .flat_map(|c| c.split(|ch: char| !ch.is_ascii_alphanumeric()));
    if named.clone().any(literal) {
        return Err(format!("{}: its template names a register", i.rule));
    }
    let text = i
        .text_of(r)
        .ok_or_else(|| format!("{}: not its rule's operands", i.rule))?;
    let p = assemble(&text).map_err(|e| format!("{}: {e}", i.rule))?;
    Ok(p.machine.prog)
}

/// The lemma of instance `i` (module doc).
pub fn lemma(i: &Inst) -> Result<Certificate, String> {
    let r = rule(&i.rule).ok_or_else(|| format!("{}: not a rule of the table", i.rule))?;
    lemma_with(r, i)
}

/// The lemma of instance `i` under rule `r`: its code and its meaning
/// (the table's rule, or a wrong one: a near miss).
pub fn lemma_with(r: &Rule, i: &Inst) -> Result<Certificate, String> {
    lemma_in(r, i, Dir::Forward)
}

/// The backward lemma of instance `i` (#183): from the machine its
/// meaning leaves at the code's end, for any machine at its first word
/// with the temporaries 0 (as [`lemma`] states it), the backward run
/// reaches the code's first word (BR 0) on every path with that machine
/// again: every register and data word as before.
pub fn back_lemma(i: &Inst) -> Result<Certificate, String> {
    let r = rule(&i.rule).ok_or_else(|| format!("{}: not a rule of the table", i.rule))?;
    back_lemma_with(r, i)
}

/// [`back_lemma`] under rule `r` (the table's, or a wrong one).
pub fn back_lemma_with(r: &Rule, i: &Inst) -> Result<Certificate, String> {
    lemma_in(r, i, Dir::Backward)
}

/// The lemma of `i` under `r`, forward ([`lemma`]) or backward
/// ([`back_lemma`]).
fn lemma_in(r: &Rule, i: &Inst, dir: Dir) -> Result<Certificate, String> {
    let back = dir == Dir::Backward;
    let kind = if back { "rule-back" } else { "rule" };
    let name = format!("{kind} {} {:?} k={}", i.rule, i.regs, i.k);
    let halt = assemble("    HALT\n").map_err(|e| e.to_string())?;
    // the code at BASE, after words that never run (backward, a HALT
    // just before it)
    let mut prog = vec![0; BASE as usize];
    if back {
        prog[BASE as usize - 1] = halt.machine.prog[0];
    }
    prog.extend(words_of(r, i)?);
    let end = prog.len() as u32;
    prog.extend(halt.machine.prog);
    let mut s = Script::new();
    let what = match back {
        false => {
            "from any machine with the temporaries 0, the code reaches its end with the rule's meaning in its target and every other register unchanged"
        }
        true => {
            "from the machine the rule's meaning leaves at the code's end (from any machine with the temporaries 0), the backward run reaches the code's first word with that machine again"
        }
    };
    s.comment(&format!(
        "recant-smt backend rule lemma: {name}\nclaim: {what}\nthe first check-sat must be sat, the second unsat"
    ));
    let temps: Vec<u32> = (0..r.roles.len())
        .filter(|k| r.is_temp(*k))
        .map(|k| i.regs[k].bits())
        .collect();
    let mut inputs = Vec::new();
    let mut start: Vec<Val> = vec![Val::C(0)];
    for n in 1..32u32 {
        if temps.contains(&n) {
            start.push(Val::C(0));
        } else {
            let x = s.declare(&format!("r{n}"), Sort::Bv(32));
            inputs.push(x.clone());
            start.push(Val::T(x));
        }
    }
    let at = |k: usize| i.regs[k].bits() as usize;
    let mut m = Mach::new(BASE, start.clone());
    // the data words: `exch`'s address (its `k`, at least 1), else 2
    let exch = matches!(r.meaning, Meaning::Exch);
    if exch && i.k == 0 {
        return Err(format!("{name}: an exch at data address 0"));
    }
    let mem_words = if exch { i.k + 1 } else { 2 };
    let mut want: Vec<String> = start.iter().map(Val::term).collect();
    // free words at 0, 1 and the exch address; every other word 0
    let mut mem_want: BTreeMap<u32, String> = BTreeMap::new();
    let free: BTreeSet<u32> = [0, 1, i.k.min(mem_words - 1)].into_iter().collect();
    for a in free {
        let x = s.declare(&format!("word{a}"), Sort::Bv(32));
        inputs.push(x.clone());
        m.mem.insert(a, Val::T(x.clone()));
        mem_want.insert(a, x);
    }
    match r.meaning {
        Meaning::Update(op, e) => {
            let mut env = HashMap::new();
            for (k, v) in [(1, 0), (2, 1)] {
                if let Some(reg) = i.regs.get(k) {
                    env.insert(Value(v), start[reg.bits() as usize].term());
                }
            }
            let flags = HashMap::new();
            let w = Words {
                proc: "rule",
                env: &env,
                flags: &flags,
            };
            let e = w.expr(&e(i.k)).map_err(|e| e.to_string())?;
            want[at(0)] = update(op, &start[at(0)].term(), &e);
        }
        Meaning::Negate => want[at(0)] = app("bvneg", &[&start[at(0)].term()]),
        Meaning::Swap => {
            want[at(0)] = start[at(1)].term();
            want[at(1)] = start[at(0)].term();
        }
        Meaning::Exch => {
            m.regs[at(1)] = Val::C(i.k);
            want[at(1)] = Val::C(i.k).term();
            want[at(0)] = mem_want[&i.k].clone();
            mem_want.insert(i.k, start[at(0)].term());
        }
    }
    want[0] = Val::C(0).term();
    if back {
        // run from the meaning's machine, and want the start's again
        let mut post = m.clone();
        post.pc = end;
        for (r, (x, v)) in post.regs.iter_mut().zip(want.iter().zip(&m.regs)).skip(1) {
            if *x != v.term() {
                *r = Val::T(x.clone());
            }
        }
        post.mem = mem_want
            .iter()
            .map(|(a, x)| (*a, Val::T(x.clone())))
            .collect();
        want = m.regs.iter().map(Val::term).collect();
        mem_want = m.mem.iter().map(|(a, v)| (*a, v.term())).collect();
        m = post;
    }
    let mut w = PWords::new(&mut s);
    let img = Image {
        prog: &prog,
        mem: mem_words as usize,
    };
    let stops = pisa::run(&mut w, img, dir, vec![("true".into(), m)]).map_err(|e| e.to_string())?;
    let fin_at = if back { BASE } else { end };
    let done: Vec<_> = stops
        .iter()
        .filter(|t| t.why == Why::THalt && t.m.pc == fin_at && t.m.br == 0)
        .collect();
    let fin = merged(&mut w, &done);
    let mut claim = vec![fin.any.clone()];
    claim.extend((1..32).map(|n| eq(&fin.regs[n], &want[n])));
    // every data word as wanted: the free ones, and 0 elsewhere
    let zero = Val::C(0).term();
    let addrs: BTreeSet<u32> = mem_want.keys().chain(fin.mem.keys()).copied().collect();
    for a in addrs {
        let got = fin.mem.get(&a).unwrap_or(&zero);
        claim.push(eq(got, mem_want.get(&a).unwrap_or(&zero)));
    }
    let premises = s.clone();
    s.assert_named("rule_fails", &not(&and(&claim)));
    Ok(Certificate {
        lemmas: Vec::new(),
        claim: match back {
            false => Claim::BackendRule,
            true => Claim::BackendRuleBack,
        },
        name,
        query: two_checks(&premises, &s),
        inputs,
    })
}

/// The lemma of the placed flow instance `pl` (#176): its words at their
/// real indices ([`crate::backend_flow::words`]), every other word 0 but a
/// `HALT` at each path's end. For each path of its template, from any
/// machine at the path's start (BR 0, every register and the data words
/// free) whose condition register (`c`) is as the path says, the run
/// reaches the path's end (its `HALT`, BR 0) with every register and data
/// word unchanged, or, for a path that ends with a false assertion, stops
/// with `TCome`.
pub fn flow_lemma(pl: &Placed) -> Result<Certificate, String> {
    let f =
        flow(&pl.inst.flow).ok_or_else(|| format!("{}: not a flow of the table", pl.inst.flow))?;
    flow_lemma_with(f, pl)
}

/// The lemma of `pl` with the paths of template `f` (the table's, or a
/// wrong one: a near miss).
pub fn flow_lemma_with(f: &Flow, pl: &Placed) -> Result<Certificate, String> {
    if !f.links.is_empty() {
        return crate::backend_link::link_lemma(f, pl);
    }
    let i = &pl.inst;
    let name = format!("flow {} {:?} at {:?}", i.flow, i.regs, pl.at);
    let words = crate::backend_flow::words(pl, &|_| None)?;
    let ends: Vec<u32> = f
        .paths
        .iter()
        .filter_map(|p| p.to.map(|(q, j)| pl.at[q] + j as u32))
        .collect();
    let top = words
        .iter()
        .map(|(a, _)| *a)
        .chain(ends.iter().copied())
        .max();
    let top = top.ok_or_else(|| format!("{name}: no code"))?;
    let mut prog = vec![0; top as usize + 1];
    for (a, w) in &words {
        prog[*a as usize] = *w;
    }
    let halt = assemble("    HALT\n")
        .map_err(|e| e.to_string())?
        .machine
        .prog[0];
    for e in &ends {
        if words.iter().any(|(a, _)| a == e) {
            return Err(format!("{name}: a path ends inside its code, at {e}"));
        }
        prog[*e as usize] = halt;
    }
    let mut s = Script::new();
    s.comment(&format!(
        "recant-smt backend flow lemma: {name}\nclaim: from any machine at a path's start with the condition register as the path says, the code reaches the path's end with every register and data word unchanged, or stops with TCome\nthe first check-sat must be sat, the second unsat"
    ));
    let c = f
        .roles
        .iter()
        .position(|r| *r == "c")
        .map(|k| i.regs[k].bits() as usize);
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
    let zero = Val::C(0).term();
    let mut claim = Vec::new();
    let mut w = PWords::new(&mut s);
    for p in f.paths {
        let guard = match (p.when, c) {
            (When::Any, _) => "true".to_string(),
            (When::NonZero, Some(c)) => not(&eq(&start[c].term(), &zero)),
            (When::Zero, Some(c)) => eq(&start[c].term(), &zero),
            (_, None) => return Err(format!("{name}: no condition register")),
        };
        let mut m = Mach::new(pl.at[p.from.0] + p.from.1 as u32, start.clone());
        for (a, x) in &mem {
            m.mem.insert(*a, Val::T(x.clone()));
        }
        let img = Image {
            prog: &prog,
            mem: mem.len(),
        };
        let stops = pisa::run(&mut w, img, Dir::Forward, vec![(guard.clone(), m)])
            .map_err(|e| e.to_string())?;
        let ok = match p.to {
            Some((q, j)) => {
                let end = pl.at[q] + j as u32;
                let done: Vec<_> = stops
                    .iter()
                    .filter(|t| t.why == Why::THalt && t.m.pc == end && t.m.br == 0)
                    .collect();
                let fin = merged(&mut w, &done);
                let mut all = vec![fin.any.clone()];
                all.extend((1..32).map(|n| eq(&fin.regs[n], &start[n].term())));
                let addrs: BTreeSet<u32> = mem.keys().chain(fin.mem.keys()).copied().collect();
                for a in addrs {
                    let got = fin.mem.get(&a).unwrap_or(&zero);
                    all.push(eq(got, mem.get(&a).unwrap_or(&zero)));
                }
                and(&all)
            }
            None => {
                let come: Vec<String> = stops
                    .iter()
                    .filter(|t| t.why == Why::TCome)
                    .map(|t| t.guard.clone())
                    .collect();
                or(&come)
            }
        };
        claim.push(app("=>", &[&guard, &ok]));
    }
    let premises = s.clone();
    s.assert_named("flow_fails", &not(&and(&claim)));
    Ok(Certificate {
        lemmas: Vec::new(),
        claim: Claim::BackendFlow,
        name,
        query: two_checks(&premises, &s),
        inputs,
    })
}
