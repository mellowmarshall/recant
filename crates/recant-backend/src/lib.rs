#![doc = include_str!("../README.md")]

pub mod cancel;
pub mod emitted;
pub mod exec;
pub mod far;
pub mod flow;
pub mod long;
pub mod op;
pub mod ranges;
pub mod regs;
pub mod rules;
pub mod scratch;
pub mod select;
pub mod size;
pub mod spill;
pub mod worst;
pub mod zeros;

use recant_emu::asm::{Program, assemble};
use recant_mir::invert;
use recant_mir::ir::{Dir, Instr, Module, Proc};
use recant_mir::wf::Checked;
use regs::{Layout, MAX_RESIDENT, MAX_VARS};
use std::borrow::Cow;
use std::fmt;

/// Why a module does not compile.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Error {
    /// More store variables than fit in registers and the frame
    /// ([`regs::MAX_VARS`]).
    TooManyVariables {
        /// The number of variables.
        vars: usize,
    },
    /// The temporaries do not fit: in a registers-only layout, an
    /// expression needs more than the registers left after the variables
    /// and the condition register (then `compile` spills); in a spilled
    /// layout, the frame's variable words and temporary slots pass
    /// [`regs::MAX_FRAME`].
    TooManyTemporaries {
        /// The number of variables.
        vars: usize,
        /// The temporaries (registers-only) or temporary slots (spilled)
        /// the code needs.
        need: u32,
    },
    /// A link or call passes the store in another order than the variable
    /// registers hold it (a well-formed module may; the lowering and the
    /// inversion never do).
    OutOfOrder {
        /// The procedure's asm prefix.
        proc: String,
    },
    /// The program is too long for an offset field: a call or return
    /// offset (`ADDI r31`, a signed 16-bit immediate) or a `BRA`/`CBRA`
    /// offset (26 bits) does not fit. (A `BNZ`/`CBNZ` pair that does not
    /// fit takes the far form, [`far`].)
    TooFar {
        /// What does not fit.
        msg: String,
    },
    /// The program's data memory and the frame together pass
    /// [`regs::MAX_BASE`] words.
    TooMuchMemory {
        /// The program's memory.
        msize: u32,
        /// The frame's words.
        frame: u32,
    },
    /// An instruction the backend has no rule for (crate README, What is
    /// refused).
    Unsupported {
        /// The procedure's asm prefix.
        proc: String,
        /// The instruction's word.
        what: &'static str,
    },
}

impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Error::TooManyVariables { vars } => write!(
                f,
                "{vars} variables: at most {MAX_VARS} fit in registers and the frame"
            ),
            Error::TooManyTemporaries { vars, need } => write!(
                f,
                "with {vars} variables, the code needs {need} temporaries (registers-only) or temporary slots (spilled), more than fit"
            ),
            Error::OutOfOrder { proc } => write!(
                f,
                "{proc}: a link or call passes the store out of register order"
            ),
            Error::TooFar { msg } => write!(f, "the program is too long: {msg}"),
            Error::TooMuchMemory { msize, frame } => write!(
                f,
                "a data memory of {msize} words and a frame of {frame} words pass {} words",
                regs::MAX_BASE
            ),
            Error::Unsupported { proc, what } => {
                write!(f, "{proc}: the backend has no rule for `{what}`")
            }
        }
    }
}

impl std::error::Error for Error {}

/// A piece of code a compiled program contains: `main`, or a procedure of
/// the table run forward (`call`) or backward (`uncall`, statically
/// inverted code).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Target {
    /// `main`, at program index 0.
    Main,
    /// Procedure `i` of the table in direction `dir`.
    Proc(usize, Dir),
}

impl Target {
    /// The prefix of the target's asm labels: `main`, `pI` (forward) or
    /// `pI_inv` (inverted).
    pub fn prefix(self) -> String {
        match self {
            Target::Main => "main".to_string(),
            Target::Proc(i, Dir::Forward) => format!("p{i}"),
            Target::Proc(i, Dir::Backward) => format!("p{i}_inv"),
        }
    }

    /// The asm label of the target's entry, the `SWAPBR` a call jumps to
    /// (`main` is never called: it starts at program index 0).
    pub fn entry(self) -> String {
        format!("{}_entry", self.prefix())
    }

    /// The asm label of the target's end: `main`'s `HALT`, or a
    /// procedure's return `SWAPBR`.
    pub fn exit(self) -> String {
        match self {
            Target::Main => "main_halt".to_string(),
            _ => format!("{}_exit", self.prefix()),
        }
    }

    /// The asm label of the `n`-th call site of the target's code (in
    /// emission order), its `SWAPBR`.
    pub fn site(self, n: usize) -> String {
        format!("{}_c{n}", self.prefix())
    }

    /// The asm label of R-MIR label `l`'s branch (`kind` `s`, at the
    /// jump) or come-from (`kind` `t`, at the landing) in the target's
    /// code ([`flow`]).
    pub fn link(self, kind: char, l: recant_mir::ir::Label) -> String {
        format!("{}_{kind}{}", self.prefix(), l.0)
    }

    /// The asm label of the body start of block `k` of the target's R-MIR
    /// code ([`flow`]): after the block's head code, where BR and every
    /// register but the variables' homes, r30 and r31 are 0.
    pub fn body(self, k: usize) -> String {
        format!("{}_b{k}", self.prefix())
    }

    /// The asm label of the code of step `at` of block `k` of the target's
    /// R-MIR code ([`Step`]).
    pub fn step(self, k: usize, at: At) -> String {
        match at {
            At::Stmt(j) => format!("{}_b{k}_s{j}", self.prefix()),
            At::Head => format!("{}_b{k}_h", self.prefix()),
            At::Tail => format!("{}_b{k}_t", self.prefix()),
        }
    }

    /// The R-MIR code of the target: `main` or the procedure, borrowed
    /// from `m`, or the procedure's inverse.
    pub fn code(self, m: &Module) -> Option<Cow<'_, Proc>> {
        match self {
            Target::Main => Some(Cow::Borrowed(&m.main)),
            Target::Proc(i, Dir::Forward) => m.procs.get(i).map(Cow::Borrowed),
            Target::Proc(i, Dir::Backward) => m.procs.get(i).map(|p| Cow::Owned(invert::proc(p))),
        }
    }
}

/// Which straight-line code of a block a [`Step`] is.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum At {
    /// The code of statement `j` of the block's body (an update or a
    /// swap; a call is control flow).
    Stmt(usize),
    /// The head's code that clears the condition register: after the
    /// come-from of a conditional entry, or at the landing of a jump from
    /// a conditional jump.
    Head,
    /// The tail's code that computes the condition register: before the
    /// branch of a conditional jump, or before a jump to a conditional
    /// entry.
    Tail,
}

/// The rule instances the backend emitted for one piece of straight-line
/// code, in order: the proof term that recant-smt's structural check
/// reads ([`rules`]). Its code starts at the asm label
/// [`Target::step`].
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Step {
    /// The code it is in.
    pub target: Target,
    /// The R-MIR index of the block.
    pub block: usize,
    /// Which code of the block.
    pub at: At,
    /// The rule instances.
    pub insts: Vec<rules::Inst>,
}

/// A control-flow template instance the backend emitted
/// ([`rules::flows::FLOWS`]): the proof term of the code's control flow, which
/// recant-smt's structural check reads. Its pieces start at their first
/// lines' asm labels (or, unlabelled, where the check expects them).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FlowStep {
    /// The code it is in.
    pub target: Target,
    /// The instance.
    pub inst: rules::flows::FlowInst,
}

/// The code of one R-MIR block of a target: the program indices
/// `start .. start + len`. Every instruction of a program is in one block's
/// code ([`ProcCode::emit`](flow::ProcCode::emit) joins the blocks, and
/// [`compile`] joins the targets), and a pass of the block, either way,
/// runs each of them at most once, but a call site's `SWAPBR` twice (out
/// to the callee, and again when the callee's return lands on it): its
/// head, body and tail run in order, and its branches only skip (crate
/// README, Control flow).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct BlockCode {
    /// The code it is in.
    pub target: Target,
    /// The R-MIR index of the block.
    pub block: usize,
    /// Its first instruction's program index.
    pub start: u32,
    /// Its instructions.
    pub len: u32,
}

/// A compiled program: PISA-T v0.1 assembly text, and the program
/// `recant_emu::asm` makes of it.
#[derive(Clone, Debug)]
pub struct Compiled {
    /// The assembly text.
    pub asm: String,
    /// The assembled program.
    pub program: Program,
    /// Where the store variables live ([`regs`]).
    pub layout: Layout,
    /// The rule instances of every statement and condition code, in
    /// emission order.
    pub steps: Vec<Step>,
    /// The flow template instances of its control flow, in emission order.
    pub flows: Vec<FlowStep>,
    /// Each block's code, in program order ([`BlockCode`]).
    pub blocks: Vec<BlockCode>,
    /// The entry-zero contract (#782): the sorted variables that are 0
    /// at `main`'s entry (full-word masks only; [`zeros::normalize`]).
    /// A run forward is defined only from a store that meets it
    /// ([`Compiled::try_load`]).
    pub zero: Vec<usize>,
    /// Each block of `main`'s must-zero set at its start
    /// ([`zeros::must_zero`]); empty when `zero` is.
    pub zeros: Vec<Vec<usize>>,
    /// The cancels of `main` (#786, [`cancel`]): each `(block, statement)`
    /// whose update leaves its frame variable 0 again, sorted; empty when
    /// `zero` is.
    pub cancels: Vec<(usize, usize)>,
    /// The contract's partial masks (#793, [`zeros::bits`]): each
    /// `(variable, mask)` whose masked bits are 0 at `main`'s entry, a
    /// premise like `zero`; empty when `unmasked` is.
    pub bits: Vec<(usize, u32)>,
    /// Each block of `main`'s range facts at its start ([`ranges`]),
    /// claimed by the certificates; empty when `unmasked` is.
    pub facts: Vec<Vec<ranges::Fact>>,
    #[doc = "Each block of `main`'s normalized expression bounds (empty when unused)."]
    pub expr_facts: Vec<Vec<ranges::ExprFact>>,
    /// The accesses of `main` that leave out their mask, `(block,
    /// statement)`, sorted ([`ranges`]).
    pub unmasked: Vec<(usize, usize)>,
    /// Each called code with an access that leaves out its bounds guard,
    /// in emission order (#1063, `ranges::assertion::called`): its
    /// asserted range facts and accesses; empty under a partial mask.
    pub called: Vec<ranges::Called>,
}

impl Compiled {
    /// Does the program use the data memory or park flags: a memory size
    /// (`msize` > 0), or a rule instance of a memory, park or burn
    /// statement ([`rules::Meaning::is_memory`])? recant-smt's backend
    /// certificates then model the memory, the flags and the stop codes.
    pub fn uses_memory(&self) -> bool {
        let memory = |i: &rules::Inst| rules::rule(&i.rule).is_some_and(|r| r.meaning.is_memory());
        self.layout.msize() > 0 || self.steps.iter().flat_map(|s| &s.insts).any(memory)
    }
}

/// The procedures `code` calls, each with its direction.
fn callees(code: &Proc) -> impl Iterator<Item = Target> + '_ {
    code.blocks
        .iter()
        .flat_map(|b| &b.body)
        .filter_map(|i| match i {
            Instr::Call { dir, proc, .. } => Some(Target::Proc(*proc, *dir)),
            _ => None,
        })
}

/// Compile a checked module with no data memory: [`compile_mem`] with
/// `msize` 0, where every memory access stops with `TMem` as the core's
/// stops with `SMem`.
pub fn compile(c: &Checked) -> Result<Compiled, Error> {
    compile_mem(c, 0)
}

/// [`compile`] under the entry-zero contract `zero`
/// ([`compile_mem_under`]).
pub fn compile_under(c: &Checked, zero: &[u32]) -> Result<Compiled, Error> {
    compile_mem_under(c, 0, zero)
}

/// Does the module park or wake a variable ([`regs::Layout::parks`])?
pub(crate) fn parks(m: &Module) -> bool {
    std::iter::once(&m.main)
        .chain(&m.procs)
        .flat_map(|p| &p.blocks)
        .flat_map(|b| &b.body)
        .any(|i| {
            matches!(
                i,
                Instr::Flag {
                    op: recant_mir::ir::FlagOp::Park { .. } | recant_mir::ir::FlagOp::Wake { .. },
                    ..
                }
            )
        })
}

/// Does the module contain any memory or flag instruction (so
/// [`Compiled::uses_memory`] will be true even with `msize == 0`)?
pub(crate) fn has_mem_or_flag(m: &Module) -> bool {
    std::iter::once(&m.main)
        .chain(&m.procs)
        .flat_map(|p| &p.blocks)
        .flat_map(|b| &b.body)
        .any(|i| matches!(i, Instr::Mem { .. } | Instr::Flag { .. }))
}

/// Compile a checked module whose data memory is `msize` words (core
/// R-MEM; crate README, The data memory): `main` first (it starts at
/// program index 0 and ends at the `HALT` labelled `main_halt`), then
/// every procedure and inverted procedure it can reach, each entered only
/// by a call. The registers-only layout when everything fits, else the
/// spilled layout ([`regs`]): its code is emitted once to count the
/// temporary slots, then again with the frame that holds them. The frame
/// and the stack lie above the program's memory.
///
/// The spilled layout's resident count has the floor
/// `Layout::min_resident_for(vars, msize)`, the fewest residents whose
/// frame fits [`regs::MAX_FRAME`] and, above `msize` words of memory,
/// [`regs::MAX_BASE`] at 0 slots; both emissions take the same floor, so
/// the slot count cannot change the layout. When the slots then push the
/// frame past either bound (`TooManyTemporaries`, `TooMuchMemory`), it
/// compiles again with [`MAX_RESIDENT`] residents: the fewest variables
/// in the frame (`vars - MAX_RESIDENT`), which usually but not always
/// makes the smaller frame, since the slot count also changes with the
/// resident count; `size::Sizes::of` falls back the same way (at `msize`
/// 0).
pub fn compile_mem(c: &Checked, msize: u32) -> Result<Compiled, Error> {
    compile_mem_under(c, msize, &[])
}

/// [`compile_mem`] under the entry-zero contract `zero`: per variable,
/// the bits that are 0 at `main`'s entry (as `optimize_under` reads it).
/// Each variable whose mask is a full word is in [`Compiled::zero`], and
/// a spilled first touch of it skips its `EXCH` while it stays 0
/// ([`zeros`], [`spill`]), and so does the store after an update that
/// makes it 0 again in its block ([`cancel`], [`Compiled::cancels`]).
/// Under the range contract (#793, [`ranges`]), an access at
/// `i & (2^k - 1)` that a counted loop keeps below `2^k` leaves out its
/// mask ([`Compiled::unmasked`]). An empty contract compiles as
/// [`compile_mem`], and so does a registers-only layout with no unmasked
/// access (no spill move to skip): its `zero`, `zeros` and `cancels` are
/// empty, so it keeps the backward form and takes any store. With no
/// partial mask, each code `main` reaches leaves out the bounds guard of
/// each access its own assertions keep in bounds ([`ranges::asserted`],
/// [`Compiled::unmasked`] and [`Compiled::called`]).
pub fn compile_mem_under(c: &Checked, msize: u32, zero: &[u32]) -> Result<Compiled, Error> {
    compile_ranged(c, msize, zero, None)
}

/// [`compile_mem_under`], with `main`'s range facts and unmasked accesses
/// and the called codes' asserted ones `forged` in place of
/// [`ranges::facts`]' and `ranges::assertion::called`'s when given
/// ([`ranges::forged`]).
pub(crate) fn compile_ranged(
    c: &Checked,
    msize: u32,
    zero: &[u32],
    forged: Option<(
        ranges::Ranged,
        Vec<Vec<ranges::ExprFact>>,
        Vec<ranges::Called>,
    )>,
) -> Result<Compiled, Error> {
    let m = c.module();
    let n = m.vars.len();
    let bits = zeros::bits(zero, n);
    let zero = zeros::normalize(zero, n);
    let zs = zeros::must_zero(&m.main, &zero);
    let codes = reached(m);
    let (found, expr_facts, called) = forged.unwrap_or_else(|| {
        let (main, ef) = ranges::facts_full(&m.main, &bits, &zs, msize);
        (main, ef, ranges::assertion::called(&codes, &bits, msize))
    });
    let unmasked = &found.1;
    let ranged = (&zs[..], &unmasked[..], &called[..]);
    let zs = &zs;
    let finish = |l: Layout, e: (emitted::Emitted, long::Long)| {
        let mut cancels = e.0.cancels.clone();
        cancels.sort_unstable();
        let (bits, (facts, unmasked)) = ranges::kept(&bits, &found);
        let expr_facts = match unmasked.is_empty() {
            true => Vec::new(),
            false => expr_facts.clone(),
        };
        let called = called.clone();
        finish(l, e).map(|c| match l.is_spilled() || !unmasked.is_empty() {
            true => Compiled {
                zero: zero.clone(),
                zeros: zs.clone(),
                cancels,
                bits,
                facts,
                expr_facts,
                unmasked,
                called,
                ..c
            },
            false => Compiled { called, ..c },
        })
    };
    let parks = parks(m);
    let stops = msize > 0 || has_mem_or_flag(m);
    let mem = |l: Layout| Ok(l.with_memory(msize, parks)?.with_stops(stops));
    if let Ok(l) = Layout::registers(n) {
        let l = mem(l)?;
        match emit(&codes, l, ranged) {
            Err(Error::TooManyTemporaries { .. }) => {}
            Err(e) => return Err(e),
            Ok(e) => return finish(l, e),
        }
        // out of temporaries: with no branch, the condition register's
        // too (#1046, [`scratch`]); any error there spills as before
        if let Some(l) = scratch::layout(m, msize) {
            let c = mem(l).and_then(|l| emit(&codes, l, ranged).and_then(|e| finish(l, e)));
            match c {
                Ok(c) if scratch::plain(&c.program) => return Ok(c),
                _ => {}
            }
        }
    }
    // the first emission only counts the slots, which the far forms do
    // or long calls do not change (they add no temporaries)
    let try_spilled = |min_res: usize| -> Result<Compiled, Error> {
        let first_l = mem(Layout::spilled_for_min(m, 0, min_res)?)?;
        let none = far::Far::new();
        let (first, l) = match codes.split_first() {
            Some(((main_t, main_code), rest)) => {
                let mut main_e = emitted::Emitted::default();
                emit_target(
                    *main_t,
                    main_code,
                    first_l,
                    (&none, long::NONE),
                    ranged,
                    &mut main_e,
                )?;
                let mut procs_e = emitted::Emitted::default();
                for (t, code) in rest {
                    emit_target(*t, code, first_l, (&none, long::NONE), ranged, &mut procs_e)?;
                }
                let slots = main_e.slots.max(procs_e.slots);
                let l = first_l.with_slots(slots)?;
                let main_calls = main_code
                    .blocks
                    .iter()
                    .any(|b| b.body.iter().any(|i| matches!(i, Instr::Call { .. })));
                if slots > 0 && main_calls {
                    main_e = emitted::Emitted::default();
                    emit_target(
                        *main_t,
                        main_code,
                        l,
                        (&none, long::NONE),
                        ranged,
                        &mut main_e,
                    )?;
                }
                main_e.push(procs_e);
                (main_e, l)
            }
            None => (emitted::Emitted::default(), first_l),
        };
        let slots = first.slots;
        let second =
            long::fixpoint_from(first, |far, long| emit_with(&codes, l, (far, long), ranged))?;
        // the slots' addresses do not change the code, so neither its slots
        assert_eq!(second.0.slots, slots, "the frame changed the code");
        finish(l, second)
    };
    let min_res = Layout::min_resident_for(n, msize);
    match try_spilled(min_res) {
        Err(Error::TooManyTemporaries { .. } | Error::TooMuchMemory { .. })
            if min_res < MAX_RESIDENT =>
        {
            try_spilled(MAX_RESIDENT)
        }
        res => res,
    }
}

/// [`compile_mem`] in the registers-only layout with each label of `far`
/// (its `P_sL`) in the far form though its near pair fits: a far form in
/// a short program, for the certificates' tests (#396). The far form is
/// correct at any distance; [`compile_mem`] uses it only where the near
/// form does not fit.
pub fn compile_far(c: &Checked, msize: u32, far: &far::Far) -> Result<Compiled, Error> {
    let m = c.module();
    let l = Layout::registers(m.vars.len())?
        .with_memory(msize, parks(m))?
        .with_stops(msize > 0 || has_mem_or_flag(m));
    let e = emit_with(&reached(m), l, (far, long::NONE), (&[], &[], &[]))?;
    finish(l, (e, long::Long::new()))
}

/// Every target `main` reaches with its code, in the order they are found
/// from `main`: the emission order.
fn reached(m: &Module) -> Vec<(Target, Cow<'_, Proc>)> {
    let mut found = vec![Target::Main];
    let mut out = Vec::new();
    let mut k = 0;
    while let Some(&t) = found.get(k) {
        k += 1;
        let Some(code) = t.code(m) else {
            continue;
        };
        for c in callees(&code) {
            if !found.contains(&c) {
                found.push(c);
            }
        }
        out.push((t, code));
    }
    out
}

/// The emitted code of the targets `codes` ([`reached`]), with the far
/// labels and long calls [`long::fixpoint`] chooses.
fn emit(
    codes: &[(Target, Cow<'_, Proc>)],
    layout: Layout,
    ranged: ranges::Under<'_>,
) -> Result<(emitted::Emitted, long::Long), Error> {
    long::fixpoint(|far, long| emit_with(codes, layout, (far, long), ranged))
}

/// The emitted code of the targets `codes`, with the labels in `far` in
/// the far form and the calls in `long` long; `main`'s blocks under the
/// entry-zero sets and unmasked accesses `ranged`, and each called code's
/// under its asserted accesses there.
fn emit_target(
    t: Target,
    code: &Proc,
    layout: Layout,
    far: (&far::Far, &long::Long),
    (zeros, unmasked, called): ranges::Under<'_>,
    dst: &mut emitted::Emitted,
) -> Result<(), Error> {
    dst.text.push_str("; ");
    dst.text.push_str(&t.prefix());
    dst.text.push_str(" (");
    dst.text.push_str(&code.name);
    dst.text.push_str(")\n");
    let zs = match t {
        Target::Main => (zeros, unmasked),
        _ => (&[][..], ranges::assertion::listed(called, t)),
    };
    flow::ProcCode::emit_into(code, t, layout, far, zs, dst)
}

fn emit_with(
    codes: &[(Target, Cow<'_, Proc>)],
    layout: Layout,
    far: (&far::Far, &long::Long),
    ranged: ranges::Under<'_>,
) -> Result<emitted::Emitted, Error> {
    let mut all = emitted::Emitted::default();
    for (t, code) in codes {
        emit_target(*t, code, layout, far, ranged, &mut all)?;
    }
    Ok(all)
}

/// Assemble the emitted code under its header, and check the offsets.
fn finish(layout: Layout, (e, long): (emitted::Emitted, long::Long)) -> Result<Compiled, Error> {
    let header = format!(
        "; R-MIR compiled by recant-backend: {layout}\n.mem {}\n",
        layout.mem_words()
    );
    let asm = header + &e.text;
    let too_far = |msg: String| Error::TooFar { msg };
    // the assembler checks the BRA/CBRA offsets; an ADDI immediate it takes
    // up to 65535, so check the link offsets here
    let program = assemble(&asm).map_err(|e| too_far(e.to_string()))?;
    // the instructions emitted, charged once (recant-meter, scripts/ship/tiers.md)
    recant_meter::charge(recant_meter::Unit::Compile, program.lines.len() as u64);
    for (to, from) in e.links {
        let at = |l: &str| program.labels.get(l).map(|&i| i64::from(i));
        let (Some(a), Some(b)) = (at(&to), at(&from)) else {
            return Err(too_far(format!("no label {to} or {from}")));
        };
        if i16::try_from(a - b).is_err() {
            return Err(too_far(format!("`ADDI r31, {to} - {from}` is {}", a - b)));
        }
    }
    long::check(&long, &e.calls, &program.labels)?;
    Ok(Compiled {
        asm,
        program,
        layout,
        steps: e.steps,
        flows: e.flows,
        blocks: e.blocks,
        zero: Vec::new(),
        zeros: Vec::new(),
        cancels: Vec::new(),
        bits: Vec::new(),
        facts: Vec::new(),
        expr_facts: Vec::new(),
        unmasked: Vec::new(),
        called: Vec::new(),
    })
}
