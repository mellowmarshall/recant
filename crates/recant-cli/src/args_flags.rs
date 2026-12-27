//! Shared CLI subcommand and flag registry for parsing, completions, and man pages.

use crate::{
    args_check, args_cost, args_fix, args_harness, args_lint, args_netlist, args_onnx, args_test,
};

/// Metadata for one `recant` subcommand.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct CommandSpec {
    /// Subcommand name.
    pub name: &'static str,
    /// One-line description.
    pub summary: &'static str,
    /// Fixed positional argument choices, if any.
    pub choices: &'static [&'static str],
    /// Accepted flags; a trailing `=` marks a flag that takes a value.
    pub flags: &'static [&'static str],
}

/// Every real `recant` subcommand in CLI order.
pub const COMMANDS: &[CommandSpec] = &[
    CommandSpec {
        name: "debug",
        summary: "Inspect execution with reversible steps, breakpoints and watches",
        choices: &[],
        flags: crate::debug::args::FLAGS,
    },
    CommandSpec {
        name: "fmt",
        summary: "Format source to stdout, check formatting, or write canonical files",
        choices: &[],
        flags: &[
            "--check",
            "--write",
            "--diff",
            "--json",
            "--stdin-filepath=",
        ],
    },
    CommandSpec {
        name: "init",
        summary: "Initialize a Recant project from a minimal, crypto, dsp, ecc or lib template",
        choices: &[],
        flags: &["--name=", "--edition=", "--template=", "--agent", "--json"],
    },
    CommandSpec {
        name: "check",
        summary: "Check Recant files or directories, optionally proving contracts or budgets",
        choices: &[],
        flags: args_check::FLAGS,
    },
    CommandSpec {
        name: "test",
        summary: "Discover and run .rc test vectors across MIR and PISA-T engines",
        choices: &[],
        flags: args_test::FLAGS,
    },
    CommandSpec {
        name: "lint",
        summary: "Check .rc sources for avoidable thermodynamic costs",
        choices: &[],
        flags: args_lint::FLAGS,
    },
    CommandSpec {
        name: "fix",
        summary: "Apply verified lint rewrites and canonical formatting in one idempotent pass",
        choices: &[],
        flags: args_fix::FLAGS,
    },
    CommandSpec {
        name: "doc",
        summary: "Generate Markdown, HTML, or JSON docs for contracts, secrecy, and energy bounds",
        choices: &[],
        flags: crate::doc::FLAGS,
    },
    CommandSpec {
        name: "harness",
        summary: "Gate a candidate kernel on static checks, golden vectors, proofs, and budgets",
        choices: &[],
        flags: args_harness::FLAGS,
    },
    CommandSpec {
        name: "laws",
        summary: "List the built-in Recant laws L1 through L12",
        choices: &[],
        flags: &["--json"],
    },
    CommandSpec {
        name: "editions",
        summary: "List supported Recant language editions and the default edition",
        choices: &[],
        flags: &["--json"],
    },
    CommandSpec {
        name: "targets",
        summary: "List target architectures, aliases, clock phases, commands and provenance",
        choices: &[],
        flags: &["--json"],
    },
    CommandSpec {
        name: "doctor",
        summary: "Verify installed Recant toolchain binaries, stdlib, pinned Z3, and optional tools",
        choices: &[],
        flags: &["--json", "--project=", "--strict", "--agent"],
    },
    CommandSpec {
        name: "mir",
        summary: "Print a program's lowered R-MIR representation",
        choices: &[],
        flags: &[
            "--opt",
            "--opt-pebble",
            "--opt-park",
            "--opt-sched",
            "--dot",
            "--json",
            "--proc=",
            "--stats",
            "--callgraph",
            "--invert",
            "--zero-burn",
            "-o=",
            "--stdin-filepath=",
        ],
    },
    CommandSpec {
        name: "bindgen",
        summary: "Generate C99, C++20, Go, safe Rust or Python 3 host bindings for a Recant kernel",
        choices: &[],
        flags: &[
            "--lang=",
            "--target=",
            "--out=",
            "--name=",
            "--opt",
            "--consts",
            "--check",
            "--json",
            "--zero-burn",
            "--diff",
            "--stdin-filepath=",
        ],
    },
    CommandSpec {
        name: "build",
        summary: "Compile a Recant program to PISA-T assembly or native C99",
        choices: &[],
        flags: &[
            "-o=",
            "--emit=",
            "--target-arch=",
            "--opt",
            "--opt-pebble",
            "--opt-park",
            "--opt-sched",
            "--msize=",
            "--budgets=",
            "--stats",
            "--json",
            "--zero-burn",
            "--stdin-filepath=",
        ],
    },
    CommandSpec {
        name: "cgen",
        summary: "Emit native C99 with the same checks as build --emit c",
        choices: &[],
        flags: &[
            "-o=",
            "--target-arch=",
            "--opt",
            "--opt-pebble",
            "--opt-park",
            "--opt-sched",
            "--budgets=",
            "--stdin-filepath=",
        ],
    },
    CommandSpec {
        name: "run",
        summary: "Execute main forward or backward on R-MIR or the PISA-T emulator",
        choices: &[],
        flags: &[
            "--opt",
            "--opt-pebble",
            "--opt-park",
            "--opt-sched",
            "--target-arch=",
            "--trace",
            "--trace-limit=",
            "--json",
            "--named",
            "--store=",
            "--set=",
            "--input=",
            "--backward",
            "--round-trip",
            "--engine=",
            "--fuel=",
            "--budget=",
            "--steps=",
            "--zero-burn",
            "--stdin-filepath=",
        ],
    },
    CommandSpec {
        name: "profile",
        summary: "Count R-MIR and PISA-T steps by class, with an optional energy multiplier or Recant-Core ledger",
        choices: &[],
        flags: &[
            "--lift=",
            "--store=",
            "--set=",
            "--input=",
            "--fuel=",
            "--budget=",
            "--steps=",
            "--opt",
            "--opt-pebble",
            "--opt-park",
            "--opt-sched",
            "--json",
            "--energy",
            "--core",
            "--params=",
            "--cmos-ops=",
            "--cmos-rv32=",
            "--zero-burn",
            "--stdin-filepath=",
        ],
    },
    CommandSpec {
        name: "analyze",
        summary: "Attribute energy cost and thermodynamic tier per procedure and source line",
        choices: &[],
        flags: &[
            "--lift=",
            "--opt",
            "--store=",
            "--set=",
            "--input=",
            "--fuel=",
            "--budget=",
            "--steps=",
            "--json",
            "--params=",
            "--cmos-ops=",
            "--cmos-rv32=",
            "--deny-thermodynamic-loss",
            "--zero-burn",
            "--stdin-filepath=",
        ],
    },
    CommandSpec {
        name: "diff",
        summary: "Compare instructions, energy, cost bounds, and proofs across two files or git revisions",
        choices: &[],
        flags: &[
            "--json",
            "--markdown",
            "--params=",
            "--stdin-filepath=",
            "--prove",
            "--opt",
            "--zero-burn",
            "--set=",
            "--store=",
            "--fuel=",
            "--budget=",
            "--steps=",
            "--fail-on-regression",
            "--max-regression-pct=",
        ],
    },
    CommandSpec {
        name: "cost",
        summary: "Infer worst-case costs, compare target models, audit charge and check budgets",
        choices: &[],
        flags: args_cost::FLAGS,
    },
    CommandSpec {
        name: "netlist",
        summary: "Emit CMOS or optical netlists and check cross-target equivalence and timing",
        choices: &[],
        flags: args_netlist::FLAGS,
    },
    CommandSpec {
        name: "onnx",
        summary: "Import and verify a QDQ-quantized ONNX model as reversible R-MIR",
        choices: &[],
        flags: args_onnx::FLAGS,
    },
    CommandSpec {
        name: "fuzz",
        summary: "Fuzz contracts, reversal, engines and optimizer equivalence with shrinking",
        choices: &[],
        flags: &[
            "--opt",
            "--replay=",
            "--set=",
            "--named",
            "--iterations=",
            "--seed=",
            "--engine=",
            "--max-steps=",
            "--corpus=",
            "--no-shrink",
            "--max-attempts=",
            "--json",
            "--zero-burn",
            "--stdin-filepath=",
        ],
    },
    CommandSpec {
        name: "bench",
        summary: "Verify and time a program on R-MIR, PISA-T or natively, optionally against the optimizer or C",
        choices: &[],
        flags: crate::bench::args::FLAGS,
    },
    CommandSpec {
        name: "spatial",
        summary: "Check, run, retime or benchmark Edition 2028 programs, emit C11, bindings or netlists, or report spatial signoff",
        choices: crate::spatial::args::ACTIONS,
        flags: crate::spatial::args::FLAGS,
    },
    CommandSpec {
        name: "repl",
        summary: "Evaluate, define and run edition 2027 code forward and backward in a live scratchpad",
        choices: &[],
        flags: crate::repl::args::FLAGS,
    },
    CommandSpec {
        name: "completions",
        summary: "Generate shell completion scripts for bash, zsh, or fish",
        choices: &["bash", "zsh", "fish"],
        flags: &[],
    },
    CommandSpec {
        name: "man",
        summary: "Generate roff man(7) manual pages for Recant CLI tools",
        choices: &["recant", "recant-emu", "recant-fmt", "recant-lsp"],
        flags: &["--out="],
    },
];

/// Return the accepted flags for `cmd` (trailing `=` means the flag takes a value).
pub fn flags(cmd: &str) -> &'static [&'static str] {
    COMMANDS
        .iter()
        .find(|spec| spec.name == cmd)
        .map_or(&[], |spec| spec.flags)
}

/// Return discrete value choices for a value-taking flag on `cmd`.
pub fn flag_values(cmd: &str, flag: &str) -> &'static [&'static str] {
    match (cmd, flag) {
        ("spatial", "--fabric") => crate::spatial::args::FABRICS,
        ("spatial", "--pipeline") => crate::spatial::args::PIPELINES,
        ("check" | "lint", "--format") => &["human", "json", "sarif"],
        ("test", "--format") => &["human", "json", "sarif", "junit"],
        ("lint" | "fix", "--rule" | "--exclude") => &crate::lint::RULE_VALUES,
        ("doc", "--format") => &["md", "html", "both"],
        ("bindgen", "--lang") => &[
            "c",
            "rust",
            "python",
            "py",
            "cpp",
            "c++",
            "go",
            "ts",
            "typescript",
            "js",
            "javascript",
        ],
        ("bindgen", "--target") => &["host", "aarch64", "x86_64", "thumbv7em"],
        ("run" | "build" | "cgen" | "netlist" | "cost", "--target-arch") => {
            crate::target_arch::names(cmd == "cost")
        }
        ("build", "--emit") => &["asm", "c"],
        ("init", "--edition") => &["2026", "2027"],
        ("init", "--template") => &crate::init_templates::Template::NAMES,
        ("run" | "test", "--engine") => &["mir", "emu", "both", "native"],
        ("bench", "--engine") => &["mir", "emu", "both", "native"],
        ("fuzz" | "doc", "--engine") => &["mir", "emu", "both"],
        ("repl", "--engine") => &["mir", "emu"],
        ("netlist", "--target") => &["cmos", "optical"],
        _ => &[],
    }
}

#[doc = "Return a short description for a CLI flag name (without trailing `=`)."]
pub fn flag_summary(flag: &str) -> &'static str {
    crate::args_flag_docs::summary(flag)
}
