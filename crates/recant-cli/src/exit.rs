//! The exit codes of `recant`. [`EXITS`] is the one table of them: the
//! numbers are the discriminants of [`Exit`], and `recant --help` prints
//! the table.

use std::process::ExitCode;

/// How a command ended.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Exit {
    /// The command did what it was asked.
    Ok = 0,
    #[doc = "The program has diagnostics or a required toolchain check failed."]
    Diagnostics = 1,
    /// The command line is wrong.
    Usage = 2,
    /// The run stopped.
    Stop = 3,
    /// The emulator trapped.
    Trap = 4,
    /// The emulator did not stop within the step limit.
    Limit = 5,
    /// The checked program does not compile.
    Compile = 6,
    /// A file cannot be read or written.
    Io = 7,
    /// A compiler bug: the lowered R-MIR is not well formed, or an emulator
    /// run finished with a register, BR or a data word not 0; or a profile
    /// bug: its classes do not add up to an engine's step count, or a
    /// lifted program does not write its output exactly once.
    Internal = 8,
}

/// Every exit code and what it means, in the order of the numbers.
pub const EXITS: [(Exit, &str); 9] = [
    (
        Exit::Ok,
        "success: the program is clean, printed or built, or the run finished (`profile`: both levels finished cleanly; a level that stopped gives its 3, 4 or 5, R-MIR's code first; an unclean PISA-T run gives 8 whatever R-MIR did)",
    ),
    (
        Exit::Diagnostics,
        "the program has diagnostics (R-* codes, spec/lang/DIAGNOSTICS.md); `check --prove` or `--budgets`: a contract is not proved (or there is no Z3) or an entry point is over its budget; `analyze` or `check` with #[deny(thermodynamic_loss)] (or `--deny-thermodynamic-loss`): a governed procedure is Tier B (R-NRG-004); `onnx`: the model is refused, or it does not match the ONNX Runtime record (src/onnx.rs); `doctor`: a required toolchain check failed; `bench`: a run stopped, did not reverse to its start, or the optimized run differs, or the `--baseline` file is wrong or a count regressed under `--fail-on-regression`; `diff --fail-on-regression`: TARGET regressed against BASE",
    ),
    (
        Exit::Usage,
        "usage error: a wrong command, flag, number or store, or a wrong parameter set (`profile --energy --params`)",
    ),
    (
        Exit::Stop,
        "the run stopped: `stop SAssert`, `stop SFuel`, `stop SCheck`, `stop SMem`, `stop SParked`, `stop SNull` or `stop SHorizon` (on the emulator, a false assertion's TCome is `stop SAssert`; TPark, TNull and THorizon are `stop SParked`, `stop SNull` and `stop SHorizon`; the bounds guard's TMem is `stop SMem`)",
    ),
    (
        Exit::Trap,
        "the emulator trapped otherwise (`trap TMem`: the call stack passed the data memory, not the bounds guard)",
    ),
    (Exit::Limit, "the emulator did not stop within --steps"),
    (
        Exit::Compile,
        "the checked program does not compile (too many variables or temporaries, too long), or `profile --lift` cannot lift the function, or `--cmos-rv32` cannot count it (the reason is printed, and no figure)",
    ),
    (
        Exit::Io,
        "the input cannot be read, or the output cannot be written",
    ),
    (
        Exit::Internal,
        "a compiler bug: the lowered R-MIR is not well formed, or the emulator finished `unclean`; or a profile bug: the classes do not add up to an engine's steps, or a lifted program does not write its output exactly once",
    ),
];

// the table has one row per code, in the order of the numbers
const _: () = {
    let mut i = 0;
    while i < EXITS.len() {
        assert!(EXITS[i].0 as usize == i);
        i += 1;
    }
};

impl Exit {
    /// The process exit code.
    pub fn code(self) -> ExitCode {
        ExitCode::from(self as u8)
    }
}

/// The exit-code section of the help text.
pub fn help() -> String {
    let mut o = String::from("exit codes:\n");
    for (e, what) in EXITS {
        o += &format!("  {}  {what}\n", e as u8);
    }
    o
}
