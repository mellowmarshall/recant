//! The register and frame layout: the one place that says where each store
//! variable lives and which registers have fixed roles. The backend, its
//! emulator runs ([`crate::exec`]) and the backend certificates of
//! recant-smt all read it from here.
//!
//! **Registers only** ([`Layout::registers`]), when the variables and every
//! statement's temporaries fit:
//!
//! | Register | Role |
//! |---|---|
//! | r0 | reads 0 (PISA-T) |
//! | r1 ..= rn | the store variables, variable i in r(i + 1) |
//! | r(n + 1) | the condition register: a branch's or come-from's condition |
//! | r(n + 2) ..= r29 | expression temporaries, used as a stack |
//! | r30 | the stack pointer (PISA-T calling convention) |
//! | r31 | the link register (PISA-T calling convention) |
//!
//! **Registers only, no condition register** ([`Layout::scratch`], #1046),
//! when the registers-only layout's temporaries do not fit and the module
//! has nothing that names a condition register ([`crate::scratch`]): the
//! same, but r(n + 1) is the first temporary, so the temporaries are
//! r(n + 1) ..= r29. At 28 variables r29 is the one temporary (RFC 8439
//! ChaCha20's 32-bit constant adds, #732), 0 between statements as every
//! temporary is (so at entry and at exit, either way). [`Layout::cond`] is
//! then r0, which no code may name as a condition: [`Layout::is_cond_reg`]
//! holds for no register, selection gives the condition no register
//! ([`crate::spill`]), and a compile takes the layout only when the code
//! it emits has no branch ([`crate::scratch`]).
//!
//! **Spilled** ([`Layout::spilled_for`], or index-order [`Layout::spilled`]),
//! when they do not: up to k ≤ min(n, [`MAX_RESIDENT`]) resident variables
//! (chosen by loop-weighted activity in [`Layout::spilled_for`], which also
//! picks k by estimated spill moves, or the first min(n, [`MAX_RESIDENT`]) by
//! index in [`Layout::spilled`], stored in ascending index order) stay in
//! r1 ..= rk, the condition register is r(k + 1), r(k + 2) ..= r28 are the
//! pool that [`crate::spill::assign`] gives temporaries and loaded variables,
//! and r29 is the address register of the spill moves (and nothing else). The
//! remaining n − k variables live in the frame, data words B + 1 ..= B + n − k
//! in ascending index order; the temporary slots follow them. When `main` calls
//! a procedure, `main` moves the stack pointer past the frame at its start
//! (`ADDI r30, B + F`) and back before its `HALT`, so the stack is above the
//! frame and as deep as without one; a leaf `main` omits both instructions and
//! ends with `HALT` alone (#689).
//!
//! **The program's data memory** ([`Layout::with_memory`]): B is `msize`,
//! a compile parameter, and the module's memory statements address words
//! 0 .. `msize` (core R-MEM). Word B, the frame, the temporary slots and
//! the stack all lie at or above `msize`, so no address below `msize`
//! reaches them, and a memory access at or past `msize` stops before it
//! does (the bounds guard, crate README, The data memory). With `msize` 0
//! (no memory) the layout is the one above with B = 0.
//!
//! Every register except the variables' is 0 between instructions of the
//! source program, and so is every data word but the frame's variable
//! words: a temporary is uncomputed before the code of its statement ends,
//! a spilled value is back in its word and a temporary slot is 0 again, the
//! condition register is cleared right after the come-from that reads it,
//! and r30, r31 and the stack return to 0 after each call.

mod pressure;
pub(crate) mod spill_cache;
mod spill_shape;
pub(crate) mod weight;
mod weight_graph;
pub(crate) use spill_cache::SpillModel;
pub(crate) use weight_graph::single_trip;

use crate::Error;
use recant_emu::isa::Reg;
use recant_mir::ir::Module;
use std::fmt;

pub use weight::weights;

/// The stack pointer, r30.
pub fn stack() -> Reg {
    Reg::from_bits(30)
}

/// The link register, r31.
pub fn link() -> Reg {
    Reg::from_bits(31)
}

/// The last register the variables, the condition register and the
/// temporaries may use.
pub const LAST_FREE: u32 = 29;
/// The data words of the call stack ([`LINK_WORDS`] per active call of a
/// procedure that calls; the stack's word 0 is never used). A deeper
/// recursion stops with `TMem`. A spilled layout's frame comes below it.
pub const DATA_WORDS: usize = 4096;
/// The stack words of one active call of a procedure that calls: its
/// saved link (`ADDI r30, LINK_WORDS; EXCH r31, [r30]` after its entry).
pub const LINK_WORDS: u32 = 1;
/// The fewest pool registers of a spilled layout (k = [`MAX_RESIDENT`]).
pub const POOL: u32 = 6;
/// The most variables a spilled layout keeps in registers.
pub const MAX_RESIDENT: usize = (LAST_FREE - 2 - POOL) as usize;
/// The most pool registers of a spilled layout: r2 ..= r28, when no
/// variable is resident and the condition register is r1.
pub const MAX_POOL: u32 = LAST_FREE - 2;
/// The most pool registers a spilled layout with frame variables takes
/// (#731, #737). The stop matching of recant-smt's simulation certificates
/// is polynomial in the pool (#737), but a wider pool still means more
/// spill code and more stops: at this width `pid::PidQ15::step`'s Tier 2
/// certificate work stays at its #731 level (14.5M of its 18M query
/// budget; 16.4M at 14 registers, 19.1M at 18).
pub const MAX_SPILL_POOL: u32 = 12;
/// The most frame words: a calling `main`'s `ADDI r30, F` takes a signed
/// 16-bit immediate (enforced uniformly for leaf `main` as well).
pub const MAX_FRAME: u32 = i16::MAX as u32;
/// The most store variables that compile.
pub const MAX_VARS: usize = MAX_RESIDENT + MAX_FRAME as usize;

/// The most data words of the program's memory and the frame together: a
/// calling `main`'s `ADDI r30, msize + F` takes a signed 16-bit immediate,
/// and so does the spill moves' `XORI r29` (zero-extended, so it fits too;
/// enforced uniformly for leaf `main` as well).
pub const MAX_BASE: u32 = i16::MAX as u32;

/// Where a store variable lives between statements.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Home {
    /// In a register.
    Reg(Reg),
    /// In a data word of the frame.
    Word(u32),
}

/// The layout of a module with `vars` store variables.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct Layout {
    vars: usize,
    /// The variables in registers, r1 ..= r`resident`.
    resident: usize,
    /// For a spilled layout (`spilled == true`), the sorted variable indices
    /// kept in `r1..=r{resident}` (entries `resident..MAX_RESIDENT` are 0).
    /// Unused (all 0) when `!spilled`.
    res: [u16; MAX_RESIDENT],
    /// A spilled layout (it has a pool, r29 is the address register).
    spilled: bool,
    /// The temporary slots after the frame's variable words.
    slots: u32,
    /// The program's data memory, words 0 .. `msize`, below the frame.
    msize: u32,
    /// The module parks or wakes a variable, so a statement's code names
    /// every variable it reads or writes ([`crate::select`], Parked
    /// variables).
    parks: bool,
    /// The module uses data memory or park/burn flags (`Compiled::uses_memory`),
    /// so [`crate::select::Sel::names`] emits `XORI v, 0` stop checks for
    /// resident operands (simulation certificates quantify over free park flags).
    stops: bool,
    /// A registers-only layout with no condition register: r(n + 1) is the
    /// first temporary ([`Layout::scratch`]).
    scratch: bool,
}

impl Layout {
    /// The registers-only layout for `vars` variables: the variables and
    /// the condition register must fit in r1..[`LAST_FREE`].
    pub fn registers(vars: usize) -> Result<Layout, Error> {
        match vars < LAST_FREE as usize {
            true => Ok(Layout {
                vars,
                resident: vars,
                res: [0; MAX_RESIDENT],
                spilled: false,
                slots: 0,
                msize: 0,
                parks: false,
                stops: false,
                scratch: false,
            }),
            false => Err(Error::TooManyVariables { vars }),
        }
    }

    /// The registers-only layout for `vars` variables with no condition
    /// register (module doc): r(`vars` + 1) ..= r29 are the temporaries.
    /// Only for a module that [`crate::scratch::free`] passes, with no data
    /// memory.
    pub fn scratch(vars: usize) -> Result<Layout, Error> {
        Layout::registers(vars).map(|l| Layout { scratch: true, ..l })
    }

    /// Is this a registers-only layout with no condition register
    /// ([`Layout::scratch`])?
    pub fn is_scratch(self) -> bool {
        self.scratch
    }

    /// The identity spilled layout for `vars` variables with `slots` temporary
    /// slots (variables `0..min(vars, MAX_RESIDENT)` resident); at most
    /// [`MAX_VARS`] variables and [`MAX_FRAME`] frame words.
    pub fn spilled(vars: usize, slots: u32) -> Result<Layout, Error> {
        let resident = vars.min(MAX_RESIDENT);
        let mut res = [0u16; MAX_RESIDENT];
        for (p, slot) in res.iter_mut().take(resident).enumerate() {
            *slot = p as u16;
        }
        Layout::spilled_raw(vars, slots, resident, res)
    }

    /// The fewest resident variables needed so `vars - resident <= MAX_FRAME`
    /// and `msize + (vars - resident) <= MAX_BASE` (at 0 temporary slots).
    pub(crate) fn min_resident_for(vars: usize, msize: u32) -> usize {
        let need_frame = vars.saturating_sub(MAX_FRAME as usize);
        let need_base = (vars as u64)
            .saturating_add(u64::from(msize))
            .saturating_sub(u64::from(MAX_BASE))
            .min(usize::MAX as u64) as usize;
        need_frame.max(need_base)
    }

    /// The loop-weighted spilled layout for module `m` with `slots` temporary
    /// slots (#624): when `m.vars.len() <= MAX_RESIDENT`, preserves the exact
    /// identity mapping; otherwise keeps the k hottest variables
    /// (prioritizing `park`/`wake` targets, then loop-depth-weighted access
    /// score, then index) in `r1..=rk` in ascending variable-index order and
    /// spills the rest to the frame, with k ≤ [`MAX_RESIDENT`] the count whose
    /// estimated spill moves are fewest (`pressure`, #731; the registers
    /// not resident widen the pool, to at most [`MAX_SPILL_POOL`]). Its
    /// resident floor is `min_resident_for(vars, 0)`: no program memory,
    /// so only [`MAX_FRAME`] bounds it; `crate::compile_mem` takes the
    /// floor of its own `msize`, and falls back to [`MAX_RESIDENT`] when
    /// the slots overflow the frame.
    pub fn spilled_for(m: &Module, slots: u32) -> Result<Layout, Error> {
        Layout::spilled_for_min(m, slots, Layout::min_resident_for(m.vars.len(), 0))
    }

    /// [`Layout::spilled_for`] with a resident-count floor `min_resident`
    /// (keeps `k` independent of `slots` so two-pass slot counting cannot
    /// change the layout, while honoring frame/memory bounds).
    pub(crate) fn spilled_for_min(
        m: &Module,
        slots: u32,
        min_resident: usize,
    ) -> Result<Layout, Error> {
        let vars = m.vars.len();
        if vars > MAX_VARS {
            return Err(Error::TooManyVariables { vars });
        }
        if vars <= MAX_RESIDENT {
            return Layout::spilled(vars, slots);
        }
        let (ranked, forced, stretches) = weight::rank_and_stretches(m);
        let k = pressure::resident_count_from(vars, &stretches, &ranked, forced.max(min_resident));
        let mut chosen = ranked[..k].to_vec();
        chosen.sort_unstable();
        let resident = chosen.len();
        let mut res = [0u16; MAX_RESIDENT];
        for (p, &v) in chosen.iter().enumerate() {
            res[p] = v as u16;
        }
        let l = Layout::spilled_raw(vars, slots, resident, res)?;
        debug_assert!(l.pool().len() <= MAX_SPILL_POOL as usize);
        Ok(l)
    }

    fn spilled_raw(
        vars: usize,
        slots: u32,
        resident: usize,
        res: [u16; MAX_RESIDENT],
    ) -> Result<Layout, Error> {
        if vars > MAX_VARS {
            return Err(Error::TooManyVariables { vars });
        }
        let l = Layout {
            vars,
            resident,
            res,
            spilled: true,
            slots,
            msize: 0,
            parks: false,
            stops: false,
            scratch: false,
        };
        match l.frame() <= MAX_FRAME {
            true => Ok(l),
            false => Err(Error::TooManyTemporaries { vars, need: slots }),
        }
    }

    pub(crate) fn without_slots(self) -> Layout {
        Layout { slots: 0, ..self }
    }

    pub(crate) fn with_slots(self, slots: u32) -> Result<Layout, Error> {
        let l = Layout { slots, ..self };
        if l.frame() > MAX_FRAME {
            return Err(Error::TooManyTemporaries {
                vars: self.vars,
                need: slots,
            });
        }
        if u64::from(l.msize) + u64::from(l.frame()) > u64::from(MAX_BASE) {
            return Err(Error::TooMuchMemory {
                msize: l.msize,
                frame: l.frame(),
            });
        }
        Ok(l)
    }

    /// The layout with the program's data memory of `msize` words below
    /// the frame (module doc), and `parks` (the module parks or wakes a
    /// variable). The memory and the frame must fit [`MAX_BASE`].
    pub fn with_memory(self, msize: u32, parks: bool) -> Result<Layout, Error> {
        let l = Layout {
            msize,
            parks,
            stops: self.stops || msize > 0 || parks,
            ..self
        };
        match u64::from(msize) + u64::from(l.frame()) <= u64::from(MAX_BASE) {
            true => Ok(l),
            false => Err(Error::TooMuchMemory {
                msize,
                frame: l.frame(),
            }),
        }
    }

    /// The program's data memory: words 0 .. `msize`.
    pub fn msize(self) -> u32 {
        self.msize
    }

    /// Does the module park or wake a variable?
    pub fn parks(self) -> bool {
        self.parks
    }

    /// Mark whether stop-discipline applies (`Compiled::uses_memory`).
    pub(crate) fn with_stops(self, stops: bool) -> Layout {
        Layout {
            stops: self.stops || stops,
            ..self
        }
    }

    /// Whether stop-discipline operand checks apply (`Compiled::uses_memory`).
    pub fn stops(self) -> bool {
        self.stops
    }

    /// The number of variables.
    pub fn vars(self) -> usize {
        self.vars
    }

    /// The number of resident variables kept in registers (`r1..=r{resident}`).
    pub fn resident_vars(self) -> usize {
        self.resident
    }

    /// Sorted variable indices whose residency (`Home::Reg` vs `Home::Word`)
    /// differs between two spilled layouts.
    pub(crate) fn residency_diff(self, other: Layout) -> Vec<usize> {
        let a = &self.res[..self.resident];
        let b = &other.res[..other.resident];
        let mut out = Vec::new();
        let (mut i, mut j) = (0, 0);
        while i < a.len() && j < b.len() {
            match a[i].cmp(&b[j]) {
                std::cmp::Ordering::Equal => {
                    i += 1;
                    j += 1;
                }
                std::cmp::Ordering::Less => {
                    out.push(usize::from(a[i]));
                    i += 1;
                }
                std::cmp::Ordering::Greater => {
                    out.push(usize::from(b[j]));
                    j += 1;
                }
            }
        }
        out.extend(a[i..].iter().map(|&v| usize::from(v)));
        out.extend(b[j..].iter().map(|&v| usize::from(v)));
        out
    }

    /// Is this a spilled layout?
    pub fn is_spilled(self) -> bool {
        self.spilled
    }

    /// The number of temporary slots in the frame.
    pub fn temp_slots(self) -> u32 {
        self.slots
    }

    /// Where variable `i` (0-based) lives.
    pub fn home(self, i: usize) -> Home {
        if !self.spilled {
            return Home::Reg(Reg::from_bits(i as u32 + 1));
        }
        match u16::try_from(i)
            .ok()
            .map(|idx| self.res[..self.resident].binary_search(&idx))
        {
            Some(Ok(pos)) => Home::Reg(Reg::from_bits(pos as u32 + 1)),
            Some(Err(before)) => Home::Word(self.msize + (i - before) as u32 + 1),
            None => Home::Word(self.msize + (i - self.resident) as u32 + 1),
        }
    }

    /// The condition register; r0 in a [`Layout::scratch`] layout, which
    /// has none (module doc).
    pub fn cond(self) -> Reg {
        match self.scratch {
            true => Reg::ZERO,
            false => Reg::from_bits(self.resident as u32 + 1),
        }
    }

    /// Whether `r` may hold a branch/come-from condition: the dedicated
    /// condition register [`Layout::cond`], or any resident variable
    /// register `r1..=r{resident}` (#692; in memory modules too, #784);
    /// none in a [`Layout::scratch`] layout.
    pub fn is_cond_reg(self, r: Reg) -> bool {
        r.bits() >= 1 && r.bits() <= self.cond().bits()
    }

    /// The first temporary register (the first of the pool): the one after
    /// the condition register, or after the variables in a
    /// [`Layout::scratch`] layout.
    pub fn first_temp(self) -> u32 {
        self.resident as u32 + 2 - u32::from(self.scratch)
    }

    /// The temporaries that fit without spilling: the registers from the
    /// first temporary to [`LAST_FREE`], or to r28 in a spilled layout
    /// (r29 is only ever the address register there).
    pub fn temp_regs(self) -> u32 {
        let last = match self.spilled {
            true => LAST_FREE - 1,
            false => LAST_FREE,
        };
        (last + 1).saturating_sub(self.first_temp())
    }

    /// The pool of a spilled layout, in order.
    pub fn pool(self) -> Vec<Reg> {
        (self.first_temp()..LAST_FREE).map(Reg::from_bits).collect()
    }

    /// The address register of a spilled layout's moves.
    pub fn addr(self) -> Reg {
        Reg::from_bits(LAST_FREE)
    }

    /// The data word of temporary slot `k`.
    pub fn slot(self, k: u32) -> u32 {
        self.msize + (self.vars - self.resident) as u32 + 1 + k
    }

    /// The frame's words (0 for a registers-only layout).
    pub fn frame(self) -> u32 {
        (self.vars - self.resident) as u32 + self.slots
    }

    /// The stack pointer of `main` between its first and its last
    /// instruction when `main` calls: past the program's memory and the
    /// frame (`main` starts with `ADDI r30, S` and ends with `ADDI r30, -S`
    /// when `main` calls and S > 0; a leaf `main` omits both, #689). It is
    /// the base of the first active call; each call of a procedure that
    /// calls takes [`LINK_WORDS`] more above its base.
    pub fn stack_start(self) -> u32 {
        self.msize + self.frame()
    }

    /// The data memory's words: the program's memory, then the frame
    /// (after the unused word `msize`) below the stack.
    pub fn mem_words(self) -> usize {
        self.msize as usize + DATA_WORDS + self.frame() as usize
    }
}

/// The asm header's description of the layout.
impl fmt::Display for Layout {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let (k, c) = (self.resident, self.cond().bits());
        if self.msize > 0 {
            write!(f, "program memory in data words 0..{}, ", self.msize)?;
        }
        if self.scratch {
            return write!(
                f,
                "variables in r1..r{k}, no condition register (no branch), temporaries r{}..r{LAST_FREE}, r30 stack pointer, r31 link",
                self.first_temp()
            );
        }
        if !self.spilled {
            return write!(
                f,
                "variables in r1..r{k}, condition register r{c}, temporaries r{}..r{LAST_FREE}, r30 stack pointer, r31 link",
                c + 1
            );
        }
        let (n, words) = (self.vars, (self.vars - k) as u32);
        let identity = self.res[..k]
            .iter()
            .enumerate()
            .all(|(p, &v)| v as usize == p);
        let mut parts = if identity {
            let mut p = vec![format!("variables 0..{k} in r1..r{k}")];
            if words > 0 {
                let b = self.msize;
                p.push(format!(
                    "variables {k}..{n} in data words {}..={}",
                    b + 1,
                    b + words
                ));
            }
            p
        } else {
            let mut p = vec![format!(
                "resident variables {} in r1..r{k}",
                format_ranges(&self.res[..k])
            )];
            if words > 0 {
                let b = self.msize;
                p.push(format!(
                    "{words} spilled variables in data words {}..={}",
                    b + 1,
                    b + words
                ));
            }
            p
        };
        if self.slots > 0 {
            parts.push(format!(
                "temporary slots in data words {}..={}",
                self.slot(0),
                self.stack_start()
            ));
        }
        parts.push(format!(
            "condition register r{c}, pool r{}..r{}, address register r{LAST_FREE}, r30 stack pointer (past the frame in main when main calls), r31 link",
            c + 1,
            LAST_FREE - 1
        ));
        f.write_str(&parts.join(", "))
    }
}

/// Format a sorted slice of variable indices as compact half-open ranges
/// (e.g. `0..3, 17..35`).
fn format_ranges(vars: &[u16]) -> String {
    let mut out = Vec::new();
    let mut i = 0;
    while i < vars.len() {
        let start = vars[i];
        let mut end = start;
        while i + 1 < vars.len() && vars[i + 1] == end + 1 {
            i += 1;
            end = vars[i];
        }
        if start == end {
            out.push(format!("{start}"));
        } else {
            out.push(format!("{start}..{}", u32::from(end) + 1));
        }
        i += 1;
    }
    out.join(", ")
}
