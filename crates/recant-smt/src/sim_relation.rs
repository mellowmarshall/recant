//! The relation of a backend simulation certificate
//! ([`crate::sim_backend`]): what the backend states of a compiled program
//! (the variables' homes, and the asm labels of each code), and the
//! machine terms that relate a PISA-T machine to R-MIR words.

use crate::backend_cert::BackendError;
use crate::pisa::Mach;
use crate::pisa_merge::Merged;
use crate::pisa_stack::Stack;
use crate::pisa_word::Val;
use crate::smtlib::{and, app, eq, lit};
use recant_backend::regs::{Home, link, stack};
use recant_backend::{At, Compiled, Target};
use recant_mir::ir::{Instr, Link, Module, Proc};
use std::collections::BTreeSet;

/// One code of the program and where its blocks' code starts.
#[derive(Clone, Debug)]
pub struct Code {
    /// Which code.
    pub target: Target,
    /// Its R-MIR.
    pub proc: Proc,
    /// For each block: the index where its own code starts; for the
    /// `begin` block, where the code's certificate starts (index 0 for
    /// `main`, after the entry `SWAPBR` for a procedure).
    pub starts: Vec<u32>,
    /// The index of its end: `main`'s `HALT`, a procedure's return
    /// `SWAPBR`.
    pub exit: u32,
    /// A procedure's entry `SWAPBR` (none for `main`).
    pub entry: Option<u32>,
    /// Its call sites (their `SWAPBR`), in index order.
    pub sites: Vec<u32>,
    /// For each block, the index where each body statement's code starts
    /// (`None` for a call, which has no step).
    pub stmts: Vec<Vec<Option<u32>>>,
    /// Its threaded blocks ([`crate::backend_flow_pair`], #791): no code,
    /// no segment, and no run of `proc` (the view) reaches them; each
    /// one's start is [`NO_CODE`] less its index, at no cut point.
    pub threaded: BTreeSet<usize>,
}

/// The start of a threaded block (less its index): past every program.
pub const NO_CODE: u32 = u32::MAX;

impl Code {
    /// Where the code's certificate starts: the start of its `begin`
    /// block (index 0 for `main`, after the entry `SWAPBR` for a
    /// procedure).
    pub fn begin_start(&self) -> Option<u32> {
        let begin = self
            .proc
            .blocks
            .iter()
            .position(|b| matches!(b.head, Link::Ends(_)))?;
        self.starts.get(begin).copied()
    }

    /// A procedure's entry minus its exit, `c - e`: at the exit, r31 holds
    /// `(c - e) - L` for the link `L` it had after the entry (R-CALL).
    /// None for `main`.
    pub fn back(&self) -> Option<u32> {
        self.entry.map(|c| c.wrapping_sub(self.exit))
    }
}

/// The relation of a backend simulation certificate.
#[derive(Clone, Debug)]
pub struct Relation {
    /// Each variable's home.
    pub homes: Vec<Home>,
    /// Bitmask of registers `0..32` that hold a variable home.
    pub(crate) reg_mask: u32,
    /// Map from frame word address `a` to variable index `i` where
    /// `homes[i] == Home::Word(a)`.
    pub(crate) word_vars: Vec<Option<usize>>,
    /// Every code of the program.
    pub codes: Vec<Code>,
}

pub(crate) fn index_homes(homes: &[Home]) -> (u32, Vec<Option<usize>>) {
    let mut reg_mask = 0u32;
    let mut max_word: Option<usize> = None;
    for h in homes {
        match *h {
            Home::Reg(r) => {
                let b = r.bits();
                if b < 32 {
                    reg_mask |= 1u32 << b;
                }
            }
            Home::Word(a) => {
                let idx = a as usize;
                max_word = Some(max_word.map_or(idx, |m| m.max(idx)));
            }
        }
    }
    let mut word_vars = match max_word {
        Some(m) => vec![None; m + 1],
        None => Vec::new(),
    };
    for (i, h) in homes.iter().enumerate() {
        if let Home::Word(a) = *h {
            word_vars[a as usize] = Some(i);
        }
    }
    (reg_mask, word_vars)
}

impl Relation {
    /// The relation the backend states for `p`, compiled from `m`.
    pub fn of(m: &Module, p: &Compiled) -> Result<Relation, BackendError> {
        let labels = &p.program.labels;
        let at = |l: &str| {
            labels
                .get(l)
                .copied()
                .ok_or_else(|| BackendError::Mismatch(format!("no asm label `{l}`")))
        };
        let mut found = vec![Target::Main];
        let mut codes = Vec::new();
        while let Some(&t) = found.get(codes.len()) {
            let proc = t
                .code(m)
                .ok_or_else(|| BackendError::Mismatch(format!("no code for {}", t.prefix())))?
                .into_owned();
            // the R-MIR run through each threaded block (#791)
            let th =
                crate::backend_flow_pair::threaded(p, t, &proc).map_err(BackendError::Mismatch)?;
            let proc = match th.is_empty() {
                true => proc,
                false => {
                    crate::backend_flow_pair::view(&proc, &th).map_err(BackendError::Mismatch)?
                }
            };
            let threaded: BTreeSet<usize> = th.into_keys().collect();
            for i in proc.blocks.iter().flat_map(|b| &b.body) {
                if let Instr::Call { dir, proc, .. } = i
                    && !found.contains(&Target::Proc(*proc, *dir))
                {
                    found.push(Target::Proc(*proc, *dir));
                }
            }
            let entry = match t {
                Target::Main => None,
                _ => Some(at(&t.entry())?),
            };
            let starts = (0..proc.blocks.len())
                .map(|k| match proc.blocks[k].head {
                    _ if threaded.contains(&k) => Ok(NO_CODE - k as u32),
                    Link::Ends(_) => Ok(entry.map_or(0, |e| e + 1)),
                    _ => at(&t.body(k)),
                })
                .collect::<Result<Vec<_>, _>>()?;
            let stmts = (0..proc.blocks.len())
                .map(|k| {
                    (0..proc.blocks[k].body.len())
                        .map(|j| labels.get(&t.step(k, At::Stmt(j))).copied())
                        .collect()
                })
                .collect();
            let mut sites: Vec<u32> = (0..)
                .map_while(|n| labels.get(&t.site(n)).copied())
                .collect();
            sites.sort_unstable();
            // a cut point is one point of the R-MIR run (`main`'s `HALT` is
            // a stop, not a cut: its end block may start there)
            let exit = at(&t.exit())?;
            let ret = entry.map(|_| exit);
            let cuts: BTreeSet<u32> = starts.iter().copied().chain(ret).collect();
            if cuts.len() != starts.len() + usize::from(ret.is_some()) {
                return Err(BackendError::Mismatch(format!(
                    "{}: two cut points share an index",
                    t.prefix()
                )));
            }
            codes.push(Code {
                target: t,
                exit,
                proc,
                starts,
                entry,
                sites,
                stmts,
                threaded,
            });
        }
        let homes: Vec<Home> = (0..p.layout.vars()).map(|i| p.layout.home(i)).collect();
        let (reg_mask, word_vars) = index_homes(&homes);
        Ok(Relation {
            homes,
            reg_mask,
            word_vars,
            codes,
        })
    }
}

impl Relation {
    /// The machine at `pc` holding `words` in the homes, the frame `f`,
    /// every other register and data word 0.
    pub(crate) fn machine(&self, pc: u32, words: &[String], f: &Frame) -> Mach {
        let mut m = Mach::new(pc, vec![Val::C(0); 32]);
        m.regs[stack().index()] = f.sp.clone();
        m.regs[link().index()] = f.link.clone();
        m.stack.clone_from(&f.stack);
        for (h, x) in self.homes.iter().zip(words) {
            match h {
                Home::Reg(r) => m.regs[r.index()] = Val::T(x.clone()),
                Home::Word(a) => _ = m.mem.insert(*a, Val::T(x.clone())),
            }
        }
        m
    }

    /// A `Bool`: the merged machine `m` is taken and holds `words` in the
    /// homes and the frame `f` (its stack words in a memory of `mem`
    /// words), BR 0, every other register and data word 0.
    pub(crate) fn related(&self, mem: usize, m: &Merged, words: &[String], f: &Frame) -> String {
        let zero = lit(32, 0);
        let mut out = vec![m.any.clone(), eq(&m.br, &zero)];
        let homes = &self.homes;
        for (h, x) in homes.iter().zip(words) {
            let at = match h {
                Home::Reg(r) => m.regs[r.index()].clone(),
                Home::Word(a) => m.mem.get(a).cloned().unwrap_or_else(|| zero.clone()),
            };
            out.push(eq(&at, x));
        }
        let (sp, lk) = (stack().index(), link().index());
        for r in (1..32).filter(|r| (self.reg_mask & (1u32 << *r)) == 0) {
            let want = match r {
                _ if r == sp => f.sp.term(),
                _ if r == lk => f.link.term(),
                _ => zero.clone(),
            };
            out.push(eq(&m.regs[r], &want));
        }
        for (_, v) in m.mem.iter().filter(|(a, _)| {
            self.word_vars
                .get(**a as usize)
                .copied()
                .flatten()
                .is_none()
        }) {
            out.push(eq(v, &zero));
        }
        let want = f
            .stack
            .as_ref()
            .map(|s| s.words.clone())
            .unwrap_or_default();
        let keys: BTreeSet<u32> = m.stack.keys().chain(want.keys()).copied().collect();
        for k in keys {
            let got = m.stack.get(&k).cloned().unwrap_or_else(|| zero.clone());
            let exp = want.get(&k).map_or_else(|| zero.clone(), Val::term);
            out.push(eq(&got, &exp));
        }
        out.push(f.in_memory(mem));
        and(&out)
    }
}

/// What a code's entry leaves in r30, r31 and the stack, kept by every
/// block (`stack` is the free base's, for a procedure).
#[derive(Clone, Debug)]
pub(crate) struct Frame {
    pub(crate) sp: Val,
    pub(crate) link: Val,
    pub(crate) stack: Option<Stack>,
}

impl Frame {
    /// A `Bool`: every stack word of the frame is in a memory of `mem`
    /// words.
    pub(crate) fn in_memory(&self, mem: usize) -> String {
        let Some(st) = &self.stack else {
            return "true".to_string();
        };
        let mem = lit(32, mem as u64);
        and(&st
            .words
            .keys()
            .map(|k| {
                app(
                    "bvult",
                    &[&app("bvadd", &[&st.base, &lit(32, u64::from(*k))]), &mem],
                )
            })
            .collect::<Vec<_>>())
    }
}
