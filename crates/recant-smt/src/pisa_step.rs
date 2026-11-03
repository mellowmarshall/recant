//! One PISA-T instruction in QF_BV, forward or backward, as
//! `spec/isa/isa.bend` defines it (`guard`, `apply`, `unapply`, `fwd`,
//! `bwd`, `br_from`, `come_from`): a list of outcomes, each under a
//! condition, that together cover every machine. A stop leaves the machine
//! as it was (the spec's `restop`); the caller moves the PC.
//!
//! Not modelled, refused with [`PisaError::Unsupported`] when a run reaches
//! one: the park instructions and the horizons (the backend emits neither),
//! a data address or a `SWAPBR` value that is a term rather than a
//! constant, and a machine without 32 registers.

use crate::pisa::{Mach, PisaError, Why};
use crate::pisa_decode::Decoded;
use crate::pisa_word::{Bin, Cond, Val, Words};
use recant_mir::ir::Dir;

/// What one outcome of a step does.
#[derive(Clone, Debug)]
pub(crate) enum Effect {
    /// The machine runs on (its PC still at the instruction).
    Run(Mach),
    /// It stops, as it was before the step.
    Stop(Why),
}

type Outcomes = Vec<(Cond, Effect)>;

fn sext16(v: u32) -> u32 {
    i32::from(v as u16 as i16) as u32
}

fn sext26(v: u32) -> u32 {
    (((v << 6) as i32) >> 6) as u32
}

fn one(e: Effect) -> Outcomes {
    vec![(Cond::K(true), e)]
}

fn stop(why: Why) -> Outcomes {
    one(Effect::Stop(why))
}

/// Split on `c`: `yes` where it holds, `no` where it does not.
fn split(c: Cond, yes: Effect, no: Effect) -> Outcomes {
    match c {
        Cond::K(true) => one(yes),
        Cond::K(false) => one(no),
        c => vec![(c.clone(), yes), (c.not(), no)],
    }
}

/// `br_from`: BR must be 0; a taken branch sets BR to `off`.
fn br_from(m: &Mach, taken: Cond, off: u32) -> Outcomes {
    if m.br != 0 {
        return stop(Why::TCome);
    }
    let mut jump = m.clone();
    jump.br = off;
    split(taken, Effect::Run(jump), Effect::Run(m.clone()))
}

/// `come_from`: taken, BR must be `off` and becomes 0; not taken, BR must
/// be 0.
fn come_from(m: &Mach, taken: Cond, off: u32) -> Outcomes {
    let yes = match m.br == off {
        true => {
            let mut c = m.clone();
            c.br = 0;
            Effect::Run(c)
        }
        false => Effect::Stop(Why::TCome),
    };
    let no = match m.br == 0 {
        true => Effect::Run(m.clone()),
        false => Effect::Stop(Why::TCome),
    };
    split(taken, yes, no)
}

/// The checks of a plain instruction (`g1` and the extras of `guard`), in
/// the spec's order: BR = 0, a target that is not r0, distinct operands,
/// then the second target of a swap and the data address.
fn guard(m: &Mach, i: &Decoded, mem: usize) -> Result<Option<Why>, PisaError> {
    let f = |n| i.field(n);
    let (target, alias) = match i.name {
        "IAdd" | "ISub" | "IXor" => (f("d"), f("d") == f("s")),
        "IAndx" | "IOrx" | "IMac" | "ISltux" => (f("d"), f("d") == f("a") || f("d") == f("b")),
        "ISllx" | "ISrlx" | "IExch" | "IMxor" => (f("d"), f("d") == f("a")),
        "ISwap" => (f("a"), f("a") == f("b")),
        "ICswap" => (
            f("a"),
            f("a") == f("b") || f("c") == f("a") || f("c") == f("b"),
        ),
        _ => (f("d"), false),
    };
    let why = if m.br != 0 {
        Some(Why::TCome)
    } else if target == 0 {
        Some(Why::TZero)
    } else if alias {
        Some(Why::TAlias)
    } else if matches!(i.name, "ISwap" | "ICswap") && f("b") == 0 {
        Some(Why::TZero)
    } else if matches!(i.name, "IExch" | "IMxor") {
        let at = address(m, f("a"))?;
        (at as usize >= mem).then_some(Why::TMem)
    } else {
        None
    };
    Ok(why)
}

/// The data address in register `a`: a constant, or the run is refused.
fn address(m: &Mach, a: u32) -> Result<u32, PisaError> {
    match m.reg(a) {
        Val::C(v) => Ok(v),
        Val::T(_) => Err(PisaError::Unsupported {
            at: m.pc,
            what: format!("a data address in r{a} that depends on the start store"),
        }),
    }
}

/// The effect of a plain instruction that passed its checks: `apply`
/// forward, `unapply` backward.
fn plain(w: &mut Words, m: &Mach, i: &Decoded, dir: Dir) -> Result<Mach, PisaError> {
    let f = |n| i.field(n);
    let back = dir == Dir::Backward;
    let (d, a, b) = (f("d"), f("a"), f("b"));
    let mut out = m.clone();
    let mut set = |r: u32, v: Val| out.regs[r as usize] = v;
    let add_or_sub = |back: bool| if back { Bin::Sub } else { Bin::Add };
    match i.name {
        "IAdd" | "ISub" => {
            let op = add_or_sub(back != (i.name == "ISub"));
            set(d, w.bin(op, &m.reg(d), &m.reg(f("s"))));
        }
        "IXor" => set(d, w.bin(Bin::Xor, &m.reg(d), &m.reg(f("s")))),
        "INeg" => set(d, w.neg(&m.reg(d))),
        "IAddi" => set(
            d,
            w.bin(add_or_sub(back), &m.reg(d), &Val::C(sext16(f("imm")))),
        ),
        "IXori" => set(d, w.bin(Bin::Xor, &m.reg(d), &Val::C(f("imm")))),
        "IAndx" | "IOrx" | "ISltux" => {
            let op = match i.name {
                "IAndx" => Bin::And,
                "IOrx" => Bin::Or,
                _ => Bin::Ltu,
            };
            let v = w.bin(op, &m.reg(a), &m.reg(b));
            set(d, w.bin(Bin::Xor, &m.reg(d), &v));
        }
        "IMac" => {
            let v = w.bin(Bin::Mul, &m.reg(a), &m.reg(b));
            set(d, w.bin(add_or_sub(back), &m.reg(d), &v));
        }
        "ISllx" | "ISrlx" => {
            let v = w.shift(&m.reg(a), i.name == "ISllx", f("sh"));
            set(d, w.bin(Bin::Xor, &m.reg(d), &v));
        }
        "IRotl" | "IRotr" => set(d, w.rotate(&m.reg(d), (i.name == "IRotl") != back, f("sh"))),
        "ISwap" => {
            set(a, m.reg(b));
            set(b, m.reg(a));
        }
        "ICswap" => {
            let c = w.nonzero(&m.reg(f("c")));
            let (x, y) = (
                w.choose(&c, &m.reg(b), &m.reg(a)),
                w.choose(&c, &m.reg(a), &m.reg(b)),
            );
            set(a, x);
            set(b, y);
        }
        "IExch" => {
            let at = address(m, a)?;
            set(d, m.word(at));
            out.mem.insert(at, m.reg(d));
        }
        "IMxor" => {
            let at = address(m, a)?;
            set(d, w.bin(Bin::Xor, &m.reg(d), &m.word(at)));
        }
        other => {
            return Err(PisaError::Unsupported {
                at: m.pc,
                what: format!("`{other}` is not a plain instruction"),
            });
        }
    }
    Ok(out)
}

/// One step of instruction `i` at the machine's PC, in direction `dir`
/// (`fwd` or `bwd`), on a machine with `mem` data words.
pub(crate) fn exec(
    w: &mut Words,
    m: &Mach,
    i: &Decoded,
    dir: Dir,
    mem: usize,
) -> Result<Outcomes, PisaError> {
    let f = |n| i.field(n);
    let back = dir == Dir::Backward;
    let s = m.reg(f("s"));
    // a branch and its come-from swap roles backward
    let branch = |kind: &str| kind.starts_with("IC") == back;
    Ok(match i.name {
        "IHalt" => stop(Why::THalt),
        "IIllegal" => stop(Why::TDecode),
        "IBnz" | "ICbnz" | "IBgtz" | "ICbgtz" | "IBra" | "ICbra" => {
            let (taken, off) = match i.name {
                "IBnz" | "ICbnz" => (w.nonzero(&s), sext16(f("off"))),
                "IBgtz" | "ICbgtz" => (w.gtz(&s), sext16(f("off"))),
                _ => (Cond::K(true), sext26(f("off"))),
            };
            match branch(i.name) {
                true => br_from(m, taken, off),
                false => come_from(m, taken, off),
            }
        }
        "ISwapbr" => {
            let d = f("d");
            if d == 0 {
                return Ok(stop(Why::TZero));
            }
            let Val::C(v) = m.reg(d) else {
                return Err(PisaError::Unsupported {
                    at: m.pc,
                    what: format!("`SWAPBR r{d}` of a word that depends on the start store"),
                });
            };
            let mut out = m.clone();
            out.regs[d as usize] = Val::C(m.br);
            out.br = v;
            one(Effect::Run(out))
        }
        "IPark" | "IWake" | "IParkz" | "IWakez" | "IBurn" | "IIn" | "IOut" => {
            return Err(PisaError::Unsupported {
                at: m.pc,
                what: format!(
                    "`{}` (park instructions and horizons are not modelled)",
                    i.name
                ),
            });
        }
        _ => match guard(m, i, mem)? {
            Some(why) => stop(why),
            None => one(Effect::Run(plain(w, m, i, dir)?)),
        },
    })
}
