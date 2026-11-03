#![doc = include_str!("../README.md")]

pub mod exec;
pub mod flow;
pub mod op;
pub mod regs;
pub mod select;

use recant_emu::asm::{Program, assemble};
use recant_mir::invert;
use recant_mir::ir::{Dir, Instr, Module, Proc};
use recant_mir::wf::Checked;
use regs::{DATA_WORDS, LAST_FREE, Layout};
use std::fmt;

/// Why a module does not compile.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Error {
    /// More store variables than fit in registers ([`regs::Layout::new`]).
    TooManyVariables {
        /// The number of variables.
        vars: usize,
    },
    /// An expression needs more temporaries than the registers left after
    /// the variables and the condition register.
    TooManyTemporaries {
        /// The number of variables.
        vars: usize,
        /// The temporaries live at once at the point that failed.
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
    /// offset (`ADDI r31`, a signed 16-bit immediate) or a branch offset
    /// (16 bits for `BNZ`/`CBNZ`, 26 for `BRA`/`CBRA`) does not fit.
    TooFar {
        /// What does not fit.
        msg: String,
    },
}

impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Error::TooManyVariables { vars } => write!(
                f,
                "{vars} variables: at most {} fit in registers",
                LAST_FREE - 1
            ),
            Error::TooManyTemporaries { vars, need } => write!(
                f,
                "with {vars} variables, an expression needs {need} temporaries at once, more than registers r{}..r{LAST_FREE}",
                vars + 2
            ),
            Error::OutOfOrder { proc } => write!(
                f,
                "{proc}: a link or call passes the store out of register order"
            ),
            Error::TooFar { msg } => write!(f, "the program is too long: {msg}"),
        }
    }
}

impl std::error::Error for Error {}

/// A piece of code a compiled program contains: `main`, or a procedure of
/// the table run forward (`call`) or backward (`uncall`, statically
/// inverted code).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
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

    /// The R-MIR code of the target: `main`, the procedure, or its inverse.
    fn code(self, m: &Module) -> Option<Proc> {
        match self {
            Target::Main => Some(m.main.clone()),
            Target::Proc(i, Dir::Forward) => m.procs.get(i).cloned(),
            Target::Proc(i, Dir::Backward) => m.procs.get(i).map(invert::proc),
        }
    }
}

/// A compiled program: PISA-T v0.1 assembly text, and the program
/// `recant_emu::asm` makes of it.
#[derive(Clone, Debug)]
pub struct Compiled {
    /// The assembly text.
    pub asm: String,
    /// The assembled program.
    pub program: Program,
    /// The number of store variables (in r1..rn).
    pub vars: usize,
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

/// Compile a checked module: `main` first (it starts at program index 0
/// and ends at the `HALT` labelled `main_halt`), then every procedure and
/// inverted procedure it can reach, each entered only by a call.
pub fn compile(c: &Checked) -> Result<Compiled, Error> {
    let m = c.module();
    let layout = Layout::new(m.vars.len())?;
    // the targets in the order they are found, from main
    let mut found = vec![Target::Main];
    let mut body = String::new();
    let mut links = Vec::new();
    let mut k = 0;
    while let Some(&t) = found.get(k) {
        k += 1;
        let Some(code) = t.code(m) else {
            continue;
        };
        body += &format!("; {} ({})\n", t.prefix(), code.name);
        let e = flow::ProcCode::emit(&code, t, layout)?;
        body += &e.text;
        links.extend(e.links);
        for c in callees(&code) {
            if !found.contains(&c) {
                found.push(c);
            }
        }
    }
    let n = m.vars.len();
    let header = format!(
        "; R-MIR compiled by recant-backend: variables in r1..r{n}, condition register r{}, temporaries r{}..r{LAST_FREE}, r30 stack pointer, r31 link\n.mem {DATA_WORDS}\n",
        n + 1,
        n + 2
    );
    let asm = header + &body;
    let too_far = |msg: String| Error::TooFar { msg };
    // the assembler checks the branch offsets; an ADDI immediate it takes
    // up to 65535, so check the link offsets here
    let program = assemble(&asm).map_err(|e| too_far(e.to_string()))?;
    for (to, from) in links {
        let at = |l: &str| program.labels.get(l).map(|&i| i64::from(i));
        let (Some(a), Some(b)) = (at(&to), at(&from)) else {
            return Err(too_far(format!("no label {to} or {from}")));
        };
        if i16::try_from(a - b).is_err() {
            return Err(too_far(format!("`ADDI r31, {to} - {from}` is {}", a - b)));
        }
    }
    Ok(Compiled {
        asm,
        program,
        vars: n,
    })
}
