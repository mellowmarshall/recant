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

use crate::cert::{Certificate, Claim, two_checks};
use crate::pisa::{self, Image, Mach, Why};
use crate::pisa_merge::merged;
use crate::pisa_word::{Val, Words as PWords};
use crate::rmir_word::{Words, update};
use crate::smtlib::{Script, Sort, and, app, eq, not};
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
    let name = format!("rule {} {:?} k={}", i.rule, i.regs, i.k);
    // the code at BASE, after words that never run
    let mut prog = vec![0; BASE as usize];
    prog.extend(words_of(r, i)?);
    let end = prog.len() as u32;
    let halt = assemble("    HALT\n").map_err(|e| e.to_string())?;
    prog.extend(halt.machine.prog);
    let mut s = Script::new();
    s.comment(&format!(
        "recant-smt backend rule lemma: {name}\nclaim: from any machine with the temporaries 0, the code reaches its end with the rule's meaning in its target and every other register unchanged\nthe first check-sat must be sat, the second unsat"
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
    let mut w = PWords::new(&mut s);
    let img = Image {
        prog: &prog,
        mem: mem_words as usize,
    };
    let stops = pisa::run(&mut w, img, Dir::Forward, vec![("true".into(), m)])
        .map_err(|e| e.to_string())?;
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
    let premises = s.clone();
    s.assert_named("rule_fails", &not(&and(&claim)));
    Ok(Certificate {
        lemmas: Vec::new(),
        claim: Claim::BackendRule,
        name,
        query: two_checks(&premises, &s),
        inputs,
    })
}
