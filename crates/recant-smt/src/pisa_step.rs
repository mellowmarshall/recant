//! One PISA-T instruction in QF_BV, forward or backward, as
//! `spec/isa/isa.bend` defines it (`guard`, `apply`, `unapply`, `fwd`,
//! `bwd`, `br_from`, `come_from`): a list of outcomes, each under a
//! condition, that together cover every machine. A stop leaves the machine
//! as it was (the spec's `restop`); the caller moves the PC.
//!
//! Every step first checks its operands' park flags (`opchk`, `bopchk`);
//! the park instructions, `BURN` and an access to the program's memory are
//! [`crate::pisa_state`]'s.
//!
//! Not modelled, refused with [`PisaError::Unsupported`] when a run
//! reaches one: `IN_EXCH` and `OUT_COMMIT` (the backend emits neither), a
//! data address that is a term on a machine without the program's memory,
//! a free field ([`Free`]) other than an `XORI` or `ADDI` immediate or a
//! shift's or rotation's amount, and a machine without 32 registers. A
//! `SWAPBR` of a word that is a term stops with [`Why::Unmodelled`].

use crate::pisa::{Image, Mach, PisaError, Why};
use crate::pisa_decode::Decoded;
use crate::pisa_state;
use crate::pisa_word::{Bin, Cond, Free, Val, Words, sext16};
use crate::smtlib::{app, lit};
use recant_mir::ir::Dir;

/// What one outcome of a step does.
#[derive(Clone, Debug)]
pub(crate) enum Effect {
    /// The machine runs on (its PC still at the instruction).
    Run(Mach),
    /// It stops, as it was before the step.
    Stop(Why),
}

pub(crate) type Outcomes = Vec<(Cond, Effect)>;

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
        match address(m, f("a")?, mem)? {
            Addr::Abs(at) => (at as usize >= mem).then_some(Why::TMem),
            // decided by the base, or by the address term (`exec`)
            Addr::Rel(_) | Addr::Data(_) => None,
        }
    } else {
        None
    };
    Ok(why)
}

/// A data address: a constant, an offset above a free stack base, or an
/// address in the program's memory when the machine has one (a word that
/// may be a term, [`crate::pisa_state`]).
enum Addr {
    Abs(u32),
    Rel(u32),
    Data(Val),
}

/// The data address in register `a`: a constant, or, on a machine with a
/// free stack base, r30's offset above it (at least 1: the words at and
/// below the base are the callers'). Anything else is refused, and so is
/// an absolute address above the frame there, which may meet the stack,
/// unless it is past the physical memory of `mem` words (a trap stub's
/// address): no stack word is.
fn address(m: &Mach, a: u32, mem: usize) -> Result<Addr, PisaError> {
    let refuse = |what: String| Err(PisaError::Unsupported { at: m.pc, what });
    match (m.reg(a), &m.stack) {
        (Val::C(k), Some(st)) if a == st.reg && (1..1 << 31).contains(&k) => Ok(Addr::Rel(k)),
        (Val::C(k), Some(st)) if a == st.reg => refuse(format!(
            "the stack word at the base + {k}, at or below the base, which the callers own"
        )),
        (Val::C(v), _) if m.in_data(v) => Ok(Addr::Data(Val::C(v))),
        (Val::C(v), Some(st)) if v > st.frame && (v as usize) < mem => refuse(format!(
            "the data word {v}, above the frame (it may be a stack word)"
        )),
        (Val::C(v), _) => Ok(Addr::Abs(v)),
        (Val::T(t), _) if m.data.is_some() => Ok(Addr::Data(Val::T(t))),
        (Val::T(_), _) => refuse(format!(
            "a data address in r{a} that depends on the start store"
        )),
    }
}

/// On a machine with a free stack base, the stack pointer may only move by
/// `ADDI` and address `EXCH`/`MXOR`; any other use of it is refused, since
/// its word is the base plus a constant, not a constant.
fn stack_use(m: &Mach, i: &Decoded) -> Result<(), PisaError> {
    let Some(st) = &m.stack else {
        return Ok(());
    };
    for name in ["d", "s", "a", "b", "c"] {
        let allowed = matches!((name, i.name), ("d", "IAddi") | ("a", "IExch" | "IMxor"));
        if i.field(name) == Ok(st.reg) && !allowed {
            return Err(PisaError::Unsupported {
                at: m.pc,
                what: format!(
                    "`{}` uses r{} as `{name}` over a free stack base",
                    i.name, st.reg
                ),
            });
        }
    }
    Ok(())
}

/// The condition that the stack word at base + `k` is in the memory.
fn in_memory(m: &Mach, k: u32, mem: usize) -> Cond {
    match &m.stack {
        Some(st) => Cond::S(app(
            "bvult",
            &[
                &app("bvadd", &[&st.base, &lit(32, u64::from(k))]),
                &lit(32, mem as u64),
            ],
        )),
        None => Cond::K(true),
    }
}

/// The effect of a plain instruction that passed its checks: `apply`
/// forward, `unapply` backward.
fn plain(
    w: &mut Words,
    mut out: Mach,
    i: &Decoded,
    dir: Dir,
    free: Option<&Free>,
) -> Result<Mach, PisaError> {
    let f = |n: &str| i.field(n).map_err(PisaError::Spec);
    let back = dir == Dir::Backward;
    let add_or_sub = |back: bool| if back { Bin::Sub } else { Bin::Add };
    // a field's bits: the word's, or a free term (`exec` checks that the
    // step reads it, `reads_free`)
    let field = |n: &str| match free {
        Some(x) if x.field == n => Ok(Val::T(x.term.clone())),
        _ => f(n).map(Val::C),
    };
    // every word is read before the writes (`out` is the machine itself)
    // the target `d` and its new word, or a swap's two registers
    let (d, v) = match i.name {
        "ISwap" | "ICswap" => {
            let (a, b) = (f("a")?, f("b")?);
            let (x, y) = match i.name {
                "ISwap" => (out.reg(b), out.reg(a)),
                _ => {
                    let c = w.nonzero(&out.reg(f("c")?));
                    (
                        w.choose(&c, &out.reg(b), &out.reg(a)),
                        w.choose(&c, &out.reg(a), &out.reg(b)),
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
            (d, w.bin(op, &out.reg(d), &out.reg(s)))
        }
        "INeg" => {
            let d = f("d")?;
            (d, w.neg(&out.reg(d)))
        }
        "IAddi" | "IXori" => {
            let imm = field("imm")?;
            let d = f("d")?;
            let (op, k) = match i.name {
                "IAddi" => (add_or_sub(back), w.sext16(&imm)),
                _ => (Bin::Xor, imm),
            };
            (d, w.bin(op, &out.reg(d), &k))
        }
        "IAndx" | "IOrx" | "ISltux" | "IMac" => {
            let (d, a, b) = (f("d")?, f("a")?, f("b")?);
            let (op, into) = match i.name {
                "IAndx" => (Bin::And, Bin::Xor),
                "IOrx" => (Bin::Or, Bin::Xor),
                "ISltux" => (Bin::Ltu, Bin::Xor),
                _ => (Bin::Mul, add_or_sub(back)),
            };
            let v = w.bin(op, &out.reg(a), &out.reg(b));
            (d, w.bin(into, &out.reg(d), &v))
        }
        "ISllx" | "ISrlx" => {
            let (d, a, sh) = (f("d")?, f("a")?, field("sh")?);
            let v = w.shift(&out.reg(a), i.name == "ISllx", &sh);
            (d, w.bin(Bin::Xor, &out.reg(d), &v))
        }
        "IRotl" | "IRotr" => {
            let (d, sh) = (f("d")?, field("sh")?);
            (d, w.rotate(&out.reg(d), (i.name == "IRotl") != back, &sh))
        }
        "IExch" | "IMxor" => {
            let d = f("d")?;
            // the check before passed: an absolute address is in memory
            let (addr, rd) = (address(&out, f("a")?, usize::MAX)?, out.reg(d));
            if let Addr::Data(a) = addr {
                let put = (i.name == "IExch").then_some(&rd);
                let word = pisa_state::access(w, &mut out, &a, put);
                let v = match put {
                    Some(_) => word,
                    None => w.bin(Bin::Xor, &rd, &word),
                };
                out.regs[d as usize] = v;
                return Ok(out);
            }
            let (words, old) = match (addr, out.stack.as_mut()) {
                (Addr::Rel(k), Some(st)) => (&mut st.words, k),
                (Addr::Abs(at), _) => (&mut out.mem, at),
                (Addr::Rel(_), None) => unreachable!("a relative address needs a stack"),
                (Addr::Data(_), _) => {
                    unreachable!("an address in the program's memory returned above")
                }
            };
            let word = words.get(&old).cloned().unwrap_or(Val::C(0));
            match i.name {
                "IExch" => {
                    words.insert(old, rd);
                    (d, word)
                }
                _ => (d, w.bin(Bin::Xor, &rd, &word)),
            }
        }
        other => {
            return Err(PisaError::Unsupported {
                at: out.pc,
                what: format!("`{other}` is not a plain instruction"),
            });
        }
    };
    out.regs[d as usize] = v;
    Ok(out)
}

/// Does the step read field `f` of instruction `name` as a word, so that
/// it may be free ([`Free`])? The `XORI` and `ADDI` immediates, and the
/// shift amount `sh` of the shifts and rotations (#252).
pub(crate) fn reads_free(name: &str, f: &str) -> bool {
    match name {
        "IXori" | "IAddi" => f == "imm",
        "ISllx" | "ISrlx" | "IRotl" | "IRotr" => f == "sh",
        _ => false,
    }
}

/// One step of instruction `i` at the machine's PC, in direction `dir`
/// (`fwd` or `bwd`), in image `img` (its data words and free fields).
pub(crate) fn exec(
    w: &mut Words,
    m: Mach,
    i: &Decoded,
    dir: Dir,
    img: Image,
) -> Result<(Outcomes, Option<Mach>), PisaError> {
    let free = img.free.iter().find(|f| f.at == m.pc);
    stack_use(&m, i)?;
    if let Some(x) = free
        && !reads_free(i.name, x.field)
    {
        return Err(PisaError::Unsupported {
            at: m.pc,
            what: format!("a free field `{}` of `{}`", x.field, i.name),
        });
    }
    // the operand check comes first (`opchk`, `bopchk`)
    match pisa_state::parked_operand(&m, i, dir)? {
        Cond::K(false) => {}
        Cond::K(true) => return Ok((stop(Why::TPark), Some(m))),
        c => {
            let pre = m.clone();
            let (rest, _) = checked(w, m, i, dir, img, free)?;
            let mut out = vec![(c.clone(), Effect::Stop(Why::TPark))];
            out.extend(pisa_state::under(&c.not(), rest));
            return Ok((out, Some(pre)));
        }
    }
    checked(w, m, i, dir, img, free)
}

/// [`exec`] after the operand check.
fn checked(
    w: &mut Words,
    m: Mach,
    i: &Decoded,
    dir: Dir,
    img: Image,
    free: Option<&Free>,
) -> Result<(Outcomes, Option<Mach>), PisaError> {
    let mem = img.mem;
    if let Some(out) = control(w, &m, i, dir)? {
        return Ok((out, Some(m)));
    }
    // a plain instruction: it takes the machine (no copy of it)
    if let Some(why) = guard(&m, i, mem)? {
        return Ok((stop(why), Some(m)));
    }
    let rel = match matches!(i.name, "IExch" | "IMxor") {
        true => match address(&m, i.field("a").map_err(PisaError::Spec)?, mem)? {
            Addr::Rel(k) => Some(in_memory(&m, k, mem)),
            Addr::Abs(_) => None,
            Addr::Data(a) => {
                let data = m.data.as_ref().expect("an address in the program's memory");
                let [inside, past, between] = pisa_state::places(&a, data, mem);
                let pre = m.clone();
                let mut out = vec![(past, Effect::Stop(Why::TMem))];
                out.push((between, Effect::Stop(Why::Unmodelled)));
                out.push((inside, Effect::Run(plain(w, m, i, dir, free)?)));
                out.retain(|(c, _)| *c != Cond::K(false));
                return Ok((out, Some(pre)));
            }
        },
        false => None,
    };
    Ok(match rel {
        Some(c) => {
            let pre = m.clone();
            let run = Effect::Run(plain(w, m, i, dir, free)?);
            (split(c, run, Effect::Stop(Why::TMem)), Some(pre))
        }
        None => (one(Effect::Run(plain(w, m, i, dir, free)?)), None),
    })
}

/// The outcomes of a control instruction (a branch, `SWAPBR`, a stop or an
/// instruction that is not modelled), or `None` for a plain one.
fn control(w: &mut Words, m: &Mach, i: &Decoded, dir: Dir) -> Result<Option<Outcomes>, PisaError> {
    let f = |n: &str| i.field(n).map_err(PisaError::Spec);
    let back = dir == Dir::Backward;
    // a branch and its come-from swap roles backward
    let branch = |kind: &str| kind.starts_with("IC") == back;
    Ok(Some(match i.name {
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
                return Ok(Some(stop(Why::TZero)));
            }
            // a jump by a word that depends on the start (a link word read
            // back from the program's memory) is a run the encoding does
            // not model: no backend claim allows it (#334)
            let Val::C(v) = m.reg(d) else {
                return Ok(Some(stop(Why::Unmodelled)));
            };
            let mut out = m.clone();
            out.regs[d as usize] = Val::C(m.br);
            out.br = v;
            one(Effect::Run(out))
        }
        "IPark" | "IWake" | "IParkz" | "IWakez" | "IBurn" => {
            return pisa_state::step(m, i, dir);
        }
        "IIn" | "IOut" => {
            return Err(PisaError::Unsupported {
                at: m.pc,
                what: format!(
                    "`{}` (the input and output horizons are not modelled)",
                    i.name
                ),
            });
        }
        _ => return Ok(None),
    }))
}
