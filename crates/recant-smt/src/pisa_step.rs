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
    let f = |n: &str| i.field(n).map_err(PisaError::Spec);
    let (target, alias) = match i.name {
        "IAdd" | "ISub" | "IXor" => (f("d")?, f("d")? == f("s")?),
        "IAndx" | "IOrx" | "IMac" | "ISltux" => (f("d")?, f("d")? == f("a")? || f("d")? == f("b")?),
        "ISllx" | "ISrlx" | "IExch" | "IMxor" => (f("d")?, f("d")? == f("a")?),
        "ISwap" => (f("a")?, f("a")? == f("b")?),
        "ICswap" => (
            f("a")?,
            f("a")? == f("b")? || f("c")? == f("a")? || f("c")? == f("b")?,
        ),
        _ => (f("d")?, false),
    };
    let why = if m.br != 0 {
        Some(Why::TCome)
    } else if target == 0 {
        Some(Why::TZero)
    } else if alias {
        Some(Why::TAlias)
    } else if matches!(i.name, "ISwap" | "ICswap") && f("b")? == 0 {
        Some(Why::TZero)
    } else if matches!(i.name, "IExch" | "IMxor") {
        let at = address(m, f("a")?)?;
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
    let f = |n: &str| i.field(n).map_err(PisaError::Spec);
    let back = dir == Dir::Backward;
    let add_or_sub = |back: bool| if back { Bin::Sub } else { Bin::Add };
    let mut out = m.clone();
    // the target `d` and its new word, or a swap's two registers
    let (d, v) = match i.name {
        "ISwap" | "ICswap" => {
            let (a, b) = (f("a")?, f("b")?);
            let (x, y) = match i.name {
                "ISwap" => (m.reg(b), m.reg(a)),
                _ => {
                    let c = w.nonzero(&m.reg(f("c")?));
                    (
                        w.choose(&c, &m.reg(b), &m.reg(a)),
                        w.choose(&c, &m.reg(a), &m.reg(b)),
                    )
                }
            };
            out.regs[b as usize] = y;
            (a, x)
        }
        "IAdd" | "ISub" | "IXor" => {
            let (d, s) = (f("d")?, f("s")?);
            let op = match i.name {
                "IXor" => Bin::Xor,
                _ => add_or_sub(back != (i.name == "ISub")),
            };
            (d, w.bin(op, &m.reg(d), &m.reg(s)))
        }
        "INeg" => {
            let d = f("d")?;
            (d, w.neg(&m.reg(d)))
        }
        "IAddi" | "IXori" => {
            let (d, imm) = (f("d")?, f("imm")?);
            let (op, k) = match i.name {
                "IAddi" => (add_or_sub(back), sext16(imm)),
                _ => (Bin::Xor, imm),
            };
            (d, w.bin(op, &m.reg(d), &Val::C(k)))
        }
        "IAndx" | "IOrx" | "ISltux" | "IMac" => {
            let (d, a, b) = (f("d")?, f("a")?, f("b")?);
            let (op, into) = match i.name {
                "IAndx" => (Bin::And, Bin::Xor),
                "IOrx" => (Bin::Or, Bin::Xor),
                "ISltux" => (Bin::Ltu, Bin::Xor),
                _ => (Bin::Mul, add_or_sub(back)),
            };
            let v = w.bin(op, &m.reg(a), &m.reg(b));
            (d, w.bin(into, &m.reg(d), &v))
        }
        "ISllx" | "ISrlx" => {
            let (d, a, sh) = (f("d")?, f("a")?, f("sh")?);
            let v = w.shift(&m.reg(a), i.name == "ISllx", sh);
            (d, w.bin(Bin::Xor, &m.reg(d), &v))
        }
        "IRotl" | "IRotr" => {
            let (d, sh) = (f("d")?, f("sh")?);
            (d, w.rotate(&m.reg(d), (i.name == "IRotl") != back, sh))
        }
        "IExch" | "IMxor" => {
            let (d, at) = (f("d")?, address(m, f("a")?)?);
            match i.name {
                "IExch" => {
                    out.mem.insert(at, m.reg(d));
                    (d, m.word(at))
                }
                _ => (d, w.bin(Bin::Xor, &m.reg(d), &m.word(at))),
            }
        }
        other => {
            return Err(PisaError::Unsupported {
                at: m.pc,
                what: format!("`{other}` is not a plain instruction"),
            });
        }
    };
    out.regs[d as usize] = v;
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
    let f = |n: &str| i.field(n).map_err(PisaError::Spec);
    let back = dir == Dir::Backward;
    // a branch and its come-from swap roles backward
    let branch = |kind: &str| kind.starts_with("IC") == back;
    Ok(match i.name {
        "IHalt" => stop(Why::THalt),
        "IIllegal" => stop(Why::TDecode),
        "IBnz" | "ICbnz" | "IBgtz" | "ICbgtz" | "IBra" | "ICbra" => {
            let (taken, off) = match i.name {
                "IBnz" | "ICbnz" => (w.nonzero(&m.reg(f("s")?)), sext16(f("off")?)),
                "IBgtz" | "ICbgtz" => (w.gtz(&m.reg(f("s")?)), sext16(f("off")?)),
                _ => (Cond::K(true), sext26(f("off")?)),
            };
            match branch(i.name) {
                true => br_from(m, taken, off),
                false => come_from(m, taken, off),
            }
        }
        "ISwapbr" => {
            let d = f("d")?;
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
