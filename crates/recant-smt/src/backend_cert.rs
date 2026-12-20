//! The backend certificates: a program compiled by `recant-backend` against
//! its R-MIR source, through the PISA-T encoding ([`crate::pisa`]). The
//! program is the backend's own output, its assembled words; the claim's
//! interface is the backend's convention (crate README of recant-backend):
//! store variable i in its home `Compiled::layout.home(i)` (a register, or a
//! data word of the frame when the backend spills), every other register,
//! BR and every other data word 0 at the start and at the end; the end of a
//! forward run is `main`'s `HALT` (the index `Compiled::load` starts a
//! backward run at) and a false assertion is a `TCome` on a `CBNZ` on the
//! condition register (`regs::Layout::cond`) or on an `AssertZero`'s
//! `CBRA` (`Compiled::assert_traps`, #2110), as `recant_backend::exec`
//! reads them. Each claim is stated once, in [`backend`] and
//! [`backend_back`]; the same text heads each query.

use crate::backend_machine as bm;
use crate::cert::{Certificate, Claim, two_checks};
use crate::machine::{self, Mem};
use crate::pisa::{self, Image, Mach, PisaError, Stop, Why};
use crate::pisa_merge::{Merged, merged};
use crate::pisa_state::Data;
use crate::pisa_word::{Val, Words};
use crate::rmir::{self, EncodeError, Target};
use crate::rmir_block::Site;
use crate::smtlib::{Script, Sort, and, app, eq, lit, not, or};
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

/// The claim of [`backend`] for a program that uses the data memory or
/// park flags.
macro_rules! backend_memory_claim {
    () => {
        "For every store x and program memory m0 (its msize words), the PISA-T program run forward from the machine holding x in the variables' homes, m0 in data words 0 .. msize and every park flag live (PC 0) stops at main's HALT with BR 0, the R-MIR forward run's end store in the variables' homes, its end park flags in their home registers (every other flag live, and a variable in the frame live), its end memory in data words 0 .. msize and every other register and data word 0, when the R-MIR run (from x, m0, every flag live) ends; and when it stops, stops with the trap that stands for its stop: SAssert a TCome on a CBNZ on the condition register, SMem a TMem on a guard trap site's EXCH or MXOR (by position), SParked TPark, SNull TNull, SHorizon THorizon. There it holds the state before the R-MIR run's stopping statement (in a callee, the callee's statement; for a join's false assertion, at that join's own come-from): each variable's word and flag in its register; each variable in the frame its word (or that word 0 and the word in a distinct pool register); and the program's memory. No run reaches an access the encoding does not model."
    };
}

/// The claim of [`backend_backward`].
macro_rules! backend_backward_claim {
    () => {
        "For every store x and program memory m0, the PISA-T program run backward from main's HALT (the index recant_backend::exec starts a backward run at) with x in the variables' homes, m0 in data words 0 .. msize and every flag live stops at the start (TPc before index 0) with BR 0, the R-MIR backward run's end store in the homes, its end flags in their home registers (every other flag live), its end memory in data words 0 .. msize and every other register and data word 0, when the R-MIR backward run of main (from x, m0, every flag live) ends; and when it stops, stops with the trap that stands for its stop: SAssert a TCome on a BNZ on the condition register, SMem a TMem on a guard trap site's EXCH or MXOR (by position), SParked TPark, SNull TNull, SHorizon THorizon. There it holds the state before the R-MIR backward run's stopping statement (in a callee, the callee's statement; for a join's false assertion, at that join's own come-from): each variable's word and flag in its register; each variable in the frame its word (or that word 0 and the word in a distinct pool register); and the program's memory. No run reaches an access the encoding does not model."
    };
}

/// The claim of [`backend_back`] for a program that uses the data memory
/// or park flags.
macro_rules! backend_back_memory_claim {
    () => {
        "For every store x and program memory m0, the PISA-T program run backward from wherever its forward run from x, m0 and every flag live stops either ends at the start (TPc before index 0) with the exact start machine: PC 0, BR 0, x in the variables' homes, m0 in data words 0 .. msize, every flag live, every other register and data word 0; or stops with THorizon at a burn statement's own BURN (a backward step onto it: the forward run burned)."
    };
}

/// The claim of [`backend`].
macro_rules! backend_claim {
    () => {
        "For every store x, the PISA-T program run forward from the machine holding x in the variables' homes (PC 0) stops at main's HALT with BR 0, the R-MIR forward run's end store in the variables' homes and every other register and data word 0, when the R-MIR run ends; and stops with TCome on a CBNZ on the condition register (a false assertion) when the R-MIR run stops with SAssert. Where its first stop is a join's false assertion (in a callee, the callee's join), the PISA-T run stops at that join's own come-from, holding each variable's word as it was before the join in its home (each variable in the frame: in its frame word, or that word 0 and the word in a distinct pool register)."
    };
}

/// The claim of [`backend_back`].
macro_rules! backend_back_claim {
    () => {
        "For every store x, the PISA-T program run backward from wherever its forward run from x stops ends at the start (TPc before index 0) with the exact start machine: PC 0, BR 0, x in the variables' homes, every other register and data word 0."
    };
}

/// The image of a compiled program. Its machine must be the one the
/// encoding models: 32 registers and park flags, the registers, the flags
/// and the data memory 0, no input or output, PC 0, BR 0, forward; and no
/// variable's home in the program's memory.
pub fn image(p: &Compiled) -> Result<Image<'_>, BackendError> {
    bm::homes_outside(p).map_err(BackendError::Mismatch)?;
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

/// The forward run of `p` from the store `x` and the program memory
/// `data`.
fn forward(
    w: &mut Words,
    p: &Compiled,
    x: &[String],
    data: &Option<Data>,
) -> Result<(Vec<Stop>, Vec<String>), BackendError> {
    let store: Vec<Val> = x.iter().map(|n| Val::T(n.clone())).collect();
    let mut start = load(p, &store, 0);
    start.data = data.clone();
    let img = image(p)?;
    let ends = pisa::run_ends(w, img, Dir::Forward, vec![("true".to_string(), start)])
        .map_err(BackendError::Pisa)?;
    Ok((ends.stops, ends.branches))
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
    backend_cases(c, p, name).map(|(cert, _)| cert)
}

/// [`backend`] together with the first branch guard of each side's run
/// (R-MIR then PISA-T, deduplicated) for [`crate::cert_split::Parts::by_cases`].
pub fn backend_cases(
    c: &Checked,
    p: &Compiled,
    name: &str,
) -> Result<(Certificate, Vec<String>), BackendError> {
    image(p)?;
    if c.module().vars.len() != p.layout.vars() {
        return Err(BackendError::Mismatch(format!(
            "{name}: {} variables in R-MIR, {} in the program",
            c.module().vars.len(),
            p.layout.vars()
        )));
    }
    if p.uses_memory() {
        return backend_memory(c, p, name, Dir::Forward).map(|cert| (cert, Vec::new()));
    }
    let mut s = Script::new();
    s.comment(&format!(
        "recant-smt backend certificate: {name}\nclaim: {}{}{}\nthe first check-sat (the R-MIR run can end) must be sat, the second unsat",
        backend_claim!(),
        bm::assert_zero_text(p),
        crate::sim_zero::claim_text(p)
    ));
    let x = declare(&mut s, p.layout.vars());
    if let Some(z) = crate::sim_zero::premise(p, &x) {
        s.assert_named("entry_zero", &z);
    }
    let r = rmir::encode(&mut s, c, Target::Main, Dir::Forward, &x).map_err(BackendError::Rmir)?;
    let mut w = Words::new(&mut s);
    let (stops, fwd_branches) = forward(&mut w, p, &x, &None)?;
    let mut cases = Vec::new();
    for b in r.branches.first().into_iter().chain(fwd_branches.first()) {
        if !cases.contains(b) {
            cases.push(b.clone());
        }
    }
    let done = halted(p, &stops);
    let traps = bm::Traps::of(p);
    let asserts: Vec<String> = stops
        .iter()
        .filter(|t| traps.matches(t, Dir::Forward, machine::Code::Assert))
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
    let mut claim = vec![
        implies(&r.ok, &and(&ends)),
        implies(&not(&r.ok), &crate::smtlib::or(&asserts)),
    ];
    // the state at an `SAssert` stop, at its join's own come-from (#375)
    claim.extend(at_sites(&mut w, p, (&stops, Dir::Forward), &r.sites)?);
    let claim = and(&claim);
    let mut premises = s.clone();
    premises.assert_named("rmir_run_can_end", &r.ok);
    s.assert_named("backend_differs", &not(&claim));
    Ok((
        Certificate {
            lemmas: Vec::new(),
            claim: Claim::Backend,
            name: name.to_string(),
            query: two_checks(&premises, &s),
            inputs: x,
            refine: None,
        },
        cases,
    ))
}

/// The `backend` certificate of `p`, which uses the data memory or park
/// flags ([`backend`]).
#[doc = backend_memory_claim!()]
/// The premise, which must be `sat`, is that the R-MIR run can end or
/// stop with a core stop (with `msize` 0, every run of a memory access
/// stops with `SMem`).
fn backend_memory(
    c: &Checked,
    p: &Compiled,
    name: &str,
    dir: Dir,
) -> Result<Certificate, BackendError> {
    image(p)?;
    let mut s = Script::new();
    let claim = match dir {
        Dir::Forward => backend_memory_claim!(),
        Dir::Backward => backend_backward_claim!(),
    };
    s.comment(&format!(
        "recant-smt backend certificate: {name}\nclaim: {claim}{}{}\nthe first check-sat (the R-MIR run can end or stop) must be sat, the second unsat",
        bm::assert_zero_text(p),
        crate::sim_zero::claim_text(p)
    ));
    let x = declare(&mut s, p.layout.vars());
    // forward only: the backward form refuses a contract (`backend_backward`)
    if let (Dir::Forward, Some(z)) = (dir, crate::sim_zero::premise(p, &x)) {
        s.assert_named("entry_zero", &z);
    }
    let data = bm::start(&mut s, p);
    let mem = data.as_ref().map(|d| Mem {
        array: d.array.clone(),
        size: lit(32, u64::from(d.size)),
    });
    let start = rmir::Start {
        words: x.clone(),
        parks: vec![machine::live(); x.len()],
        mem: mem.expect("a program that uses the memory has one"),
    };
    let r =
        rmir::encode_machine(&mut s, c, Target::Main, dir, &start).map_err(BackendError::Rmir)?;
    let mut w = Words::new(&mut s);
    let (stops, done) = match dir {
        Dir::Forward => {
            let (stops, _) = forward(&mut w, p, &x, &data)?;
            let done = halted(p, &stops).into_iter().cloned().collect::<Vec<_>>();
            (stops, done)
        }
        Dir::Backward => {
            let store: Vec<Val> = x.iter().map(|n| Val::T(n.clone())).collect();
            let mut m = load(p, &store, halt(p));
            m.data = data.clone();
            let stops = pisa::run(&mut w, image(p)?, dir, vec![("true".to_string(), m)])
                .map_err(BackendError::Pisa)?;
            let done = stops
                .iter()
                .filter(|t| t.why == Why::TPc && t.m.pc == 0 && t.m.br == 0)
                .cloned()
                .collect();
            (stops, done)
        }
    };
    let m = merged(&mut w, &done.iter().collect::<Vec<_>>());
    let mut ends = vec![m.any.clone()];
    ends.extend(
        homes(p)
            .into_iter()
            .zip(&r.store)
            .map(|(h, v)| eq(&at_home(&m, h), v)),
    );
    ends.extend(clean(p, &m));
    ends.extend(bm::flags(p, &m, &r.parks));
    ends.extend(bm::memory(&m, &r.mem));
    let stopped = bm::stopped(p, &stops, dir, &r.stop);
    let mut claim = vec![implies(&r.ok, &and(&ends)), implies(&not(&r.ok), &stopped)];
    claim.extend(at_sites(&mut w, p, (&stops, dir), &r.sites)?);
    let claim = and(&claim);
    let mut premises = s.clone();
    let codes: Vec<String> = machine::Code::ALL
        .iter()
        .filter(|c| **c != machine::Code::Fuel)
        .map(|c| eq(&r.stop, &c.lit()))
        .collect();
    let stops = and(&[not(&r.ok), or(&codes)]);
    premises.assert_named("rmir_run_can_end_or_stop", &or(&[r.ok.clone(), stops]));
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

/// The `backend` certificate of `p`, compiled from `main` of `c`, in the
/// backward direction: the code run backward from `main`'s `HALT` against
/// the R-MIR backward run of `main`, for a program that uses the data
/// memory or park flags (others are refused: their backward runs are the
/// `invert` and `backend` certificates' business). Its name ends with
/// ` backward`.
#[doc = backend_backward_claim!()]
/// The premise, which must be `sat`, is that the R-MIR backward run can
/// end or stop with a core stop.
pub fn backend_backward(
    c: &Checked,
    p: &Compiled,
    name: &str,
) -> Result<Certificate, BackendError> {
    crate::sim_zero::refuse_backward(p, "backend_backward")?;
    if !p.uses_memory() {
        return Err(BackendError::Mismatch(format!(
            "{name}: the backward backend certificate is made for a program that uses the data memory or park flags"
        )));
    }
    backend_memory(c, p, &format!("{name} backward"), Dir::Backward)
}

/// The `backend-back` certificate of `p`.
#[doc = backend_back_claim!()]
/// The premise, which must be `sat`, is that the forward run can halt.
/// For a program that uses the data memory or park flags:
#[doc = backend_back_memory_claim!()]
/// Its premise is that the forward run can halt or stop as a core stop.
pub fn backend_back(p: &Compiled, name: &str) -> Result<Certificate, BackendError> {
    backend_back_cases(p, name).map(|(cert, _)| cert)
}

/// [`backend_back`] together with the first branch guard of the forward
/// PISA-T run for [`crate::cert_split::Parts::by_cases`].
pub fn backend_back_cases(
    p: &Compiled,
    name: &str,
) -> Result<(Certificate, Vec<String>), BackendError> {
    if p.uses_memory() {
        return backend_back_memory(p, name).map(|cert| (cert, Vec::new()));
    }
    let mut s = Script::new();
    s.comment(&format!(
        "recant-smt backend-back certificate: {name}\nclaim: {}{}\nthe first check-sat (the forward run can halt) must be sat, the second unsat",
        backend_back_claim!(),
        crate::sim_zero::claim_text(p)
    ));
    let x = declare(&mut s, p.layout.vars());
    if let Some(z) = crate::sim_zero::premise(p, &x) {
        s.assert_named("entry_zero", &z);
    }
    let mut w = Words::new(&mut s);
    let (fwd, fwd_branches) = forward(&mut w, p, &x, &None)?;
    let cases = fwd_branches.first().cloned().into_iter().collect();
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
    Ok((
        Certificate {
            lemmas: Vec::new(),
            claim: Claim::BackendBack,
            name: name.to_string(),
            query: two_checks(&premises, &s),
            inputs: x,
            refine: None,
        },
        cases,
    ))
}

/// [`backend_back`] of a program that uses the data memory or park flags.
fn backend_back_memory(p: &Compiled, name: &str) -> Result<Certificate, BackendError> {
    let mut s = Script::new();
    s.comment(&format!(
        "recant-smt backend-back certificate: {name}\nclaim: {}{}{}\nthe first check-sat (the forward run can halt or stop as a core stop) must be sat, the second unsat",
        backend_back_memory_claim!(),
        bm::assert_zero_text(p),
        crate::sim_zero::claim_text(p)
    ));
    let x = declare(&mut s, p.layout.vars());
    if let Some(z) = crate::sim_zero::premise(p, &x) {
        s.assert_named("entry_zero", &z);
    }
    let data = bm::start(&mut s, p);
    let mut w = Words::new(&mut s);
    let (fwd, _) = forward(&mut w, p, &x, &data)?;
    let starts = fwd.iter().map(|t| (t.guard.clone(), t.m.clone())).collect();
    let traps = bm::Traps::of(p);
    let core = |t: &&Stop| {
        machine::Code::ALL
            .iter()
            .any(|c| traps.matches(t, Dir::Forward, *c))
    };
    let mut can: Vec<String> = fwd.iter().filter(core).map(|t| t.guard.clone()).collect();
    can.push(merged(&mut w, &halted(p, &fwd)).any);
    let back = pisa::run(&mut w, image(p)?, Dir::Backward, starts).map_err(BackendError::Pisa)?;
    let done: Vec<&Stop> = back
        .iter()
        .filter(|t| t.why == Why::TPc && t.m.pc == 0 && t.m.br == 0)
        .collect();
    // only at a `burn` statement's own `BURN` (`bm::burns`)
    let burns = bm::burns(p);
    let horizons: Vec<String> = back
        .iter()
        .filter(|t| t.why == Why::THorizon && burns.contains(&t.m.next(Dir::Backward)))
        .map(|t| t.guard.clone())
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
    claim.extend(bm::flags(p, &m, &vec![machine::live(); x.len()]));
    claim.extend(bm::memory(&m, &data.map(|d| d.array)));
    let claim = or(&[or(&horizons), and(&claim)]);
    let mut premises = s.clone();
    premises.assert_named("forward_run_can_halt_or_stop", &or(&can));
    s.assert_named("back_run_differs", &not(&claim));
    Ok(Certificate {
        lemmas: Vec::new(),
        claim: Claim::BackendBack,
        name: name.to_string(),
        query: two_checks(&premises, &s),
        inputs: x,
        refine: None,
    })
}

/// The claims on the state at a stop: where the R-MIR run's first stop
/// is the site `k` (`sites[k].when`, and no earlier site's), the PISA-T
/// run in direction `dir` stops at a trap that stands for its code, with
/// the state before its statement ([`bm::stops_as`]).
fn at_sites(
    w: &mut Words,
    p: &Compiled,
    (stops, dir): (&[Stop], Dir),
    sites: &[Site],
) -> Result<Vec<String>, BackendError> {
    let (homes, traps) = (homes(p), bm::Traps::of(p));
    let stops: Vec<&Stop> = stops.iter().collect();
    let mut none = "true".to_string();
    let mut out = Vec::new();
    for (k, site) in sites.iter().enumerate() {
        let first = match none.as_str() {
            "true" => site.when.clone(),
            _ => and(&[none.clone(), site.when.clone()]),
        };
        let how = (&traps, dir);
        let join = site.join.as_ref().map(|j| bm::come_froms(p, j, dir));
        let join = join.transpose()?;
        let at = (site.code.as_str(), &site.before);
        let holds = bm::stops_as(w.s, &homes, how, &stops, at, join.as_deref())?;
        out.push(implies(&first, &holds));
        if k + 1 < sites.len() {
            none = w.s.define("n", Sort::Bool, &and(&[none, not(&site.when)]));
        }
    }
    Ok(out)
}

/// `a ⇒ b`.
fn implies(a: &str, b: &str) -> String {
    app("=>", &[a, b])
}
