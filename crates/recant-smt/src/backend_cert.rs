//! The backend certificates: a program compiled by `recant-backend` against
//! its R-MIR source, through the PISA-T encoding ([`crate::pisa`]). The
//! program is the backend's own output, its assembled words; the claim's
//! interface is the backend's convention (crate README of recant-backend):
//! store variable i in register `recant_backend::regs::var(i)`, every other
//! register, BR and the data memory 0 at the start and at the end.
//!
//! - [`backend`]: for every store `x`, the program run forward from the
//!   machine holding `x` (PC 0) stops at a `HALT` with BR 0, the R-MIR
//!   forward run's end store in the variable registers and every other
//!   register and data word 0, when the R-MIR run ends; and stops with
//!   `TCome` on a `CBNZ` (a false assertion) when the R-MIR run stops with
//!   `SAssert`.
//! - [`backend_back`]: for every store `x`, from wherever the forward run
//!   stops, the backward run stops at the start (`TPc` before index 0)
//!   with the exact start machine: PC 0, BR 0, `x` in the variable
//!   registers, every other register and data word 0.

use crate::cert::{Certificate, Claim, two_checks};
use crate::pisa::{self, Image, Mach, Merged, PisaError, Stop, Why};
use crate::pisa_word::{Val, Words};
use crate::rmir::{self, EncodeError, Target};
use crate::smtlib::{Script, Sort, and, app, eq, lit, not};
use recant_backend::Compiled;
use recant_backend::regs::var;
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

/// The image of a compiled program; its machine must start with data
/// memory 0, as the encoding's does.
pub fn image(p: &Compiled) -> Result<Image<'_>, BackendError> {
    let m = &p.program.machine;
    match m.mem.iter().all(|w| *w == 0) && m.park.iter().all(|f| *f == 0) {
        true => Ok(Image {
            prog: &m.prog,
            mem: m.mem.len(),
        }),
        false => Err(BackendError::Mismatch(
            "the program's machine starts with data or park flags set".to_string(),
        )),
    }
}

/// The register of each store variable.
fn var_regs(p: &Compiled) -> Vec<usize> {
    (0..p.vars).map(|i| var(i).index()).collect()
}

/// The machine at `pc` holding `store` in the variable registers, every
/// other register as the program's machine starts it.
pub fn load(p: &Compiled, store: &[Val], pc: u32) -> Mach {
    let mut regs: Vec<Val> = p.program.machine.regs.iter().map(|r| Val::C(*r)).collect();
    for (r, v) in var_regs(p).into_iter().zip(store) {
        regs[r] = v.clone();
    }
    Mach::new(pc, regs)
}

/// `the merged machine is clean`: every register but the variables 0, and
/// every changed data word 0.
fn clean(p: &Compiled, m: &Merged) -> Vec<String> {
    let vars = var_regs(p);
    let zero = lit(32, 0);
    let regs = (0..32)
        .filter(|r| !vars.contains(r))
        .map(|r| eq(&m.regs[r], &zero));
    regs.chain(m.mem.values().map(|w| eq(w, &zero))).collect()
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

/// The `backend` certificate of `p`, compiled from `main` of `c`.
pub fn backend(c: &Checked, p: &Compiled, name: &str) -> Result<Certificate, BackendError> {
    if c.module().vars.len() != p.vars {
        return Err(BackendError::Mismatch(format!(
            "{name}: {} variables in R-MIR, {} in the program",
            c.module().vars.len(),
            p.vars
        )));
    }
    let mut s = Script::new();
    s.comment(&format!(
        "recant-smt backend certificate: {name}\nclaim: for every store x, the PISA-T program run forward halts with the R-MIR end store and every other register and data word 0 when the R-MIR run ends, and stops with TCome on a CBNZ when it stops with SAssert\nthe first check-sat (the R-MIR run can end) must be sat, the second unsat"
    ));
    let x = declare(&mut s, p.vars);
    let r = rmir::encode(&mut s, c, Target::Main, Dir::Forward, &x).map_err(BackendError::Rmir)?;
    let mut w = Words::new(&mut s);
    let stops = forward(&mut w, p, &x)?;
    let done: Vec<&Stop> = stops
        .iter()
        .filter(|t| t.why == Why::THalt && t.m.br == 0)
        .collect();
    let asserts: Vec<String> = stops
        .iter()
        .filter(|t| t.why == Why::TCome && t.instr == "ICbnz")
        .map(|t| t.guard.clone())
        .collect();
    let m = pisa::merged(&mut w, &done);
    let mut ends = vec![m.any.clone()];
    ends.extend(
        var_regs(p)
            .iter()
            .zip(&r.store)
            .map(|(reg, v)| eq(&m.regs[*reg], v)),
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
        claim: Claim::Backend,
        name: name.to_string(),
        query: two_checks(&premises, &s),
        inputs: x,
    })
}

/// The `backend-back` certificate of `p`.
pub fn backend_back(p: &Compiled, name: &str) -> Result<Certificate, BackendError> {
    let mut s = Script::new();
    s.comment(&format!(
        "recant-smt backend-back certificate: {name}\nclaim: for every store x, the PISA-T program run backward from wherever its forward run from x stops ends at the start machine: PC 0, BR 0, x in the variable registers, every other register and data word 0\nthe first check-sat (the forward run stops) must be sat, the second unsat"
    ));
    let x = declare(&mut s, p.vars);
    let mut w = Words::new(&mut s);
    let fwd = forward(&mut w, p, &x)?;
    let starts = fwd.iter().map(|t| (t.guard.clone(), t.m.clone())).collect();
    let all = pisa::merged(&mut w, &fwd.iter().collect::<Vec<_>>()).any;
    let back = pisa::run(&mut w, image(p)?, Dir::Backward, starts).map_err(BackendError::Pisa)?;
    let done: Vec<&Stop> = back
        .iter()
        .filter(|t| t.why == Why::TPc && t.m.pc == 0 && t.m.br == 0)
        .collect();
    let m = pisa::merged(&mut w, &done);
    let mut claim = vec![m.any.clone()];
    claim.extend(
        var_regs(p)
            .iter()
            .zip(&x)
            .map(|(reg, v)| eq(&m.regs[*reg], v)),
    );
    claim.extend(clean(p, &m));
    let mut premises = s.clone();
    premises.assert_named("forward_run_stops", &all);
    s.assert_named("back_run_differs", &not(&and(&claim)));
    Ok(Certificate {
        claim: Claim::BackendBack,
        name: name.to_string(),
        query: two_checks(&premises, &s),
        inputs: x,
    })
}

/// `a ⇒ b`.
fn implies(a: &str, b: &str) -> String {
    app("=>", &[a, b])
}
