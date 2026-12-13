//! The lemmas of the memory and park-flag rules (#334): `mxor`, `exch` on
//! the program's memory, `exch-guarded`, `mxor-guarded`, `park`, `parkz`,
//! `wake`, `wakez` and `burn`, each proved once per canonical instance
//! (registers renamed in order, [`crate::backend_rename`]) and memory size,
//! in both directions, every path of the bounds guard included.
//!
//! **The machine.** Every register a free word with a free park flag (a
//! 2-bit word, [`crate::pisa_state`]), but the temporaries, which hold 0
//! and are live; BR 0; the program's memory a free array of `msize` words
//! ([`crate::pisa_state::Data`]) in a physical memory two words larger, so
//! that an access between them stops with `Unmodelled`, which no claim
//! allows. An instance's `k` is the program's `msize` (for the guarded
//! rules it is also the immediate the guard builds); a flag rule has no
//! memory.
//!
//! **The claim**, from that machine at the code's first word (forward) and
//! at its end (backward), on every path: when no register the code checks
//! is parked (and, for an access, the address is below `msize`), the run
//! reaches the other end with the rule's meaning, every other register,
//! flag and data word unchanged, the temporaries 0 and live again; else it
//! stops with the trap that stands for the core stop, at the instruction
//! stated, with every register but the temporaries, every flag and every
//! data word unchanged: `TPark` (`SParked`) when a register it checks is
//! parked or a wake finds the wrong flag, `TNull` (`SNull`) for a nonzero
//! `PARKZ`/`WAKEZ` word, `TMem` (`SMem`) on the trap stub's `EXCH` for an
//! address at or past `msize`, and `THorizon` on `BURN w` backward. The
//! meanings are R-MIR's (`rmir_state`): `d ^= m[a]`, `d <=> m[a]`, the park
//! flags of `machine::flag`, and `burn` making the word 0.
//!
//! The unguarded `mxor` and `exch` take an address below `msize` as their
//! premise: the structural check takes them only at an address term proven
//! below `msize` ([`crate::backend_struct`], [`crate::backend_terms::term_max`]).

use crate::backend_rules::{BASE, words_of};
use crate::cert::{Certificate, Claim, two_checks};
use crate::machine;
use crate::pisa::{self, Image, Mach, Stop, Why};
use crate::pisa_decode::decode;
use crate::pisa_merge::merged;
use crate::pisa_state::Data;
use crate::pisa_word::{Val, Words};
use crate::smtlib::{Script, Sort, and, app, eq, lit, not};
use recant_backend::rules::{Inst, Meaning, Rule, rule};
use recant_emu::asm::assemble;
use recant_mir::ir::{Dir, FlagOp, MemOp};

/// What a run of the code must do in one case.
enum Want {
    /// Reach the other end with these registers, flags and memory.
    End(Vec<String>, Vec<String>, Option<String>),
    /// Stop with this trap at this line of the code, the machine as at
    /// the start but for the temporaries.
    Stop(Why, usize),
}

/// The lemma of the memory or flag instance `i` (module doc).
pub fn lemma(i: &Inst) -> Result<Certificate, String> {
    let r = rule(&i.rule).ok_or_else(|| format!("{}: not a rule of the table", i.rule))?;
    lemma_with(r, i)
}

/// The lemma of `i` with the code of rule `r` (the table's, or a wrong
/// one: a near miss).
pub fn lemma_with(r: &Rule, i: &Inst) -> Result<Certificate, String> {
    #[derive(Clone, Copy, PartialEq, Eq)]
    enum GuardKind {
        None,
        Compare,
        Pow2,
    }
    let access = match r.meaning {
        Meaning::Mxor => Some((MemOp::Xor, GuardKind::None)),
        Meaning::Exch => Some((MemOp::Exch, GuardKind::None)),
        Meaning::Guarded(op) => Some((op, GuardKind::Compare)),
        Meaning::GuardedPow2(op) => Some((op, GuardKind::Pow2)),
        Meaning::Flag(_) => None,
        _ => return Err(format!("rule {}: not a memory or flag rule", r.name)),
    };
    let msize = i.k;
    let name = format!("rule {} {:?} msize {msize}", i.rule, i.regs);
    if matches!(access, Some((_, GuardKind::Pow2))) && !recant_backend::rules::is_pow2_msize(msize)
    {
        return Err(format!("{name}: msize {msize} is not a legal power of two"));
    }
    if r.roles.len() != i.regs.len() {
        return Err(format!("{name}: {} operands", i.regs.len()));
    }
    for (k, &t) in i.regs.iter().enumerate().filter(|(k, _)| r.is_temp(*k)) {
        if i.regs.iter().enumerate().any(|(j, &o)| j != k && o == t) {
            return Err(format!("{name}: temporary {t} is shared"));
        }
    }
    let max_mem = recant_backend::regs::MAX_BASE as usize + recant_backend::regs::DATA_WORDS;
    let mem_words = match access {
        Some((_, GuardKind::Pow2)) => max_mem,
        _ => msize as usize + 2,
    };
    let code = words_of(r, i)?;
    let names: Vec<&str> = code
        .iter()
        .map(|w| decode(*w).map(|d| d.name))
        .collect::<Result<_, _>>()?;
    let halt = assemble("    HALT\n")
        .map_err(|e| e.to_string())?
        .machine
        .prog[0];
    let mut prog = vec![0; BASE as usize - 1];
    prog.push(halt);
    prog.extend(&code);
    let end = prog.len() as u32;
    prog.push(halt);
    let mut s = Script::new();
    let mem_note = match access {
        Some((_, GuardKind::Pow2)) => format!(" in a physical memory of {mem_words} words"),
        _ => String::new(),
    };
    s.comment(&format!(
        "recant-smt backend memory rule lemma: {name}\nclaim: from any machine (free registers and flags, the temporaries 0 and live, a free program memory of msize words{mem_note}) at the code's start, and at its end backward, the run reaches the other end with the rule's meaning, or stops with the trap of the core stop at the stated instruction with the machine unchanged but the temporaries\nthe first check-sat must be sat, the second unsat"
    ));
    let temps: Vec<usize> = (0..r.roles.len())
        .filter(|k| r.is_temp(*k))
        .map(|k| i.regs[k].index())
        .collect();
    let mut inputs = Vec::new();
    let mut regs = vec![lit(32, 0)];
    let mut park = vec![machine::live()];
    for n in 1..32usize {
        if temps.contains(&n) {
            regs.push(lit(32, 0));
            park.push(machine::live());
            continue;
        }
        let x = s.declare(&format!("r{n}"), Sort::Bv(32));
        let f = s.declare(&format!("f{n}"), machine::PARK);
        inputs.extend([x.clone(), f.clone()]);
        regs.push(x);
        park.push(f);
    }
    let data = access.map(|_| Data {
        array: s.declare("mem", Sort::Mem),
        size: msize,
    });
    let reg = |k: usize| i.regs[k].index();
    let (d, a) = (reg(0), i.regs.get(1).map(|x| x.index()).unwrap_or(0));
    let parked = |n: usize| machine::parked(&park[n]);
    let mut cases: Vec<(String, Want, Dir)> = Vec::new();
    match (access, r.meaning) {
        (Some((op, guarded)), _) => {
            let arr = data.as_ref().map(|x| x.array.clone()).unwrap_or_default();
            let word = app("select", &[&arr, &regs[a]]);
            let (mut regs2, mut mem2) = (regs.clone(), arr.clone());
            match op {
                MemOp::Xor => regs2[d] = app("bvxor", &[&regs[d], &word]),
                MemOp::Exch => {
                    regs2[d] = word;
                    mem2 = app("store", &[&arr, &regs[a], &regs[d]]);
                }
            }
            let done = || Want::End(regs2.clone(), park.clone(), Some(mem2.clone()));
            let inside = app("bvult", &[&regs[a], &lit(32, u64::from(msize))]);
            let either = machine::any(&[parked(d), parked(a)]);
            match guarded {
                GuardKind::None => {
                    s.assert(&inside);
                    for dir in [Dir::Forward, Dir::Backward] {
                        cases.push((either.clone(), Want::Stop(Why::TPark, 0), dir));
                        cases.push((not(&either), done(), dir));
                    }
                }
                GuardKind::Compare | GuardKind::Pow2 => {
                    let at = |n: &str, last: bool| {
                        let mut it = names.iter().enumerate().filter(|(_, x)| **x == n);
                        match last {
                            true => it.next_back(),
                            false => it.next(),
                        }
                        .map(|(j, _)| j)
                    };
                    let stubs = r.stub_lines();
                    let ins = match op {
                        MemOp::Xor => "IMxor",
                        MemOp::Exch => "IExch",
                    };
                    let (check_name, line) = match guarded {
                        GuardKind::Compare => {
                            let line = names
                                .iter()
                                .enumerate()
                                .position(|(j, n)| *n == ins && !stubs.contains(&j))
                                .ok_or_else(|| format!("{name}: no access"))?;
                            ("ISltux", line)
                        }
                        GuardKind::Pow2 => {
                            if stubs.len() != 1 {
                                return Err(format!("{name}: expected one guard trap site"));
                            }
                            let acc: Vec<usize> = names
                                .iter()
                                .enumerate()
                                .filter(|(_, n)| **n == "IExch" || **n == "IMxor")
                                .map(|(j, _)| j)
                                .collect();
                            if acc.as_slice() != [stubs[0]] || names[stubs[0]] != ins {
                                return Err(format!("{name}: no matching access at trap site"));
                            }
                            ("ISrlx", stubs[0])
                        }
                        GuardKind::None => unreachable!(),
                    };
                    let (pa, pd) = (parked(a), parked(d));
                    for (dir, check, stub) in [
                        (Dir::Forward, at(check_name, false), stubs.first()),
                        (Dir::Backward, at(check_name, true), stubs.last()),
                    ] {
                        let check = check.ok_or_else(|| format!("{name}: no {check_name}"))?;
                        let stub = *stub.ok_or_else(|| format!("{name}: no trap stub"))?;
                        let live_a = not(&pa);
                        cases.push((pa.clone(), Want::Stop(Why::TPark, check), dir));
                        let out = and(&[live_a.clone(), not(&inside)]);
                        cases.push((
                            and(&[out.clone(), pd.clone()]),
                            Want::Stop(Why::TPark, stub),
                            dir,
                        ));
                        cases.push((and(&[out, not(&pd)]), Want::Stop(Why::TMem, stub), dir));
                        let ok = and(&[live_a, inside.clone()]);
                        cases.push((
                            and(&[ok.clone(), pd.clone()]),
                            Want::Stop(Why::TPark, line),
                            dir,
                        ));
                        cases.push((and(&[ok, not(&pd)]), done(), dir));
                    }
                }
            }
        }
        (None, Meaning::Flag(op)) => flag_cases(op, d, (&regs, &park), &mut cases)?,
        _ => return Err(format!("rule {}: no meaning", r.name)),
    }
    let mut w = Words::new(&mut s);
    let mut claim = Vec::new();
    for dir in [Dir::Forward, Dir::Backward] {
        let mut m = Mach::new(
            if dir == Dir::Forward { BASE } else { end },
            regs.iter().map(|x| Val::T(x.clone())).collect(),
        );
        m.regs[0] = Val::C(0);
        for t in &temps {
            m.regs[*t] = Val::C(0);
        }
        m.park.clone_from(&park);
        m.data.clone_from(&data);
        let img = Image {
            prog: &prog,
            mem: mem_words,
            free: &[],
        };
        let stops = pisa::run(&mut w, img, dir, vec![("true".to_string(), m)])
            .map_err(|e| format!("{name}: {e}"))?;
        let other = match dir {
            Dir::Forward => end,
            Dir::Backward => BASE - 1,
        };
        for (g, want, _) in cases.iter().filter(|c| c.2 == dir) {
            let holds = match want {
                Want::End(rs, ps, arr) => {
                    let done: Vec<&Stop> = stops
                        .iter()
                        .filter(|t| t.why == Why::THalt && t.m.next(dir) == other && t.m.br == 0)
                        .collect();
                    let f = merged(&mut w, &done);
                    let mut all = vec![f.any.clone()];
                    all.extend((1..32).map(|n| eq(&f.regs[n], &rs[n])));
                    all.extend((0..32).map(|n| eq(&f.park[n], &ps[n])));
                    if let (Some(x), Some(y)) = (&f.data, arr) {
                        all.push(eq(x, y));
                    }
                    all.push(f.mem.is_empty().to_string());
                    and(&all)
                }
                Want::Stop(why, line) => {
                    let at = BASE + *line as u32;
                    let each: Vec<String> = stops
                        .iter()
                        .filter(|t| t.why == *why && t.m.next(dir) == at)
                        .map(|t| {
                            and(&[t.guard.clone(), unchanged(t, (&regs, &park), &temps, &data)])
                        })
                        .collect();
                    crate::smtlib::or(&each)
                }
            };
            claim.push(app("=>", &[g, &holds]));
        }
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

/// The cases of a flag rule on `d`, from the registers and flags `start`.
fn flag_cases(
    op: FlagOp,
    d: usize,
    (regs, park): (&[String], &[String]),
    cases: &mut Vec<(String, Want, Dir)>,
) -> Result<(), String> {
    let set = |f: String| {
        let mut ps = park.to_vec();
        ps[d] = f;
        ps
    };
    let nonzero = not(&eq(&regs[d], &lit(32, 0)));
    // park in mode z: a parked d stops, then (z) a nonzero word
    let park_in = |z: bool, dir: Dir, cases: &mut Vec<(String, Want, Dir)>| {
        let p = machine::parked(&park[d]);
        cases.push((p.clone(), Want::Stop(Why::TPark, 0), dir));
        let mut pass = not(&p);
        if z {
            cases.push((
                and(&[pass.clone(), nonzero.clone()]),
                Want::Stop(Why::TNull, 0),
                dir,
            ));
            pass = and(&[pass, not(&nonzero)]);
        }
        let to = set(machine::flag(Some(z)));
        cases.push((pass, Want::End(regs.to_vec(), to, None), dir));
    };
    // wake from mode z: the wrong flag stops, then (z) a nonzero word
    let wake_from = |z: bool, dir: Dir, cases: &mut Vec<(String, Want, Dir)>| {
        let wrong = machine::not_flag(&park[d], &machine::flag(Some(z)));
        cases.push((wrong.clone(), Want::Stop(Why::TPark, 0), dir));
        let mut pass = not(&wrong);
        if z {
            cases.push((
                and(&[pass.clone(), nonzero.clone()]),
                Want::Stop(Why::TNull, 0),
                dir,
            ));
            pass = and(&[pass, not(&nonzero)]);
        }
        cases.push((
            pass,
            Want::End(regs.to_vec(), set(machine::live()), None),
            dir,
        ));
    };
    match op {
        FlagOp::Park { z } => {
            park_in(z, Dir::Forward, cases);
            wake_from(z, Dir::Backward, cases);
        }
        FlagOp::Wake { z } => {
            wake_from(z, Dir::Forward, cases);
            park_in(z, Dir::Backward, cases);
        }
        FlagOp::Burn | FlagOp::Unburn => {
            let p = machine::parked(&park[d]);
            cases.push((p.clone(), Want::Stop(Why::TPark, 0), Dir::Forward));
            let mut zeroed = regs.to_vec();
            zeroed[d] = lit(32, 0);
            cases.push((
                not(&p),
                Want::End(zeroed, park.to_vec(), None),
                Dir::Forward,
            ));
            // backward, `BURN w` (the second line) is a horizon
            cases.push((
                "true".to_string(),
                Want::Stop(Why::THorizon, 1),
                Dir::Backward,
            ));
        }
        FlagOp::InExch
        | FlagOp::InEnd
        | FlagOp::OutCommit
        | FlagOp::UnInExch
        | FlagOp::UnInEnd
        | FlagOp::UnOutCommit => {
            return Err("the memory lemma does not model I/O horizons".into());
        }
    }
    Ok(())
}

/// A `Bool`: the machine of stop `t` is the start (`regs`, `park`, the
/// memory `data`), but the temporaries' words.
fn unchanged(
    t: &Stop,
    (regs, park): (&[String], &[String]),
    temps: &[usize],
    data: &Option<Data>,
) -> String {
    let mut all: Vec<String> = (1..32)
        .filter(|n| !temps.contains(n))
        .map(|n| eq(&t.m.reg(n as u32).term(), &regs[n]))
        .collect();
    all.extend((0..32).map(|n| eq(&t.m.park[n], &park[n])));
    if let (Some(x), Some(y)) = (&t.m.data, data) {
        all.push(eq(&x.array, &y.array));
    }
    all.push(t.m.mem.is_empty().to_string());
    and(&all)
}
