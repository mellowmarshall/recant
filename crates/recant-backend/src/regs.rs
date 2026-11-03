//! Register allocation. Every store variable lives in one register for the
//! whole program; there is no spilling.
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
//! Every register except the variables is 0 between instructions of the
//! source program: a temporary is uncomputed before the code of its
//! statement ends, the condition register right after the come-from that
//! reads it, and r30, r31 and the stack return to 0 after each call.

use crate::Error;
use recant_emu::isa::Reg;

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
/// The data words of a compiled program: the call stack (one word per
/// active call of a procedure that calls; word 0 is never used). A deeper
/// recursion stops with `TMem`.
pub const DATA_WORDS: usize = 4096;

/// The register of store variable `i` (0-based).
pub fn var(i: usize) -> Reg {
    Reg::from_bits(i as u32 + 1)
}

/// The register layout of a module with `vars` store variables.
#[derive(Clone, Copy, Debug)]
pub struct Layout {
    vars: usize,
}

impl Layout {
    /// The layout for `vars` variables: the variables and the condition
    /// register must fit in r1..[`LAST_FREE`] (then no temporary is left).
    pub fn new(vars: usize) -> Result<Layout, Error> {
        match vars < LAST_FREE as usize {
            true => Ok(Layout { vars }),
            false => Err(Error::TooManyVariables { vars }),
        }
    }

    /// The number of variables.
    pub fn vars(self) -> usize {
        self.vars
    }

    /// The condition register.
    pub fn cond(self) -> Reg {
        var(self.vars)
    }

    /// A fresh temporary stack.
    pub fn temps(self) -> Temps {
        Temps {
            vars: self.vars,
            first: self.vars as u32 + 2,
            used: 0,
        }
    }
}

/// The expression temporaries, allocated and freed as a stack.
#[derive(Debug)]
pub struct Temps {
    vars: usize,
    first: u32,
    used: u32,
}

impl Temps {
    /// The next free temporary (it holds 0).
    pub fn alloc(&mut self) -> Result<Reg, Error> {
        let n = self.first + self.used;
        if n > LAST_FREE {
            return Err(Error::TooManyTemporaries {
                vars: self.vars,
                need: self.used + 1,
            });
        }
        self.used += 1;
        Ok(Reg::from_bits(n))
    }

    /// Free the last temporary allocated (it holds 0 again).
    pub fn free(&mut self) {
        self.used = self.used.saturating_sub(1);
    }
}
