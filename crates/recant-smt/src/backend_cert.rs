//! The backend certificates: a program compiled by `recant-backend` against
//! its R-MIR source, through the PISA-T encoding ([`crate::pisa`]). The
//! program is the backend's own output, its assembled words; the claim's
//! interface is the backend's convention (crate README of recant-backend):
//! store variable i in its home `Compiled::layout.home(i)` (a register, or a
//! data word of the frame when the backend spills), every other register,
//! BR and every other data word 0 at the start and at the end; the end of a
//! forward run is `main`'s `HALT` (the index `Compiled::load` starts a
//! backward run at) and a false assertion is a `TCome` on a `CBNZ` on the
//! condition register (`regs::Layout::cond`), as `recant_backend::exec`
//! reads them. Each claim is stated once, in [`backend`] and
//! [`backend_back`]; the same text heads each query.

use crate::cert::{Certificate, Claim, two_checks};
use crate::pisa::{self, Image, Mach, PisaError, Stop, Why};
use crate::pisa_merge::{Merged, merged};
use crate::pisa_word::{Val, Words};
use crate::rmir::{self, EncodeError, Target};
use crate::smtlib::{Script, Sort, and, app, eq, lit, not};
use recant_backend::Compiled;
use recant_backend::regs::Home;
use recant_emu::isa::Reg;
use recant_emu::machine::Dir as EmuDir;
use recant_mir::ir::Dir;
use recant_mir::wf::Checked;
use std::fmt;

/// Why a backend certificate is not made.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum BackendError {
    /// The R-MIR side is refused (a loop, recursion).
    Rmir(EncodeError),
    /// The PISA-T side is refused.
    Pisa(PisaError),
    /// The program and the module do not fit together.
    Mismatch(String),
}

impl fmt::Display for BackendError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            BackendError::Rmir(e) => write!(f, "R-MIR: {e}"),
            BackendError::Pisa(e) => write!(f, "PISA-T: {e}"),
            BackendError::Mismatch(m) => f.write_str(m),
        }
    }
}

impl std::error::Error for BackendError {}

/// The claim of [`backend`].
macro_rules! backend_claim {
    () => {
        "For every store x, the PISA-T program run forward from the machine holding x in the variables' homes (PC 0) stops at main's HALT with BR 0, the R-MIR forward run's end store in the variables' homes and every other register and data word 0, when the R-MIR run ends; and stops with TCome on a CBNZ on the condition register (a false assertion) when the R-MIR run stops with SAssert."
    };
}

/// The claim of [`backend_back`].
macro_rules! backend_back_claim {
    () => {
        "For every store x, the PISA-T program run backward from wherever its forward run from x stops ends at the start (TPc before index 0) with the exact start machine: PC 0, BR 0, x in the variables' homes, every other register and data word 0."
    };
}

/// The image of a compiled program. A program that uses the data memory
/// or park flags is refused ([`recant_backend::MEMORY_REFUSED`]). Its
/// machine must be the one the encoding models: 32 registers and park flags, the registers, the flags
/// and the data memory 0, no input or output, PC 0, BR 0, forward.
pub fn image(p: &Compiled) -> Result<Image<'_>, BackendError> {
    if p.uses_memory() {
        return Err(BackendError::Mismatch(
            recant_backend::MEMORY_REFUSED.into(),
        ));
    }
    let m = &p.program.machine;
    let modelled = m.regs.len() == 32
        && m.park.len() == 32
        && m.regs.iter().all(|r| *r == 0)
        && m.park.iter().all(|f| *f == 0)
        && m.mem.iter().all(|w| *w == 0)
        && m.input.is_empty()
        && m.output.is_empty()
        && (m.pc, m.br, m.dir) == (0, 0, EmuDir::Forward);
    match modelled {
        true => Ok(Image {
            prog: &m.prog,
            mem: m.mem.len(),
            free: &[],
        }),
        false => Err(BackendError::Mismatch(
            "the program's machine is not the one the encoding models (32 registers, registers, park flags and data 0, no input or output, PC 0, BR 0, forward)".to_string(),
        )),
    }
}

/// The index of `main`'s `HALT`: where the backend starts a backward run.
fn halt(p: &Compiled) -> u32 {
    p.load(&vec![0; p.layout.vars()], EmuDir::Backward).pc
}

/// The condition register, whose `CBNZ` checks an assertion.
fn cond(p: &Compiled) -> u32 {
    p.layout.cond().bits()
}

/// The home of each store variable.
fn homes(p: &Compiled) -> Vec<Home> {
    (0..p.layout.vars()).map(|i| p.layout.home(i)).collect()
}

/// The machine at `pc` holding `store` in the variables' homes, every
/// other register as the program's machine starts it, every other data
/// word 0.
pub fn load(p: &Compiled, store: &[Val], pc: u32) -> Mach {
    let regs: Vec<Val> = p.program.machine.regs.iter().map(|r| Val::C(*r)).collect();
    let mut m = Mach::new(pc, regs);
    for (h, v) in homes(p).into_iter().zip(store) {
        match h {
            Home::Reg(r) => m.regs[r.index()] = v.clone(),
            Home::Word(a) => _ = m.mem.insert(a, v.clone()),
        }
    }
    m
}

/// The term of the merged machine's home `h`.
fn at_home(m: &Merged, h: Home) -> String {
    match h {
        Home::Reg(r) => m.regs[r.index()].clone(),
        Home::Word(a) => m.mem.get(&a).cloned().unwrap_or_else(|| lit(32, 0)),
    }
}

/// `the merged machine is clean`: every register and every changed data
/// word but the variables' homes 0.
fn clean(p: &Compiled, m: &Merged) -> Vec<String> {
    let homes = homes(p);
    let zero = lit(32, 0);
    let regs = (0..32)
        .filter(|r| {
            !homes
                .iter()
                .any(|h| *h == Home::Reg(Reg::from_bits(*r as u32)))
        })
        .map(|r| eq(&m.regs[r], &zero));
    let words = m
        .mem
        .iter()
        .filter(|(a, _)| !homes.contains(&Home::Word(**a)))
        .map(|(_, w)| eq(w, &zero));
    regs.chain(words).collect()
}

/// The forward run of `p` from the store `x`.
fn forward(w: &mut Words, p: &Compiled, x: &[String]) -> Result<Vec<Stop>, BackendError> {
    let store: Vec<Val> = x.iter().map(|n| Val::T(n.clone())).collect();
    let start = load(p, &store, 0);
    let img = image(p)?;
    pisa::run(w, img, Dir::Forward, vec![("true".to_string(), start)]).map_err(BackendError::Pisa)
}

fn declare(s: &mut Script, n: usize) -> Vec<String> {
    (0..n)
        .map(|i| s.declare(&format!("x{i}"), Sort::Bv(32)))
        .collect()
}

/// The forward stops at `main`'s `HALT` with BR 0.
fn halted<'a>(p: &Compiled, stops: &'a [Stop]) -> Vec<&'a Stop> {
    let at = halt(p);
    stops
        .iter()
        .filter(|t| t.why == Why::THalt && t.m.pc == at && t.m.br == 0)
        .collect()
}

/// The `backend` certificate of `p`, compiled from `main` of `c`.
#[doc = backend_claim!()]
/// The premise, which must be `sat`, is that the R-MIR run can end.
pub fn backend(c: &Checked, p: &Compiled, name: &str) -> Result<Certificate, BackendError> {
    image(p)?;
    if c.module().vars.len() != p.layout.vars() {
        return Err(BackendError::Mismatch(format!(
            "{name}: {} variables in R-MIR, {} in the program",
            c.module().vars.len(),
            p.layout.vars()
        )));
    }
    let mut s = Script::new();
    s.comment(&format!(
        "recant-smt backend certificate: {name}\nclaim: {}\nthe first check-sat (the R-MIR run can end) must be sat, the second unsat",
        backend_claim!()
    ));
    let x = declare(&mut s, p.layout.vars());
    let r = rmir::encode(&mut s, c, Target::Main, Dir::Forward, &x).map_err(BackendError::Rmir)?;
    let mut w = Words::new(&mut s);
    let stops = forward(&mut w, p, &x)?;
    let done = halted(p, &stops);
    let cond = cond(p);
    let asserts: Vec<String> = stops
        .iter()
        .filter(|t| t.why == Why::TCome && t.instr.name == "ICbnz")
        .filter(|t| t.instr.field("s") == Ok(cond))
        .map(|t| t.guard.clone())
        .collect();
    let m = merged(&mut w, &done);
    let mut ends = vec![m.any.clone()];
    ends.extend(
        homes(p)
            .into_iter()
            .zip(&r.store)
            .map(|(h, v)| eq(&at_home(&m, h), v)),
    );
    ends.extend(clean(p, &m));
    let claim = and(&[
        implies(&r.ok, &and(&ends)),
        implies(&not(&r.ok), &crate::smtlib::or(&asserts)),
    ]);
    let mut premises = s.clone();
    premises.assert_named("rmir_run_can_end", &r.ok);
    s.assert_named("backend_differs", &not(&claim));
    Ok(Certificate {
        lemmas: Vec::new(),
        claim: Claim::Backend,
        name: name.to_string(),
        query: two_checks(&premises, &s),
        inputs: x,
        refine: None,
    })
}

/// The `backend-back` certificate of `p`.
#[doc = backend_back_claim!()]
/// The premise, which must be `sat`, is that the forward run can halt.
pub fn backend_back(p: &Compiled, name: &str) -> Result<Certificate, BackendError> {
    let mut s = Script::new();
    s.comment(&format!(
        "recant-smt backend-back certificate: {name}\nclaim: {}\nthe first check-sat (the forward run can halt) must be sat, the second unsat",
        backend_back_claim!()
    ));
    let x = declare(&mut s, p.layout.vars());
    let mut w = Words::new(&mut s);
    let fwd = forward(&mut w, p, &x)?;
    let starts = fwd.iter().map(|t| (t.guard.clone(), t.m.clone())).collect();
    let can_halt = merged(&mut w, &halted(p, &fwd)).any;
    let back = pisa::run(&mut w, image(p)?, Dir::Backward, starts).map_err(BackendError::Pisa)?;
    let done: Vec<&Stop> = back
        .iter()
        .filter(|t| t.why == Why::TPc && t.m.pc == 0 && t.m.br == 0)
        .collect();
    let m = merged(&mut w, &done);
    let mut claim = vec![m.any.clone()];
    claim.extend(
        homes(p)
            .into_iter()
            .zip(&x)
            .map(|(h, v)| eq(&at_home(&m, h), v)),
    );
    claim.extend(clean(p, &m));
    let mut premises = s.clone();
    premises.assert_named("forward_run_can_halt", &can_halt);
    s.assert_named("back_run_differs", &not(&and(&claim)));
    Ok(Certificate {
        lemmas: Vec::new(),
        claim: Claim::BackendBack,
        name: name.to_string(),
        query: two_checks(&premises, &s),
        inputs: x,
        refine: None,
    })
}

/// `a ⇒ b`.
fn implies(a: &str, b: &str) -> String {
    app("=>", &[a, b])
}
