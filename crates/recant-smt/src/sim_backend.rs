//! The backend certificate by simulation, for every compiled program,
//! loops and recursion included (crate README, Simulation certificates).
//!
//! **The relation** comes from the backend's own data ([`Relation::of`]):
//! the variables' homes (`Compiled::layout`), and the asm labels of each
//! code of the program (`main`, `pI`, `pI_inv`): where each block's own
//! code starts (`recant_backend::Target::body`), the entry and exit, and
//! the call sites. The cut points are the block starts: a run of an R-MIR
//! block entered with words `w` is related to the machine at the block's
//! start with `w` in the homes, BR 0, every other register and data word 0
//! but r30, r31 and the stack, which hold what the code's entry left
//! there. Each segment is one block's body and tail and the head of the
//! block it goes to, on both sides.
//!
//! **Procedures, for every call depth.** A procedure's code is proved from
//! its entry `c + 1` with a free link `L` in r31 and a free stack base in
//! r30 (at least the frame, in memory; [`crate::pisa_stack::Stack`]); its exit
//! `e` must hold the end words, r30 back at the base, every stack word
//! above it 0, and `(c - e) - L` in r31 (R-CALL). Each call site assumes
//! this of the callee ([`crate::sim_call`]), and checks the callee's entry
//! relation (the base: `main`'s `Layout::stack_start`, or the caller's
//! base plus `regs::LINK_WORDS`); so the claim holds at every depth, by induction over the
//! run.
//!
//! **What it claims of stops.** An R-MIR run that ends, or stops with
//! `SAssert`, does so with any fuel and budget large enough; so the R-MIR
//! side is the run without fuel or budget, and a segment whose R-MIR run
//! runs out (a callee that does not end) claims nothing. PISA-T has
//! neither. A run that fills the stack stops with `TMem` (the backend
//! README's one bound); the claim allows it only at an activation's own
//! link word, at most `regs::LINK_WORDS` above its base, or in a callee.
//! This is partial correctness: of a PISA-T run whose R-MIR run does not
//! end, nothing is claimed.

use crate::backend_cert::{BackendError, image};
use crate::backend_flow_park::Parks;
use crate::backend_struct::Span;
use crate::cert::{Certificate, Claim, two_checks};
use crate::pisa::Image;
use crate::pisa_word::Words;
use crate::rmir_block::Blocks;
use crate::sim_call::Callee;
use crate::sim_jumps::{Jumps, Landings};
use crate::sim_links::Links;
use crate::sim_relation::Relation;
use crate::sim_transfer::Transfers;
use crate::smtlib::{Script, and, not};
use recant_backend::Compiled;
use recant_backend::regs::DATA_WORDS;
use recant_mir::wf::Checked;
use std::collections::{BTreeMap, BTreeSet};

/// The claim of [`backend`].
macro_rules! backend_sim_claim {
    () => {
        "For every code of the program and every block b of its R-MIR: from the machine at b's start holding b's entry words in the variables' homes (BR 0, r30, r31 and the stack as the code's entry leaves them, every other register and data word 0), the PISA-T run reaches the start of the block the R-MIR run goes to, related to its words, or the code's end (main: HALT, clean, the end words in the homes; a procedure: its return SWAPBR with r30 back, the stack 0 and (c - e) - L in r31); it stops with TCome on a CBNZ on the condition register where the R-MIR run stops with SAssert, with the words before the false assertion: each variable's word in its register, each variable in the frame its word (or that word 0 and the word in a distinct pool register); or it fills the stack (TMem at an activation's own link word, at most LINK_WORDS above its base, or in a callee). A procedure starts after its entry SWAPBR with any link L in r31 and any stack base at least the frame in r30; every call site meets the callee's entry relation (its base is main's stack start, or the caller's base plus LINK_WORDS) and assumes its exit relation."
    };
}

/// The claim of [`backend_back`].
macro_rules! backend_back_sim_claim {
    () => {
        "For every code of the program and every block b of its R-MIR: from the machine at b's start holding b's entry words in the variables' homes (as backend-sim states it), the PISA-T run backward from wherever b's forward segment ends (the start of the next block, the code's end, or a stop) reaches b's start again with exactly that machine. A call is undone by the callee's claim: at the callee's return SWAPBR the backward run must hold the machine the forward call summary put there, and it goes on from the machine at the callee's entry. As backend-sim, this is partial correctness: a call summary is the callee's backend-sim claim, which holds when the R-MIR call ends."
    };
}

/// The claim of [`backend`] for a program that uses the data memory or
/// park flags ([`crate::sim_state`]).
macro_rules! backend_sim_memory_claim {
    () => {
        "As backend-sim, with the program's memory and park flags: each block start holds a free flag per variable in its home register (a variable in the frame live; every other flag live) and a free program memory of msize words, on both sides, and a cut reached holds the R-MIR run's flags and memory too. Where the R-MIR block stops with a core stop, the PISA-T run stops at the trap that stands for it (SMem a TMem on a guard trap site's EXCH or MXOR, SParked TPark, SNull TNull, SAssert a TCome on the condition register's CBNZ) with the state before the stopping statement: each variable's word and flag in its register, each variable in the frame its word (or that word 0 and the word in a distinct pool register), and the program's memory. Each segment's premise is that its R-MIR run can reach a cut or the code's end without a stop, unless it must stop. A call site gives the callee the call's flags and memory, and the callee's exit puts its end flags and memory; a callee may stop with any core stop. Each statement's code runs as its effect, its stops included (the structural check's stop discipline, the word rules' lemmas with park flags and the memory rules' lemmas), forward and backward (backward, where the terms at a span's end do not show that it meets the span's conditions, a merged path's word in the condition register or a temporary, the span is undone under the Bool that it does, and the path arrives nowhere, which the claim does not allow, where it does not). Each branch pair's path runs as its flow lemma with park flags says, where its condition register's flag is live (the lemma: from a free flag on every register, the condition register's live, the path ends as stated with every register, flag and data word unchanged); each straight-line stretch of the call code (a call's ADDI r31s, an exit's ADDI r31 and NEG r31, a saving entry's and exit's ADDI r30, main's stack start and end) runs as its lemma with park flags says, where its register's flag is live; each call's SWAPBRs into its callee and back, each saving entry's and exit's link EXCH (or its TMem stop on a full stack) and main's HALT run as their lemmas with park flags say, where r31's (and for an EXCH r30's) flag is live. A statement's stop is a stop in its own code. No run reaches an access or a jump the encoding does not model."
    };
}

/// The claim of [`backend_back`] for a program that uses the data memory
/// or park flags.
macro_rules! backend_back_sim_memory_claim {
    () => {
        "As backend-back-sim, with the program's memory and park flags (as backend-sim states them for such a program): the PISA-T run backward from wherever b's forward segment ends reaches b's start again with exactly its machine, flags and memory included, or stops with THorizon (a backward step onto a burn statement's own BURN, here or in a callee that may burn)."
    };
}

/// The claim of [`backend_backward`] and [`backend_backward_words`] (in a
/// program of words alone, every flag live and no memory).
macro_rules! backend_sim_backward_claim {
    () => {
        "For every code of the program and every block b of the R-MIR of its inverse (the code's block b' that b mirrors): from the machine at b''s body end holding b's entry words in the variables' homes, their flags in the home registers, a free program memory of msize words (BR 0, r30, r31 and the stack as the code keeps them, every other register and data word 0, every other flag live), the PISA-T run backward reaches the body end of the block the R-MIR run of the inverse goes to, related to its words, flags and memory, or the code's start (main: past index 0, clean; a procedure: after its entry SWAPBR with r30 back, the stack 0 and (c - e) - X in r31 for the X it had at its return SWAPBR); where the inverse's run stops with a core stop, it stops at the trap that stands for it backward (SAssert a TCome on a BNZ on the condition register, SMem a TMem on a guard trap site's EXCH or MXOR, SParked TPark, SNull TNull, SHorizon THorizon) with the state before the inverse's stopping statement (as backend-sim states it), a body statement's stop in its own code; or it fills the stack. The inverse's begin block starts at the code's end: main's HALT, clean, where the forward run stops with THalt and BR 0, or a procedure's return SWAPBR with any X in r31 and any stack base at least the frame in r30 (a backward call reaches it through the call's transfer undone, which runs that SWAPBR). A backward call enters the callee at its return SWAPBR: there it meets the callee's start relation for the R-MIR call of the inverse (uncall for call) and goes on after the callee's entry SWAPBR with that call's end words, flags and memory. As backend-sim, this is partial correctness."
    };
}

/// How [`backend_backward_words`] runs.
macro_rules! backend_sim_backward_words {
    () => {
        "Every word runs by the encoding."
    };
}

/// How [`backend_backward`] runs.
macro_rules! backend_sim_backward_lemmas {
    () => {
        "Each statement's code is undone as its effect, and each branch pair's path, call code stretch, call transfer and link EXCH as its lemma says, by R-STEP from the start the hook makes of the end (the lemma takes that start to the end), under the guard that the start meets the lemma's premise; where a span's guard is false, it stops as its backward stop lemmas say (each word instance's, proved on the encoding's backward steps, and the memory and flag lemmas' backward stops), on the structural check's backward stop discipline (a stop after a later instance wrote a home with that home's word there), the case they leave being a claim that no machine takes it; where a path end's cases do not cover the machine, the other case stops with TCome at the pair's BNZ as its backward stop lemma says (proved on the encoding's backward steps); where the discipline does not take the span, or no lemma states the stop, the words run by the encoding. A program of words alone has no flags or memory: every flag is live."
    };
}

/// The `backend` simulation certificate of `p`, compiled from `main` of
/// `c`, with the relation the backend states ([`Relation::of`]).
#[doc = backend_sim_claim!()]
/// The premise, which must be `sat`, is that every segment's R-MIR run
/// can end or stop with `SAssert`.
/// Each statement's code runs as its effect, once the structural check
/// passes ([`crate::backend_struct::check`]).
/// For a program that uses the data memory or park flags:
#[doc = backend_sim_memory_claim!()]
/// The certificate's lemmas are the rule and flow lemmas the check relies
/// on, and the call code's transfer, link `EXCH` and `HALT` lemmas
/// ([`crate::backend_transfer`]).
pub fn backend(c: &Checked, p: &Compiled, name: &str) -> Result<Certificate, BackendError> {
    checked(c, p, name, Mode::Forward)
}

/// The certificate of `p` in `mode`, each statement's code run as its
/// effect (backward: undone as its effect, [`crate::sim_back`]) and each
/// path of a branch pair, its come-from's stops included, run as its
/// lemma says ([`crate::sim_jumps`]), once the structural check passes. Its lemmas are the rule and flow lemmas the
/// check relies on, in both modes.
fn checked(c: &Checked, p: &Compiled, name: &str, mode: Mode) -> Result<Certificate, BackendError> {
    let (r, (mut cert, _)) = spanned(c, p, name, mode)?;
    let lemma = |l: Result<Certificate, String>| l.map_err(BackendError::Mismatch);
    // with memory or flags, each word instance's lemma with park flags,
    // which states its words' lemma too (crate::backend_rules_park)
    match p.uses_memory() {
        false => {
            for i in &r.lemmas {
                cert.lemmas.push(lemma(crate::backend_rules::lemma(i))?);
            }
        }
        true => {
            for i in &r.parked {
                cert.lemmas
                    .push(lemma(crate::backend_rules::parked_lemma(i))?);
            }
        }
    }
    // the backward form's stops by lemma (#433): each word instance's
    // backward stop lemma (the memory and flag lemmas state their
    // backward stops already)
    if mode == Mode::Inverse && p.uses_memory() {
        for i in &r.parked {
            let back = crate::backend_rules::parked_back_lemma(i);
            if let Some(l) = back.map_err(BackendError::Mismatch)? {
                cert.lemmas.push(l);
            }
        }
    }
    for i in &r.memory {
        cert.lemmas.push(lemma(crate::backend_rules_mem::lemma(i))?);
    }
    // the call code's transfers and `main`'s `HALT` (#418), on the
    // program's own words
    let prog = &p.program.machine.prog;
    let flags = p.uses_memory().then_some(true);
    for t in crate::backend_transfer::transfers(&r.flow_placed).map_err(BackendError::Mismatch)? {
        cert.lemmas
            .push(lemma(crate::backend_transfer::lemma(prog, &t, flags))?);
    }
    let halt = Relation::of(c.module(), p)?.codes[0].exit;
    let halts = crate::backend_transfer::halt_lemma(prog, halt, p.uses_memory());
    cert.lemmas.push(lemma(halts)?);
    let t = crate::sim_transfer::transfers(&r.flow_placed, halt).map_err(BackendError::Mismatch)?;
    let mem = (p.program.machine.mem.len(), p.layout.stack_start());
    for x in &t.exchs {
        let l = crate::backend_transfer::exch_lemma(prog, *x, mem, flags);
        cert.lemmas.push(lemma(l)?);
    }
    // with memory or flags, each branch pair's lemma with park flags,
    // which states its lemma too (#386); a call's link stretches have
    // their own lemma (`backend_link::link_lemma`, #396)
    for pl in &r.flow_lemmas {
        let l = match p.uses_memory() {
            false => crate::backend_rules::flow_lemma(pl),
            true => crate::backend_rules::parked_flow_lemma(pl),
        };
        cert.lemmas.push(lemma(l)?);
    }
    // with memory or flags, each pair on a home register's parked stop
    // lemma (#784): `TPark` where its flag is not live
    if p.uses_memory() {
        let cond = p.layout.cond();
        let parks = crate::backend_flow_park::lemmas(&r.flow_placed, &r.flow_lemmas, cond);
        cert.lemmas.extend(parks.map_err(BackendError::Mismatch)?);
    }
    // the backward form's path end stops (#444): each pair's backward stop
    // lemma, with park flags in a memory program
    if mode == Mode::Inverse {
        for pl in &r.flow_lemmas {
            let back = crate::backend_flow_back::lemma(pl, p.uses_memory());
            if let Some(l) = back.map_err(BackendError::Mismatch)? {
                cert.lemmas.push(l);
            }
        }
    }
    Ok(cert)
}

/// The structural check of `p` and the certificate in `mode` with its
/// spans, with the number of span starts (backward: ends) a path reached
/// whose span did not run as its effect, so that its words ran by the
/// encoding ([`crate::sim_effect::effect`]'s `None`; sound, and counted).
fn spanned(
    c: &Checked,
    p: &Compiled,
    name: &str,
    mode: Mode,
) -> Result<(crate::backend_struct::Report, (Certificate, Fallbacks)), BackendError> {
    let r = match crate::backend_struct::check(c, p) {
        Ok(r) => r,
        Err(e) => return Err(BackendError::Mismatch(format!("structural check: {e}"))),
    };
    let rel = Relation::of(c.module(), p)?;
    let transfers = crate::sim_transfer::transfers(&r.flow_placed, rel.codes[0].exit)
        .map_err(BackendError::Mismatch)?;
    let back_stops = match mode {
        Mode::Inverse => {
            crate::backend_flow_back::by_end(&r.flow_placed).map_err(BackendError::Mismatch)?
        }
        _ => BackStops::new(),
    };
    let parks = match p.uses_memory() {
        true => crate::backend_flow_park::parks(&r.flow_placed, p.layout.cond())
            .map_err(BackendError::Mismatch)?,
        false => Parks::default(),
    };
    let flows = (
        &crate::sim_jumps::jumps(&r.flow_placed),
        &crate::sim_jumps::landings(&r.flow_placed),
        &crate::sim_links::links(&r.flow_placed),
        &transfers,
        &back_stops,
        &parks,
    );
    let inv = match mode {
        Mode::Inverse => crate::sim_inverse::inverses(p, &rel)?,
        _ => Vec::new(),
    };
    let built = build(p, &rel, (name, mode), &r.spans, flows, &inv)?;
    Ok((r, built))
}

/// What ran by the encoding in a certificate of [`fallbacks`] (sound):
/// each count is how many times a path reached that place.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Fallbacks {
    /// A span's start (backward: its end) whose span did not run as its
    /// effect, so that its words ran.
    pub spans: usize,
    /// A branch pair's path start, BR 0 (backward: a path's end), whose
    /// path did not run as its flow lemma says, so that its words ran.
    pub paths: usize,
    /// A call code's stretch start, BR 0 (backward: its end), whose
    /// stretch did not run as its lemma says, so that its words ran
    /// (#396).
    pub links: usize,
    /// A call's transfer start, BR 0 (its site, or its callee's exit
    /// inside the call), or `main`'s `HALT`, whose transfer did not run as
    /// its lemma says (backward: its end, `p + 1` or `c + 1`), so that its
    /// `SWAPBR`s (or `HALT`) ran by the encoding (#418).
    pub transfers: usize,
    /// A saving entry's or exit's link `EXCH` reached, BR 0 (backward:
    /// undone), that did not run as its lemma says, so that it ran by the
    /// encoding (#418).
    pub exchs: usize,
    /// The backward form only ([`backward_fallbacks`], #427): the ends
    /// reached that were undone as their effect or lemma says from every
    /// machine (no word ran).
    pub taken: usize,
    /// The backward form only: the ends reached that were undone as their
    /// effect or lemma says under a guard (the premise the end must meet),
    /// the words running by the encoding where it is false
    /// ([`crate::sim_undo`]).
    pub guarded: usize,
    /// The backward form only: the ends reached that were undone as their
    /// effect says under a guard, and stopped as their backward stop
    /// lemmas say where it is false, so that no word ran (#433); and the
    /// branch pairs' path ends whose cases do not cover every machine,
    /// the other case stopped as the pair's backward stop lemma says
    /// (#444).
    pub stopped: usize,
}

impl Fallbacks {
    /// `self` with the counts `n`, in the fields' order.
    pub fn with(self, n: &[usize]) -> Fallbacks {
        let at = |i: usize| n.get(i).copied().unwrap_or(0);
        Fallbacks {
            spans: self.spans + at(0),
            paths: self.paths + at(1),
            links: self.links + at(2),
            transfers: self.transfers + at(3),
            exchs: self.exchs + at(4),
            taken: self.taken + at(5),
            guarded: self.guarded + at(6),
            stopped: self.stopped + at(7),
        }
    }
}

/// How many times a path of [`backend`] (with `back`, [`backend_back`])
/// reached a span that did not run as its effect, or a branch pair's path,
/// a call code's stretch, a call's transfer, `main`'s `HALT` or a link
/// `EXCH` that did not run as its lemma says, its words running by the
/// encoding instead (sound). Over the memory programs each is 0 both ways
/// (spans #375, paths #386, stretches #396, transfers and `EXCH`s #418).
pub fn fallbacks(c: &Checked, p: &Compiled, back: bool) -> Result<Fallbacks, BackendError> {
    let mode = match back {
        false => Mode::Forward,
        true => Mode::Backward,
    };
    Ok(spanned(c, p, "fallbacks", mode)?.1.1)
}

/// [`backend`] with every word run by the encoding, no span: the audit
/// run's cross-check of the structural check.
pub fn backend_words(c: &Checked, p: &Compiled, name: &str) -> Result<Certificate, BackendError> {
    backend_with(p, &Relation::of(c.module(), p)?, name)
}

/// The certificate of [`backend`] with the relation `rel`, every word run
/// by the encoding.
pub fn backend_with(p: &Compiled, rel: &Relation, name: &str) -> Result<Certificate, BackendError> {
    let t = Transfers::default();
    let none = (
        &Jumps::new(),
        &Landings::new(),
        &Links::default(),
        &t,
        &BackStops::new(),
        &Parks::default(),
    );
    build(p, rel, (name, Mode::Forward), &BTreeMap::new(), none, &[]).map(|b| b.0)
}

/// The `backend-back` simulation certificate of `p`, compiled from `main`
/// of `c`, with the relation the backend states ([`Relation::of`]): the
/// backward run of every segment of [`backend`] undoes it.
#[doc = backend_back_sim_claim!()]
/// The premise, which must be `sat`, is that every segment's R-MIR run
/// can end or stop with `SAssert`.
/// Each statement's code is undone as its effect (condition code
/// included), by its rule instances' forward lemmas and the spec's law
/// R-STEP ([`crate::sim_back`], the argument); the branch pairs' paths,
/// from their landings and their come-froms' stops, by their flow lemmas
/// and R-STEP too ([`crate::sim_jumps`]).
/// For a program that uses the data memory or park flags:
#[doc = backend_back_sim_memory_claim!()]
pub fn backend_back(c: &Checked, p: &Compiled, name: &str) -> Result<Certificate, BackendError> {
    checked(c, p, name, Mode::Backward)
}

/// [`backend_back`] with every word run by the encoding, no span: the
/// audit run's cross-check.
pub fn backend_back_words(
    c: &Checked,
    p: &Compiled,
    name: &str,
) -> Result<Certificate, BackendError> {
    let rel = Relation::of(c.module(), p)?;
    let t = Transfers::default();
    let none = (
        &Jumps::new(),
        &Landings::new(),
        &Links::default(),
        &t,
        &BackStops::new(),
        &Parks::default(),
    );
    let mode = (name, Mode::Backward);
    build(p, &rel, mode, &BTreeMap::new(), none, &[]).map(|b| b.0)
}

/// The backward simulation form ([`crate::sim_inverse`]) of `p`, compiled
/// from `main` of `c`: its name ends with ` backward`. Each statement's
/// code is undone as its effect and the call code and branch pairs as
/// their lemmas say, from the related machine ([`crate::sim_undo`], the
/// argument), once the structural check passes; the certificate carries
/// the lemmas [`backend`] carries.
#[doc = backend_sim_backward_claim!()]
#[doc = backend_sim_backward_lemmas!()]
/// The premise, which must be `sat`, is that every segment's R-MIR run
/// can reach a cut or the code's end, or must stop.
pub fn backend_backward(
    c: &Checked,
    p: &Compiled,
    name: &str,
) -> Result<Certificate, BackendError> {
    backend_backward_within(c, p, name, BACKWARD_MAX_BYTES)
}

/// [`backend_backward`], refused by name where its query is past `max`
/// bytes.
pub fn backend_backward_within(
    c: &Checked,
    p: &Compiled,
    name: &str,
    max: usize,
) -> Result<Certificate, BackendError> {
    crate::sim_zero::refuse_backward(p, "backend_backward")?;
    let cert = checked(c, p, &format!("{name} backward"), Mode::Inverse)?;
    match cert.query.len() > max {
        true => Err(BackendError::Mismatch(format!(
            "{}: the backward form's query is {} bytes, past {max} (Z3 runs out of its memory; the words form, backend_backward_words, is about half the bytes)",
            cert.name,
            cert.query.len()
        ))),
        false => Ok(cert),
    }
}

/// The most query bytes [`backend_backward`] makes (#427): the long calls
/// with park flags (two procedures of 20000 statements) made about 61 MB
/// before the backward stops by lemma, and Z3 ran out of its 1 GB on
/// them; since #433 they make 37 MB and prove (their words form, 33 MB).
pub const BACKWARD_MAX_BYTES: usize = 40_000_000;

/// [`backend_backward`] with every word run by the encoding, no span and
/// no structural check (#418's form): the audit run's cross-check, and
/// the form a near miss that the structural check refuses is refuted by.
#[doc = backend_sim_backward_claim!()]
#[doc = backend_sim_backward_words!()]
pub fn backend_backward_words(
    c: &Checked,
    p: &Compiled,
    name: &str,
) -> Result<Certificate, BackendError> {
    crate::sim_zero::refuse_backward(p, "backend_backward")?;
    let rel = Relation::of(c.module(), p)?;
    let inv = crate::sim_inverse::inverses(p, &rel)?;
    let t = Transfers::default();
    let none = (
        &Jumps::new(),
        &Landings::new(),
        &Links::default(),
        &t,
        &BackStops::new(),
        &Parks::default(),
    );
    let mode = (format!("{name} backward"), Mode::Inverse);
    build(p, &rel, (&mode.0, mode.1), &BTreeMap::new(), none, &inv).map(|b| b.0)
}

/// What ran by the encoding in [`backend_backward`] of `p`, and what was
/// undone as an effect or lemma ([`Fallbacks::taken`],
/// [`Fallbacks::guarded`]): each count is how many times a path reached
/// that place.
pub fn backward_fallbacks(c: &Checked, p: &Compiled) -> Result<Fallbacks, BackendError> {
    crate::sim_zero::refuse_backward(p, "backend_backward")?;
    Ok(spanned(c, p, "fallbacks", Mode::Inverse)?.1.1)
}

/// The branch pairs' backward stops by path end
/// ([`crate::backend_flow_back::by_end`]).
pub(crate) type BackStops = BTreeMap<u32, Vec<crate::backend_flow_back::BackStop>>;

/// What the hook takes as its lemmas say: the branch pairs' paths (by
/// start, and by end), the call code's stretches and transfers, the path
/// ends' backward stops and the pairs' parked stops.
type Flows<'f> = (
    &'f Jumps,
    &'f Landings,
    &'f Links,
    &'f Transfers,
    &'f BackStops,
    &'f Parks,
);

/// Which claim a query states of each segment.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Mode {
    /// [`backend`]: the forward run keeps the relation.
    Forward,
    /// [`backend_back`]: the backward run undoes the forward run.
    Backward,
    /// [`backend_backward`]: the backward run against the inverse's
    /// R-MIR ([`crate::sim_inverse`]).
    Inverse,
}

/// The certificate of `p` with the relation `rel`, in `mode`.
fn build(
    p: &Compiled,
    rel: &Relation,
    (name, mode): (&str, Mode),
    spans: &BTreeMap<u32, Span>,
    (jumps, landings, links, transfers, back_stops, parks): Flows,
    inverse: &[crate::sim_inverse::Inverse],
) -> Result<(Certificate, Fallbacks), BackendError> {
    let (kind, claim, what) = match (mode, p.uses_memory()) {
        (Mode::Inverse, _) if spans.is_empty() => (
            "backend",
            Claim::BackendSim,
            concat!(
                backend_sim_backward_claim!(),
                " ",
                backend_sim_backward_words!()
            ),
        ),
        (Mode::Inverse, _) => (
            "backend",
            Claim::BackendSim,
            concat!(
                backend_sim_backward_claim!(),
                " ",
                backend_sim_backward_lemmas!()
            ),
        ),
        (Mode::Forward, false) => ("backend", Claim::BackendSim, backend_sim_claim!()),
        (Mode::Forward, true) => ("backend", Claim::BackendSim, backend_sim_memory_claim!()),
        (Mode::Backward, false) => (
            "backend-back",
            Claim::BackendBackSim,
            backend_back_sim_claim!(),
        ),
        (Mode::Backward, true) => (
            "backend-back",
            Claim::BackendBackSim,
            backend_back_sim_memory_claim!(),
        ),
    };
    let mut s = Script::new();
    let what = format!(
        "{what}{}{}",
        crate::backend_machine::assert_zero_text(p),
        crate::sim_zero::claim_text(p)
    );
    s.comment(&format!(
        "recant-smt {kind} certificate (simulation): {name}\nclaim: {what}\nthe first check-sat (every segment can run) must be sat, the second unsat"
    ));
    let img = image(p)?;
    let ranks = crate::pisa::topo_ranks(img.prog);
    let mut q = Query {
        mode,
        compiled: p,
        img,
        ranks,
        rel,
        frame: p.layout.stack_start(),
        start: p.layout.stack_start(),
        msize: p.uses_memory().then(|| p.layout.msize()),
        traps: crate::backend_machine::Traps::of(p),
        burns: crate::sim_back::burning(rel),
        burn_at: crate::backend_machine::burns(p),
        layout: p.layout,
        callees: rel
            .codes
            .iter()
            .filter_map(|c| {
                let callee = Callee {
                    target: c.target,
                    back: c.back()?,
                    exit: c.exit,
                    begin: c.begin_start()?,
                };
                // backward, a call enters its callee at the return `SWAPBR`
                let at = match mode {
                    Mode::Inverse => callee.exit,
                    _ => callee.begin,
                };
                Some((at, callee))
            })
            .collect(),
        blocks: Blocks::default(),
        inverse,
        spans,
        ends: by_end(spans)?,
        jumps,
        landings,
        back_stops,
        parks,
        links,
        transfers,
        inputs: Vec::new(),
        facts: Vec::new(),
        runs: Vec::new(),
        claims: Vec::new(),
        fell_back: std::cell::Cell::new(Fallbacks::default()),
    };
    let mut w = Words::new(&mut s);
    for (ci, code) in rel.codes.iter().enumerate() {
        q.code(&mut w, ci)?;
        crate::sim_range::inverse::claims(w.s, &mut q.claims, code, p)?;
    }
    // the stack holds what the README says: DATA_WORDS words from main's
    // stack start to the end of the memory
    if mode != Mode::Backward {
        let capacity = q.img.mem.checked_sub(q.start as usize) == Some(DATA_WORDS);
        q.claims.push(capacity.to_string());
    }
    let facts = and(&q.facts);
    let mut premises = w.s.clone();
    premises.assert_named("stack_bases", &facts);
    premises.assert_named("every_segment_can_run", &and(&q.runs));
    w.s.assert_named("stack_bases", &facts);
    w.s.assert_named("backend_differs", &not(&and(&q.claims)));
    let cert = Certificate {
        lemmas: Vec::new(),
        claim,
        name: name.to_string(),
        query: two_checks(&premises, &s),
        inputs: q.inputs,
        refine: None,
    };
    Ok((cert, q.fell_back.get()))
}

/// The query under construction.
pub(crate) struct Query<'r> {
    pub(crate) mode: Mode,
    /// The program certified (its entry-zero contract, [`crate::sim_zero`]).
    pub(crate) compiled: &'r Compiled,
    pub(crate) img: Image<'r>,
    /// Precomputed reverse-postorder ranks of `img.prog` (`pisa::topo_ranks`).
    pub(crate) ranks: Vec<u32>,
    pub(crate) rel: &'r Relation,
    /// The frame's last data word: the stack lies above it.
    pub(crate) frame: u32,
    /// `main`'s stack pointer at its calls (`Layout::stack_start`).
    pub(crate) start: u32,
    pub(crate) layout: recant_backend::regs::Layout,
    /// The program's memory size, when it uses the memory or park flags
    /// ([`crate::sim_state`]).
    pub(crate) msize: Option<u32>,
    /// The traps that stand for core stops
    /// ([`crate::backend_machine::Traps`]).
    pub(crate) traps: crate::backend_machine::Traps,
    /// The return `SWAPBR` of each code whose run may burn.
    pub(crate) burns: BTreeSet<u32>,
    /// The indices of the `BURN`s of `burn` statements' code
    /// ([`crate::backend_machine::burns`]).
    pub(crate) burn_at: BTreeSet<u32>,
    /// Each code by the index where a call enters it: after its entry
    /// `SWAPBR` (in [`Mode::Inverse`], its return `SWAPBR`).
    pub(crate) callees: BTreeMap<u32, Callee>,
    pub(crate) blocks: Blocks,
    /// In [`Mode::Inverse`], each code's inverse ([`crate::sim_inverse`]).
    pub(crate) inverse: &'r [crate::sim_inverse::Inverse],
    /// The statement spans run as their effect.
    pub(crate) spans: &'r BTreeMap<u32, Span>,
    /// The spans by their end (the backward form undoes them there).
    pub(crate) ends: BTreeMap<u32, (u32, &'r Span)>,
    /// The branch pairs' paths run as their lemmas say
    /// ([`crate::sim_jumps::jumps`]).
    pub(crate) jumps: &'r Jumps,
    /// Backward, the branch pairs' paths run from their ends
    /// ([`crate::sim_jumps::landings`]).
    pub(crate) landings: &'r Landings,
    /// Backward (the backward form), the branch pairs' path ends' stops
    /// where their cases do not cover every machine
    /// ([`crate::backend_flow_back`], #444).
    pub(crate) back_stops: &'r BackStops,
    /// The parked stops of the branch pairs on a home register
    /// ([`crate::backend_flow_park`], #784).
    pub(crate) parks: &'r Parks,
    /// The call code's stretches, run as their lemmas say
    /// ([`crate::sim_links`]).
    pub(crate) links: &'r Links,
    /// The call code's transfers, run as their lemmas say
    /// ([`crate::sim_transfer`]).
    pub(crate) transfers: &'r Transfers,
    pub(crate) inputs: Vec<String>,
    /// The stack bases' facts: at least the frame, in memory.
    pub(crate) facts: Vec<String>,
    /// For each segment: the `Bool` that its R-MIR run ends a segment.
    pub(crate) runs: Vec<String>,
    pub(crate) claims: Vec<String>,
    /// The span starts (backward: ends) reached whose span did not run
    /// as its effect, and the branch pairs' paths whose words ran
    /// ([`fallbacks`]).
    pub(crate) fell_back: std::cell::Cell<Fallbacks>,
}

/// The spans by their end, with their start: the structural check lays
/// them end to end, so one ends at each index.
fn by_end(spans: &BTreeMap<u32, Span>) -> Result<BTreeMap<u32, (u32, &Span)>, BackendError> {
    let mut out = BTreeMap::new();
    for (start, sp) in spans {
        if out.insert(sp.end, (*start, sp)).is_some() {
            return Err(BackendError::Mismatch(format!(
                "two spans end at {}",
                sp.end
            )));
        }
    }
    Ok(out)
}
