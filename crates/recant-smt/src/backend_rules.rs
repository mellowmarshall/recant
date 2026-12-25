//! The lowering-rule lemmas (#170): each rule of recant-backend's table
//! (`recant_backend::rules::RULES`) is proved once, as a QF_BV identity of
//! its PISA-T words, read with the spec's encoding ([`crate::pisa`]),
//! against its R-MIR meaning ([`crate::rmir_word`]).
//!
//! A lemma is about one **instance**: the rule, its registers and its
//! immediate (an `exch` with the data address it uses as its `k`). The
//! structural check relies on the lemmas of canonical instances: registers
//! renamed ([`crate::backend_rename`]), and for a general rule a free
//! immediate ([`crate::backend_consts`]: the lemma does not read the
//! instance's `k`; the immediate is a free word `k` with its range as a
//! premise and the template's immediate or shift fields its low bits; for
//! `exch`, its address is base + 1 for a free base). Its code is
//! placed at [`BASE`], not 0, so a relative branch inside it (`rotlv`'s
//! `BNZ`/`CBNZ`) is proved where code really sits: away from index 0.
//!
//! **The claim.** From any machine at the code's first word (BR 0, every
//! register and every data word a free word, the temporaries `w`, `m` and
//! `c` 0), the run reaches the code's end (its `HALT`, BR 0) on every path,
//! with `d` (for `swap`, `d` and `a`; for `exch`, `d` and the data word) as
//! the meaning says and every other register, the temporaries included,
//! and every other data word unchanged. The machine has two data words,
//! both free: code that reaches past them stops with `TMem`, so its lemma
//! fails. An `exch`'s machine has word 0 free and, above a free base, its
//! address word and the next free ([`crate::backend_consts`]). A template
//! names no register but its roles' ([`words`]).

use crate::backend_consts::{self as consts, holes, range};
use crate::backend_flow::Placed;
use crate::cert::{Certificate, Claim, two_checks};
use crate::pisa::{self, Image, Mach, Why};
use crate::pisa_merge::merged;
use crate::pisa_stack::Stack;
use crate::pisa_word::{Val, Words as PWords};
use crate::rmir_word::{Words, update};
use crate::smtlib::{Script, Sort, and, app, eq, not};
use recant_backend::rules::flows::{Flow, When, flow};
use recant_backend::rules::{Inst, Meaning, Rule, rule};
use recant_emu::asm::assemble;
use recant_mir::ir::{Dir, Expr, Value};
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
pub(crate) fn words_of(r: &Rule, i: &Inst) -> Result<Vec<u32>, String> {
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
    Ok(p.machine.prog.to_vec())
}

/// The lemma of instance `i` (module doc).
pub fn lemma(i: &Inst) -> Result<Certificate, String> {
    let r = rule(&i.rule).ok_or_else(|| format!("{}: not a rule of the table", i.rule))?;
    lemma_with(r, i)
}

/// The lemma of instance `i` under rule `r`: its code and its meaning
/// (the table's rule, or a wrong one: a near miss).
pub fn lemma_with(r: &Rule, i: &Inst) -> Result<Certificate, String> {
    build(r, i, Kind::Words)
}

/// The lemma of instance `i` with park flags ([`crate::backend_rules_park`]),
/// for a module with memory or park flags.
pub fn parked_lemma(i: &Inst) -> Result<Certificate, String> {
    let r = rule(&i.rule).ok_or_else(|| format!("{}: not a rule of the table", i.rule))?;
    parked_lemma_with(r, i)
}

/// [`parked_lemma`] under rule `r` (the table's, or a wrong one: a near
/// miss).
pub fn parked_lemma_with(r: &Rule, i: &Inst) -> Result<Certificate, String> {
    build(r, i, Kind::Parked)
}

/// The backward stop lemma of instance `i` (#433,
/// [`crate::backend_rules_park::back_claims`]): from its end, every
/// register a free word with a free flag but the temporaries (0 and
/// live), when a register its backward check line names is parked, the
/// backward run stops with `TPark` there, the machine as at the end but
/// the temporaries. `None` for code with no such line.
pub fn parked_back_lemma(i: &Inst) -> Result<Option<Certificate>, String> {
    let r = rule(&i.rule).ok_or_else(|| format!("{}: not a rule of the table", i.rule))?;
    parked_back_lemma_with(r, i)
}

/// [`parked_back_lemma`] under rule `r` (the table's, or a wrong one: a
/// near miss).
pub fn parked_back_lemma_with(r: &Rule, i: &Inst) -> Result<Option<Certificate>, String> {
    let temps: Vec<u32> = (0..r.roles.len())
        .filter(|k| r.is_temp(*k))
        .map(|k| i.regs[k].bits())
        .collect();
    let ls = crate::backend_rules_park::lines(&words_of(r, i)?)?;
    match crate::backend_rules_park::back_line(&ls, &temps) {
        Some(_) => build(r, i, Kind::Back).map(Some),
        None => Ok(None),
    }
}

/// Which lemma of a word instance: its words', with park flags, or its
/// backward stop lemma.
#[derive(Clone, Copy, PartialEq)]
enum Kind {
    Words,
    Parked,
    Back,
}

/// The lemma of `i` under `r` of kind `kind`.
fn build(r: &Rule, i: &Inst, kind: Kind) -> Result<Certificate, String> {
    let parked = kind != Kind::Words;
    if r.meaning.is_memory() {
        return Err(format!(
            "rule {}: a memory or flag rule (its lemma: crate::backend_rules_mem)",
            r.name
        ));
    }
    // a general rule's immediate, and `exch`'s address, is free
    // (crate::backend_consts)
    let holes = holes(r, i)?;
    let exch = matches!(r.meaning, Meaning::Exch);
    let name = match holes.is_some() || exch {
        true => format!("rule {} {:?} k free", i.rule, i.regs),
        false => format!("rule {} {:?} k={}", i.rule, i.regs, i.k),
    };
    let name = match kind {
        Kind::Words => name,
        Kind::Parked => format!("{name} parked"),
        Kind::Back => format!("{name} parked back"),
    };
    let i = &Inst {
        k: if holes.is_some() || exch { 0 } else { i.k },
        ..i.clone()
    };
    let halt = assemble("    HALT\n").map_err(|e| e.to_string())?;
    // the code at BASE, after words that never run
    let mut prog = vec![0; BASE as usize];
    prog.extend(words_of(r, i)?);
    let end = prog.len() as u32;
    prog.extend(&halt.machine.prog);
    // backward, a `HALT` before the code's start too
    if kind == Kind::Back {
        prog[BASE as usize - 1] = halt.machine.prog[0];
    }
    let mut s = Script::new();
    let what = match kind {
        Kind::Words => {
            "from any machine with the temporaries 0, the code reaches its end with the rule's meaning in its target and every other register unchanged"
        }
        Kind::Back => {
            "backward from the code's end, from any machine with the temporaries 0 and live and every other flag free: when a register that its last line naming a register other than the temporaries names is parked, the run stops with TPark at that line, with the machine unchanged but the temporaries"
        }
        Kind::Parked => {
            "from any machine with the temporaries 0 and live and every other flag free: with no register the code names parked, the code reaches its end with the rule's meaning in its target and every other register and flag unchanged; else it stops with TPark at the first line of its straight-line prefix that names a parked register, with the machine unchanged but the temporaries"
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
    // a general rule's `k`: a free word in its range, read as `Value(2)`
    let mut fields = Vec::new();
    let mut env = HashMap::new();
    let k = match &holes {
        Some(hs) => {
            let k = s.declare("k", Sort::Bv(32));
            inputs.push(k.clone());
            for h in hs {
                s.assert(&range(&k, h, r.signed()));
                fields.push(consts::free(BASE, h, &k));
            }
            env.insert(Value(2), k);
            Expr::Val(Value(2))
        }
        None => Expr::Lit(i.k),
    };
    let mut m = Mach::new(if kind == Kind::Back { end } else { BASE }, start.clone());
    if parked {
        m.park = crate::backend_rules_park::flags(&mut s, &temps, &mut inputs);
    }
    let mut want: Vec<String> = start.iter().map(Val::term).collect();
    // free data words at 0 and 1, every other word 0; for `exch`, word 0
    // and, above a free base, its address word and the next
    let mut mem_want: BTreeMap<u32, String> = BTreeMap::new();
    for a in 0..if exch { 1 } else { 2 } {
        let x = s.declare(&format!("word{a}"), Sort::Bv(32));
        inputs.push(x.clone());
        m.mem.insert(a, Val::T(x.clone()));
        mem_want.insert(a, x);
    }
    let mut above_want: BTreeMap<u32, String> = BTreeMap::new();
    let mem_words = match exch {
        true => {
            let base = s.declare("base", Sort::Bv(32));
            inputs.push(base.clone());
            s.assert(&consts::exch_range(&base));
            let mut words = BTreeMap::new();
            for k in [1, 2] {
                let x = s.declare(&format!("above{k}"), Sort::Bv(32));
                inputs.push(x.clone());
                words.insert(k, Val::T(x.clone()));
                above_want.insert(k, x);
            }
            m.stack = Some(Stack {
                reg: i.regs[1].bits(),
                base,
                frame: 0,
                words,
            });
            consts::EXCH_MEM
        }
        false => 2,
    };
    match r.meaning {
        Meaning::Update(..) | Meaning::Shift(_) => {
            let (op, e) = r.meaning.update(k).ok_or("no update")?;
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
            let e = w.expr(&e).map_err(|e| e.to_string())?;
            want[at(0)] = update(op, &start[at(0)].term(), &e);
        }
        Meaning::Negate => want[at(0)] = app("bvneg", &[&start[at(0)].term()]),
        Meaning::Swap => {
            want[at(0)] = start[at(1)].term();
            want[at(1)] = start[at(0)].term();
        }
        Meaning::Cswap => {
            let nz = not(&eq(&start[at(2)].term(), &Val::C(0).term()));
            want[at(0)] = crate::smtlib::ite(&nz, &start[at(1)].term(), &start[at(0)].term());
            want[at(1)] = crate::smtlib::ite(&nz, &start[at(0)].term(), &start[at(1)].term());
        }
        Meaning::Mxor | Meaning::Guarded(_) | Meaning::GuardedPow2(_) | Meaning::Flag(_) => {
            return Err(format!("rule {}: a memory or flag rule", r.name));
        }
        Meaning::AssertZero => {
            return Err("word-rule proof does not model arithmetic assertions".into());
        }
        Meaning::Exch => {
            // the address register: offset 1 above the base
            m.regs[at(1)] = Val::C(1);
            want[at(1)] = Val::C(1).term();
            want[at(0)] = above_want[&1].clone();
            above_want.insert(1, start[at(0)].term());
        }
    }
    want[0] = Val::C(0).term();
    let mut w = PWords::new(&mut s);
    let img = Image {
        prog: &prog,
        mem: mem_words as usize,
        free: &fields,
    };
    let m0 = parked.then(|| m.clone());
    let dir = match kind {
        Kind::Back => Dir::Backward,
        _ => Dir::Forward,
    };
    let stops = pisa::run(&mut w, img, dir, vec![("true".into(), m)]).map_err(|e| e.to_string())?;
    let done: Vec<_> = stops
        .iter()
        .filter(|t| t.why == Why::THalt && t.m.pc == end && t.m.br == 0)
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
    // and every word above `exch`'s base, by offset
    let offs: BTreeSet<u32> = above_want.keys().chain(fin.stack.keys()).copied().collect();
    for k in offs {
        let got = fin.stack.get(&k).unwrap_or(&zero);
        claim.push(eq(got, above_want.get(&k).unwrap_or(&zero)));
    }
    if kind == Kind::Back {
        let start = &m0.ok_or("no start")?;
        let code = &prog[BASE as usize..end as usize];
        claim = crate::backend_rules_park::back_claims(code, BASE, (start, &temps), &stops)?;
    } else if parked {
        let start = &m0.ok_or("no start")?;
        claim = crate::backend_rules_park::claims(
            &prog[BASE as usize..end as usize],
            BASE,
            (start, &temps),
            (claim, &fin),
            &stops,
        )?;
    }
    let premises = s.clone();
    s.assert_named("rule_fails", &not(&and(&claim)));
    Ok(Certificate {
        lemmas: Vec::new(),
        claim: Claim::BackendRule,
        name,
        query: two_checks(&premises, &s),
        inputs,
        refine: None,
    })
}

/// The lemma of the placed flow instance `pl` (#176): its words at their
/// real indices ([`crate::backend_place::words`]), every other word 0 but a
/// `HALT` at each path's end. For each path of its template, from any
/// machine at the path's start (BR 0, every register and the data words
/// free) whose condition register (`c`) is as the path says, the run
/// reaches the path's end (its `HALT`, BR 0), or, for a path that ends
/// with a false assertion, stops with `TCome` at the come-from the
/// template states, with the BR it states (#233); in both, with every
/// register and data word unchanged.
pub fn flow_lemma(pl: &Placed) -> Result<Certificate, String> {
    let f =
        flow(&pl.inst.flow).ok_or_else(|| format!("{}: not a flow of the table", pl.inst.flow))?;
    flow_lemma_with(f, pl)
}

/// The lemma of `pl` with the paths and the code of template `f` (the
/// table's, or a wrong one: a near miss); a call template's link lemma
/// too ([`crate::backend_link::link_lemma`]).
pub fn flow_lemma_with(f: &Flow, pl: &Placed) -> Result<Certificate, String> {
    flow_lemma_in(f, pl, Flags::Live)
}

/// The lemma of the placed flow instance `pl` with park flags (#386), in
/// a program with memory or park flags: [`flow_lemma`]'s claim from a
/// machine with a free flag on every register, the condition register's
/// live, and every flag unchanged at the path's end or stop too. A
/// template's words name no register but `c`, so no other flag can stop
/// its run ([`crate::sim_jumps`] takes a path only where `c`'s flag is
/// live). A call template's link stretches have their own lemma, with
/// park flags in a memory program ([`crate::backend_link::link_lemma`]).
pub fn parked_flow_lemma(pl: &Placed) -> Result<Certificate, String> {
    let f =
        flow(&pl.inst.flow).ok_or_else(|| format!("{}: not a flow of the table", pl.inst.flow))?;
    parked_flow_lemma_with(f, pl, true)
}

/// [`parked_flow_lemma`] with the paths and code of template `f` (the
/// table's, or a wrong one: a near miss); with `live` false, the claim
/// leaves out that the condition register is live (a near miss too).
pub fn parked_flow_lemma_with(f: &Flow, pl: &Placed, live: bool) -> Result<Certificate, String> {
    let flags = match live {
        true => Flags::Free,
        false => Flags::FreeAny,
    };
    flow_lemma_in(f, pl, flags)
}

/// The flags of a flow lemma's start machine.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Flags {
    /// Every flag live: [`flow_lemma`].
    Live,
    /// A free flag on every register, `c`'s live: [`parked_flow_lemma`].
    Free,
    /// A free flag on every register, `c`'s free too (a near miss).
    FreeAny,
}

/// The lemma of `pl` under template `f`, its start's flags `flags`. The
/// program's data memory (`Mach::data`, `None` here) is not in the claim:
/// no template word accesses memory, and an access at a register's free
/// word would be refused (`PisaError::Unsupported`), so the lemma would
/// fail to build, not prove.
fn flow_lemma_in(f: &Flow, pl: &Placed, flags: Flags) -> Result<Certificate, String> {
    // a threaded pair reads `d` too: its own lemma, every flag free (#791)
    if crate::backend_flow_pair::is_pair(f) {
        let runs = crate::backend_flow_pair::runs(pl)?;
        return crate::backend_flow_pair_lemma::lemma_with(f, pl, &runs);
    }
    if !f.links.is_empty() {
        let parked = match flags {
            Flags::Live => None,
            Flags::Free => Some(true),
            Flags::FreeAny => Some(false),
        };
        return crate::backend_link::link_lemma(f, pl, parked);
    }
    let i = &pl.inst;
    let name = match flags {
        Flags::Live => format!("flow {} {:?} at {:?}", i.flow, i.regs, pl.at),
        _ => format!("flow {} {:?} at {:?} parked", i.flow, i.regs, pl.at),
    };
    let words = crate::backend_place::words_in(f, pl, &|_| None)?;
    let reach = |p: &recant_backend::rules::flows::Path| crate::backend_place::reach(pl, p.to);
    let ends: Vec<u32> = f
        .paths
        .iter()
        .map(reach)
        .filter(|r| !r.come)
        .map(|r| r.pc)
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
        "recant-smt backend flow lemma: {name}\nclaim: from any machine at a path's start with the condition register as the path says, the code reaches the path's end, or stops with TCome at the stated come-from with the stated BR, with every register and data word unchanged{}\nthe first check-sat must be sat, the second unsat",
        match flags {
            Flags::Live => "",
            _ => "; with a free park flag on every register and the condition register's live, every flag unchanged too",
        }
    ));
    let c = f
        .roles
        .iter()
        .position(|r| *r == "c")
        .map(|k| i.regs[k].bits() as usize);
    // with park flags: the words name no register but `c`, so `c`'s flag
    // is the only one a step checks
    if flags != Flags::Live {
        let code: Vec<u32> = words.iter().map(|(_, w)| *w).collect();
        for l in crate::backend_rules_park::lines(&code)? {
            if l.regs.iter().any(|r| *r != 0 && Some(*r as usize) != c) {
                return Err(format!("{name}: a word names a register but c"));
            }
        }
    }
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
        Flags::Live => crate::pisa_state::live(),
        _ => crate::backend_rules_park::flags(&mut s, &[], &mut inputs),
    };
    let live = match (flags, c) {
        (Flags::Free, Some(c)) => eq(&park[c], &crate::machine::live()),
        _ => "true".to_string(),
    };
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
        let guard = match live.as_str() {
            "true" => guard,
            _ => and(&[guard, live.clone()]),
        };
        let mut m = Mach::new(pl.at[p.from.0] + p.from.1 as u32, start.clone());
        m.park.clone_from(&park);
        for (a, x) in &mem {
            m.mem.insert(*a, Val::T(x.clone()));
        }
        let img = Image {
            prog: &prog,
            mem: mem.len(),
            free: &[],
        };
        let stops = pisa::run(&mut w, img, Dir::Forward, vec![(guard.clone(), m)])
            .map_err(|e| e.to_string())?;
        // the path's end: a landing (its `HALT`) or a `TCome` stop at the
        // come-from, before that step, with the PC and BR stated
        let r = reach(p);
        if r.come {
            let word = words.iter().find(|(a, _)| *a == r.pc).map(|(_, w)| *w);
            let instr = word.and_then(|w| crate::pisa_decode::decode(w).ok());
            // a come-from: the two instructions whose step asserts BR
            if !instr.is_some_and(|d| matches!(d.name, "ICbnz" | "ICbra")) {
                return Err(format!("{name}: a stop at {}, not a come-from", r.pc));
            }
        }
        let why = if r.come { Why::TCome } else { Why::THalt };
        let done: Vec<_> = stops
            .iter()
            .filter(|t| t.why == why && t.m.pc == r.pc && t.m.br == r.br)
            .collect();
        let fin = merged(&mut w, &done);
        let mut all = vec![fin.any.clone()];
        all.extend((1..32).map(|n| eq(&fin.regs[n], &start[n].term())));
        if flags != Flags::Live {
            all.extend((0..32).map(|n| eq(&fin.park[n], &park[n])));
        }
        let addrs: BTreeSet<u32> = mem.keys().chain(fin.mem.keys()).copied().collect();
        for a in addrs {
            let got = fin.mem.get(&a).unwrap_or(&zero);
            all.push(eq(got, mem.get(&a).unwrap_or(&zero)));
        }
        let ok = and(&all);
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
        refine: None,
    })
}
