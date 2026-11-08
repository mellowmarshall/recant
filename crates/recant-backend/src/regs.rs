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
//! **Spilled** ([`Layout::spilled`]), when they do not: the first k =
//! min(n, [`MAX_RESIDENT`]) variables stay in r1 ..= rk, the condition
//! register is r(k + 1), r(k + 2) ..= r28 are the pool that
//! [`crate::spill::assign`] gives temporaries and loaded variables, and
//! r29 is the address register of the spill moves (and nothing else). The rest of the store
//! lives in the frame, data words B + 1 ..= B + n − k (variable i in word
//! B + i − k + 1); the temporary slots follow it. `main` moves the stack
//! pointer past the frame at its start (`ADDI r30, B + F`) and back before
//! its `HALT`, so the stack is above the frame and as deep as without one.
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

use crate::Error;
use recant_emu::isa::Reg;
use std::fmt;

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
/// The fewest pool registers of a spilled layout.
pub const POOL: u32 = 6;
/// The most variables a spilled layout keeps in registers.
pub const MAX_RESIDENT: usize = (LAST_FREE - 2 - POOL) as usize;
/// The most frame words: `main`'s `ADDI r30, F` takes a signed 16-bit
/// immediate.
pub const MAX_FRAME: u32 = i16::MAX as u32;
/// The most store variables that compile.
pub const MAX_VARS: usize = MAX_RESIDENT + MAX_FRAME as usize;

/// The most data words of the program's memory and the frame together:
/// `main`'s `ADDI r30, msize + F` takes a signed 16-bit immediate, and so
/// does the spill moves' `XORI r29` (zero-extended, so it fits too).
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
}

impl Layout {
    /// The registers-only layout for `vars` variables: the variables and
    /// the condition register must fit in r1..[`LAST_FREE`].
    pub fn registers(vars: usize) -> Result<Layout, Error> {
        match vars < LAST_FREE as usize {
            true => Ok(Layout {
                vars,
                resident: vars,
                spilled: false,
                slots: 0,
                msize: 0,
                parks: false,
            }),
            false => Err(Error::TooManyVariables { vars }),
        }
    }

    /// The spilled layout for `vars` variables with `slots` temporary
    /// slots; at most [`MAX_VARS`] variables and [`MAX_FRAME`] frame words.
    pub fn spilled(vars: usize, slots: u32) -> Result<Layout, Error> {
        if vars > MAX_VARS {
            return Err(Error::TooManyVariables { vars });
        }
        let l = Layout {
            vars,
            resident: vars.min(MAX_RESIDENT),
            spilled: true,
            slots,
            msize: 0,
            parks: false,
        };
        match l.frame() <= MAX_FRAME {
            true => Ok(l),
            false => Err(Error::TooManyTemporaries { vars, need: slots }),
        }
    }

    /// The layout with the program's data memory of `msize` words below
    /// the frame (module doc), and `parks` (the module parks or wakes a
    /// variable). The memory and the frame must fit [`MAX_BASE`].
    pub fn with_memory(self, msize: u32, parks: bool) -> Result<Layout, Error> {
        let l = Layout {
            msize,
            parks,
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

    /// The number of variables.
    pub fn vars(self) -> usize {
        self.vars
    }

    /// Is this a spilled layout?
    pub fn is_spilled(self) -> bool {
        self.spilled
    }

    /// Where variable `i` (0-based) lives.
    pub fn home(self, i: usize) -> Home {
        match i < self.resident {
            true => Home::Reg(Reg::from_bits(i as u32 + 1)),
            false => Home::Word(self.msize + (i - self.resident) as u32 + 1),
        }
    }

    /// The condition register.
    pub fn cond(self) -> Reg {
        Reg::from_bits(self.resident as u32 + 1)
    }

    /// The first temporary register (the first of the pool).
    pub fn first_temp(self) -> u32 {
        self.resident as u32 + 2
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
    /// instruction: past the program's memory and the frame (`main`
    /// starts with `ADDI r30, S` and
    /// ends with `ADDI r30, -S` when S > 0). It is the base of the first
    /// active call; each call of a procedure that calls takes
    /// [`LINK_WORDS`] more above its base.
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
        if !self.spilled {
            return write!(
                f,
                "variables in r1..r{k}, condition register r{c}, temporaries r{}..r{LAST_FREE}, r30 stack pointer, r31 link",
                c + 1
            );
        }
        let (n, words) = (self.vars, (self.vars - k) as u32);
        let mut parts = vec![format!("variables 0..{k} in r1..r{k}")];
        if words > 0 {
            let b = self.msize;
            parts.push(format!(
                "variables {k}..{n} in data words {}..={}",
                b + 1,
                b + words
            ));
        }
        if self.slots > 0 {
            parts.push(format!(
                "temporary slots in data words {}..={}",
                self.slot(0),
                self.stack_start()
            ));
        }
        parts.push(format!(
            "condition register r{c}, pool r{}..r{}, address register r{LAST_FREE}, r30 stack pointer (past the frame in main), r31 link",
            c + 1,
            LAST_FREE - 1
        ));
        f.write_str(&parts.join(", "))
    }
}
