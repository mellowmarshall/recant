//! The call code's transfers as lemmas (#418): a call's `SWAPBR`s into
//! its callee and back, and `main`'s `HALT`, each proved at its real
//! indices on the program's own words, which the simulation certificates
//! use in place of the encoding ([`crate::sim_transfer`]).
//!
//! A call (`call`, `call-up`, `call-down`) at site `p` of a callee with
//! entry `c` and exit `e` (R-CALL: `p: SWAPBR r31`, `c: SWAPBR r31`, and
//! the callee's return `e: SWAPBR r31`) has two transfers:
//! - **into the callee**: from any machine at `p` with BR 0 and `c - p` in
//!   r31, the run reaches `c + 1` with BR 0 and every register, flag and
//!   data word unchanged (r31 too: the entry's `SWAPBR` gives it back);
//! - **back**: from any machine at `e` with BR 0 and `p - e` in r31 (the
//!   link `(c - e) - L` for `L = c - p`, as the callee's exit leaves it),
//!   the run reaches `p + 1` the same way.
//!
//! In a program with memory or park flags, the start has a free flag on
//! every register and r31's live (a `SWAPBR` of a parked r31 stops with
//! `TPark`), and every flag is unchanged. **`HALT`**: from any machine at
//! `main`'s `HALT`, BR 0, the run stops there with `THalt` and the machine
//! unchanged.

use crate::backend_flow::Placed;
use crate::backend_link::CALLS;
use crate::cert::{Certificate, Claim, two_checks};
use crate::pisa::{self, Image, Mach, Why};
use crate::pisa_merge::merged;
use crate::pisa_word::{Val, Words};
use crate::smtlib::{Script, Sort, and, app, eq, not};
use recant_backend::regs::link;
use recant_backend::rules::flows::flow;
use recant_mir::ir::Dir;
use std::collections::BTreeSet;

/// One placed call's transfers: its site `p`, its callee's entry `c` and
/// exit `e` (each a `SWAPBR` of the link register).
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub struct Transfer {
    /// The site's `SWAPBR`.
    pub site: u32,
    /// The callee's entry `SWAPBR`.
    pub entry: u32,
    /// The callee's return `SWAPBR`.
    pub exit: u32,
}

impl Transfer {
    /// The link at the site, `c - p`.
    pub fn into(&self) -> u32 {
        self.entry.wrapping_sub(self.site)
    }

    /// The link at the callee's exit, `p - e`.
    pub fn back(&self) -> u32 {
        self.site.wrapping_sub(self.exit)
    }
}

/// The transfers of every placed call of `placed`.
pub fn transfers(placed: &BTreeSet<Placed>) -> Result<Vec<Transfer>, String> {
    let mut out = Vec::new();
    for pl in placed
        .iter()
        .filter(|pl| CALLS.contains(&pl.inst.flow.as_str()))
    {
        let i = &pl.inst;
        let f = flow(&i.flow).ok_or("not in the table")?;
        let role = |r: &str| {
            let k = f.labels.iter().position(|x| *x == r)?;
            let name = &i.labels[k];
            pl.outside.iter().find(|(n, _)| n == name).map(|(_, a)| *a)
        };
        let st = crate::backend_link::stretches(f, pl)?;
        // the site is where the first stretch ends (`Mark::At("site")`)
        let site = st.first().map(|s| s.to).ok_or("a call without stretches")?;
        let (Some(entry), Some(exit)) = (role("entry"), role("exit")) else {
            return Err(format!("{}: no entry or exit", i.flow));
        };
        out.push(Transfer { site, entry, exit });
    }
    Ok(out)
}

/// The lemma of `t` on the program's words `prog` (`flags`: `None` with
/// every flag live; `Some(live)` with a free flag on every register, r31's
/// live when `live`, a near miss otherwise).
pub fn lemma(prog: &[u32], t: &Transfer, flags: Option<bool>) -> Result<Certificate, String> {
    let name = match flags {
        None => format!("transfer {} -> {} -> {}", t.site, t.entry, t.exit),
        Some(_) => format!("transfer {} -> {} -> {} parked", t.site, t.entry, t.exit),
    };
    let legs = [
        (t.site, t.entry, t.into(), t.entry + 1),
        (t.exit, t.site, t.back(), t.site + 1),
    ];
    let words = |a: u32, b: u32| [(a, word(prog, a)), (b, word(prog, b))];
    let legs = legs.map(|(from, via, lk, to)| (from, words(from, via), lk, to));
    lemma_of(&name, &legs, flags)
}

/// The word at `a` of `prog` (past it, 0: a `HALT`).
fn word(prog: &[u32], a: u32) -> u32 {
    prog.get(a as usize).copied().unwrap_or(0)
}

/// A transfer's leg: its start, its two words (index and word), the link
/// in r31, and its end.
type Leg = (u32, [(u32, u32); 2], u32, u32);

/// The lemma named `name`: for each leg `(from, words, link, to)`, from any
/// machine at `from` with BR 0 and `link` in r31, the run of `words` (every
/// other word 0, a `HALT`) reaches `to` with BR 0 and the machine
/// unchanged.
fn lemma_of(name: &str, legs: &[Leg], flags: Option<bool>) -> Result<Certificate, String> {
    let mut s = Script::new();
    s.comment(&format!(
        "recant-smt backend transfer lemma: {name}\nclaim: from any machine at a call's site (or its callee's exit) with BR 0 and the link to the callee's entry (or back to the site) in r31, the code reaches the callee's begin (or the instruction after the site) with BR 0 and every register and data word unchanged{}\nthe first check-sat must be sat, the second unsat",
        match flags {
            None => "",
            Some(_) => "; with a free park flag on every register and r31's live, every flag unchanged too",
        }
    ));
    let mut inputs = Vec::new();
    let lk = link().index();
    let mut start: Vec<Val> = vec![Val::C(0)];
    for n in 1..32u32 {
        let x = s.declare(&format!("r{n}"), Sort::Bv(32));
        inputs.push(x.clone());
        start.push(Val::T(x));
    }
    let word = s.declare("word0", Sort::Bv(32));
    inputs.push(word.clone());
    let park = match flags {
        None => crate::pisa_state::live(),
        Some(_) => crate::backend_rules_park::flags(&mut s, &[], &mut inputs),
    };
    let live = match flags {
        Some(true) => eq(&park[lk], &crate::machine::live()),
        _ => "true".to_string(),
    };
    let mut claim = Vec::new();
    let mut w = Words::new(&mut s);
    for (from, words, l, to) in legs {
        let top = words
            .iter()
            .map(|(a, _)| *a)
            .chain([*to])
            .max()
            .unwrap_or(0);
        let mut prog = vec![0; top as usize + 1];
        for (a, wd) in words {
            prog[*a as usize] = *wd;
        }
        let mut m = Mach::new(*from, start.clone());
        m.regs[lk] = Val::C(*l);
        m.park.clone_from(&park);
        m.mem.insert(0, Val::T(word.clone()));
        let img = Image {
            prog: &prog,
            mem: 1,
            free: &[],
        };
        let stops = pisa::run(&mut w, img, Dir::Forward, vec![(live.clone(), m.clone())])
            .map_err(|e| e.to_string())?;
        let done: Vec<_> = stops
            .iter()
            .filter(|t| t.why == Why::THalt && t.m.pc == *to && t.m.br == 0)
            .collect();
        claim.push(unchanged(&mut w, &done, &m, (&live, flags.is_some())));
    }
    let premises = s.clone();
    s.assert_named("transfer_fails", &not(&and(&claim)));
    Ok(Certificate {
        lemmas: Vec::new(),
        claim: Claim::BackendFlow,
        name: name.to_string(),
        query: two_checks(&premises, &s),
        inputs,
        refine: None,
    })
}

/// A `Bool`: under `live`, the paths `done` are taken and hold `m`'s
/// registers, data word and (with `flags`) flags.
fn unchanged(w: &mut Words, done: &[&pisa::Stop], m: &Mach, (live, flags): (&str, bool)) -> String {
    let fin = merged(w, done);
    let mut ok = vec![fin.any.clone()];
    ok.extend((1..32).map(|n| eq(&fin.regs[n], &m.regs[n].term())));
    if flags {
        ok.extend((0..32).map(|n| eq(&fin.park[n], &m.park[n])));
    }
    let zero = Val::C(0).term();
    ok.push(eq(fin.mem.get(&0).unwrap_or(&zero), &m.word(0).term()));
    match live {
        "true" => and(&ok),
        _ => app("=>", &[live, &and(&ok)]),
    }
}

/// The lemma of `main`'s `HALT` at `at` of `prog`: from any machine there
/// with BR 0 (with `flags`, a free flag on every register), the run stops
/// at `at` with `THalt`, BR 0 and the machine unchanged.
pub fn halt_lemma(prog: &[u32], at: u32, flags: bool) -> Result<Certificate, String> {
    let name = match flags {
        false => format!("halt at {at}"),
        true => format!("halt at {at} parked"),
    };
    let mut s = Script::new();
    s.comment(&format!(
        "recant-smt backend halt lemma: {name}\nclaim: from any machine at main's HALT with BR 0, the run stops there with THalt, BR 0 and the machine unchanged\nthe first check-sat must be sat, the second unsat"
    ));
    let mut inputs = Vec::new();
    let mut start: Vec<Val> = vec![Val::C(0)];
    for n in 1..32u32 {
        let x = s.declare(&format!("r{n}"), Sort::Bv(32));
        inputs.push(x.clone());
        start.push(Val::T(x));
    }
    let word = s.declare("word0", Sort::Bv(32));
    inputs.push(word.clone());
    let mut m = Mach::new(at, start);
    if flags {
        m.park = crate::backend_rules_park::flags(&mut s, &[], &mut inputs);
    }
    m.mem.insert(0, Val::T(word));
    // only the word at `at` (a word that runs on halts past it: refuted)
    let mut prog_at = vec![0; at as usize + 2];
    prog_at[at as usize] = self::word(prog, at);
    let img = Image {
        prog: &prog_at,
        mem: 1,
        free: &[],
    };
    let mut w = Words::new(&mut s);
    let stops = pisa::run(
        &mut w,
        img,
        Dir::Forward,
        vec![("true".to_string(), m.clone())],
    )
    .map_err(|e| e.to_string())?;
    let done: Vec<_> = stops
        .iter()
        .filter(|t| t.why == Why::THalt && t.m.pc == at && t.m.br == 0)
        .collect();
    let claim = unchanged(&mut w, &done, &m, ("true", flags));
    let premises = s.clone();
    s.assert_named("halt_fails", &not(&claim));
    Ok(Certificate {
        lemmas: Vec::new(),
        claim: Claim::BackendFlow,
        name,
        query: two_checks(&premises, &s),
        inputs,
        refine: None,
    })
}

/// The lemma of a saving entry's or exit's link `EXCH r31, [r30]` at `at`
/// of `prog` (`mem` words of data memory, the frame's last word `frame`):
/// from any machine there with BR 0, a free stack base above the frame
/// and in the memory, `LINK_WORDS` in r30 (its offset above the base) and
/// a free stack word there, (`flags`: `Some(live)`, a free flag on every
/// register, r30's and r31's live when `live`), the run reaches `at + 1`
/// with BR 0, r31 and the stack word exchanged and every other register,
/// flag and data word unchanged, where that word is in the memory; else
/// it stops there with `TMem` and the machine unchanged.
pub fn exch_lemma(
    prog: &[u32],
    at: u32,
    (mem, frame): (usize, u32),
    flags: Option<bool>,
) -> Result<Certificate, String> {
    use crate::smtlib::lit;
    use recant_backend::regs::{LINK_WORDS, stack};
    let name = match flags {
        None => format!("link exch at {at}"),
        Some(_) => format!("link exch at {at} parked"),
    };
    let mut s = Script::new();
    s.comment(&format!(
        "recant-smt backend link exch lemma: {name}\nclaim: from any machine at a saving entry's or exit's link EXCH with BR 0, a free stack base and LINK_WORDS in r30, the run reaches the next index with BR 0, r31 and the stack word exchanged and every other register and data word unchanged where the word is in the memory, and stops with TMem with the machine unchanged where it is not{}\nthe first check-sat must be sat, the second unsat",
        match flags {
            None => "",
            Some(_) => "; with a free park flag on every register and r30's and r31's live, every flag unchanged too",
        }
    ));
    let mut inputs = Vec::new();
    let (lk, sp) = (link().index(), stack().index());
    let mut start: Vec<Val> = vec![Val::C(0)];
    for n in 1..32u32 {
        let x = s.declare(&format!("r{n}"), Sort::Bv(32));
        inputs.push(x.clone());
        start.push(Val::T(x));
    }
    start[sp] = Val::C(LINK_WORDS);
    let base = s.declare("base", Sort::Bv(32));
    let above = s.declare("above", Sort::Bv(32));
    inputs.extend([base.clone(), above.clone()]);
    s.assert(&app("bvule", &[&lit(32, u64::from(frame)), &base]));
    s.assert(&app("bvult", &[&base, &lit(32, mem as u64)]));
    let mut m = Mach::new(at, start.clone());
    if let Some(live) = flags {
        m.park = crate::backend_rules_park::flags(&mut s, &[], &mut inputs);
        if live {
            for r in [lk, sp] {
                s.assert(&eq(&m.park[r], &crate::machine::live()));
            }
        }
    }
    m.stack = Some(crate::pisa_stack::Stack {
        reg: stack().bits(),
        base: base.clone(),
        frame,
        words: [(LINK_WORDS, Val::T(above.clone()))].into_iter().collect(),
    });
    let mut prog_at = vec![0; at as usize + 2];
    prog_at[at as usize] = word(prog, at);
    let img = Image {
        prog: &prog_at,
        mem,
        free: &[],
    };
    let mut w = Words::new(&mut s);
    let stops = pisa::run(
        &mut w,
        img,
        Dir::Forward,
        vec![("true".to_string(), m.clone())],
    )
    .map_err(|e| e.to_string())?;
    let inside = app(
        "bvult",
        &[
            &app("bvadd", &[&base, &lit(32, u64::from(LINK_WORDS))]),
            &lit(32, mem as u64),
        ],
    );
    // in the memory: at `at + 1`, r31 and the word exchanged
    let mut want = m.clone();
    want.regs[lk] = Val::T(above.clone());
    if let Some(st) = want.stack.as_mut() {
        st.words.insert(LINK_WORDS, start[lk].clone());
    }
    let done: Vec<_> = stops
        .iter()
        .filter(|t| t.why == Why::THalt && t.m.pc == at + 1 && t.m.br == 0)
        .collect();
    let mut ran = vec![unchanged(&mut w, &done, &want, ("true", flags.is_some()))];
    let fin = merged(&mut w, &done);
    let word_at = |st: &std::collections::BTreeMap<u32, String>| {
        st.get(&LINK_WORDS).cloned().unwrap_or_else(|| lit(32, 0))
    };
    ran.push(eq(&word_at(&fin.stack), &start[lk].term()));
    // past it: `TMem` at `at`, the machine unchanged
    let full: Vec<_> = stops
        .iter()
        .filter(|t| t.why == Why::TMem && t.m.pc == at && t.m.br == 0)
        .collect();
    let mut stopped = vec![unchanged(&mut w, &full, &m, ("true", flags.is_some()))];
    stopped.push(eq(&word_at(&merged(&mut w, &full).stack), &above));
    let claim = and(&[
        app("=>", &[&inside, &and(&ran)]),
        app("=>", &[&not(&inside), &and(&stopped)]),
    ]);
    let premises = s.clone();
    s.assert_named("exch_fails", &not(&claim));
    Ok(Certificate {
        lemmas: Vec::new(),
        claim: Claim::BackendFlow,
        name,
        query: two_checks(&premises, &s),
        inputs,
        refine: None,
    })
}
