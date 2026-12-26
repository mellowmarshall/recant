//! Shared CLI subcommand and flag registry for parsing, completions, and man pages.

use crate::{args_check, args_cost, args_harness, args_lint, args_netlist, args_onnx, args_test};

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
        flags: &["--name=", "--edition=", "--template=", "--json"],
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
        name: "doctor",
        summary: "Verify installed Recant toolchain binaries, stdlib, pinned Z3, and optional tools",
        choices: &[],
        flags: &["--json", "--project=", "--strict"],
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
        name: "run",
        summary: "Execute main forward or backward on R-MIR or the PISA-T emulator",
        choices: &[],
        flags: &[
            "--opt",
            "--opt-pebble",
            "--opt-park",
            "--opt-sched",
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
        summary: "Infer static worst-case event counts and check entry-point budgets",
        choices: &[],
        flags: args_cost::FLAGS,
    },
    CommandSpec {
        name: "netlist",
        summary: "Emit tool-free 2LAL CMOS Verilog or optical Clements MZI netlists from a Recant program",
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
        ("check" | "lint", "--format") => &["human", "json", "sarif"],
        ("test", "--format") => &["human", "json", "sarif", "junit"],
        ("lint", "--rule" | "--exclude") => &crate::lint::RULE_VALUES,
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

/// Return a short description for a CLI flag name (without trailing `=`).
pub fn flag_summary(flag: &str) -> &'static str {
    match flag {
        "--max-events" => "Maximum retained debugger events (default 100000)",
        "--commands" => "Run debugger or REPL commands separated by semicolons or newlines",
        "--script" => "Read debugger or REPL commands from FILE, or - for stdin",
        "--load" => "Load an edition 2027 source file into the REPL session",
        "--check" => {
            "Check formatting (fmt), binding drift against --out (bindgen), or doc links and coverage (doc --check) without writing"
        }
        "--doc" => {
            "Run fenced recant or rc doc-tests in comments instead of // run: vectors (test)"
        }
        "--test" => {
            "Check and execute fenced recant or rc doc-tests in documentation comments (doc)"
        }
        "--deny-missing-docs" => {
            "Imply --check and fail when any module or item lacks doc comments (doc)"
        }
        "--save-baseline" => "Write a recant.bench.v1 benchmark baseline JSON snapshot to FILE",
        "--baseline" => {
            "Compare benchmark counts against a saved recant.bench.v1 baseline JSON file"
        }
        "--write" => "Write canonical source formatting in place",
        "--diff" => {
            "Print a unified diff to canonical source formatting (fmt), of binding drift (bindgen --check), or of verified lint rewrites (lint)"
        }
        "--stdin-filepath" => {
            "Name stdin (-) in fmt diagnostics, diffs and JSON (also lint and check, where it resolves imports), or in the cost report, where it resolves imports and the project, or in mir, where it resolves imports, or in build, where it resolves imports and the project, or in bindgen, where it resolves imports, or in run, where it resolves imports, or in profile, where it resolves imports and the project, or in analyze, where it resolves imports and the project, or in fuzz, where it resolves imports and the project, or in bench, where it resolves imports and the project, or in harness, where it resolves imports and the project, or in debug, where it resolves imports and the project, or in diff, where it names the stdin side and resolves its imports and project, or in doc, where it names the module and resolves its imports, links and project, or in test, where it names the module and resolves its imports, doc-tests and project"
        }
        "--name" => "Override project or binding name prefix",
        "--lang" => {
            "Select target binding language (c, rust, python or py, cpp or c++, go, ts or typescript, js or javascript)"
        }
        "--edition" => "Select the project edition (2026 or 2027)",
        "--template" => {
            "Select the init template (minimal, crypto, dsp, ecc or lib; all but minimal need 2027)"
        }
        "--markdown" => "Emit Markdown tables",
        "--dot" => "Emit Graphviz R-MIR control flow with procedure clusters",
        "--proc" => "Show only the named procedure (main or a procedure)",
        "--stats" => {
            "Count instructions and kinds (mir: per procedure; build: PISA-T families and registers)"
        }
        "--callgraph" => "Show procedure call and uncall edges with counts",
        "--replay" => {
            "Check one comma-separated fuzz store or named { PATH = VALUE, ... } store, without shrinking"
        }
        "--iterations" => "Number of fuzz iterations or timed bench iterations",
        "--warmup" => "Untimed bench iterations before timing (default 3)",
        "--compare-opt" => "Time the baseline and optimized program and require equal results",
        "--fail-on-regression" => "Exit 1 when bench or diff finds a regression",
        "--max-regression-pct" => {
            "Allowed count growth in percent before --fail-on-regression fails (default 0)"
        }
        "--round-trip" => "Run backward after forward and require the start store back",
        "--seed" => "Deterministic PRNG seed for fuzzing",
        "--corpus" => "Replay DIR/*.seed before fuzzing and save a new failure there",
        "--no-shrink" => "Report the raw failing fuzz input without shrinking",
        "--max-attempts" => "Cap fuzz attempts, rejected inputs included (default 128*N+1024)",
        "--max-steps" => "Maximum forward or backward execution steps",
        "--json" => "Emit machine-readable JSON output",
        "--format" => {
            "Select output format (human, json, sarif; test also junit; doc: md, html, both)"
        }
        "--list" => "List the selected test files and vector counts without running them",
        "--fail-fast" | "-x" => "Stop after the first failing file (check or test)",
        "--library" => "Check modules with no main entry point",
        "--prove" => "Prove procedure contracts with Z3",
        "--explain" => "Show counterexamples for refuted contracts",
        "--budgets" => "Check entry points against a budget file",
        "--params" => "Select energy calibration parameter file",
        "--engine" => "Select execution engine",
        "--against" => {
            "bench --engine native: the C99 reference to time against, given the input words as decimal arguments"
        }
        "--filter" => "Select paths containing a substring",
        "--rule" => "Select lint names or codes LINT-001 to LINT-027 (repeatable, comma-separated)",
        "--exclude" => {
            "Exclude lint names or codes LINT-001 to LINT-027 (repeatable, comma-separated)"
        }
        "--fix" => "Apply verified thermodynamic lint rewrites",
        "--vectors" => "Path to golden vector file",
        "--opt" => {
            "Optimize R-MIR before lowering or execution; fuzz and test compare both versions"
        }
        "--opt-pebble" => {
            "mir, build, run, profile: after --opt, burn a clean ancilla of main in place of its uncompute when the calibrated price picks it and Z3 proves it"
        }
        "--opt-park" => {
            "mir, build, run, profile: apply Pass 2 idle-register parking with UNCALIBRATED [I] defaults when budgets hold and Z3 proves it"
        }
        "--opt-sched" => {
            "mir, build, run, profile: apply the Pass 3 reversible R-MIR DAG scheduler (standalone or after --opt / --opt-pebble / --opt-park)"
        }
        "--consts" => "Export evaluated top-level scalar and 1D array constants in bindings",
        "-o" => "Write the output to a file (build: PISA-T assembly; mir: the selected R-MIR form)",
        "--invert" => {
            "Show the inverse R-MIR: main as run --backward runs it, or the --proc procedure as uncall runs it"
        }
        "--emit" => "build: the output form, PISA-T assembly (asm, the default) or native C99 (c)",
        "--msize" => "Data memory size in 32-bit words",
        "--store" => "Initial store words (comma-separated)",
        "--set" => {
            "Set one declared global, field or element by name (PATH=VALUE, repeatable; fuzz pins it)"
        }
        "--named" => {
            "Decode declared globals (run: final store; debug: every status; fuzz: counterexample)"
        }
        "--input" => "Input stream words (comma-separated)",
        "--trace" => "Emit source-mapped execution steps and stop backtraces (mir only)",
        "--trace-limit" => {
            "Maximum retained trace events (positive integer, default 1000; requires --trace)"
        }
        "--backward" => "Run the inverse program backward",
        "--fuel" => "R-MIR interpreter call fuel limit",
        "--budget" => "R-MIR interpreter loop iteration budget",
        "--steps" => "PISA-T emulator step limit",
        "--lift" => "Lift named function from an LLVM IR file",
        "--energy" => "Report energy figure against CMOS",
        "--core" => {
            "profile: the cycle-accurate Recant-Core ledger of the PISA-T run, priced at the --params set's clock pick"
        }
        "--cmos-ops" => "Reference CMOS operation count",
        "--cmos-rv32" => "Measure CMOS ops on RV32IM from crate root",
        "--deny-thermodynamic-loss" => "Refuse Tier B procedures with R-NRG-004",
        "--emit-rc" => "Write emitted reversible .rc source to path",
        "--target" => "Select netlist synthesis target (cmos or optical; default cmos)",
        "--width" => "Netlist word width in bits (1..=32, default 32)",
        "--zero" => "Comma-separated ancilla variables fixed to 0 at start",
        "--top" => "Override top-level Verilog module name",
        "--verify" => "Verify forward and reverse netlist outputs against // run: vectors",
        "--verify-ort" => "Verify model outputs against ONNX Runtime TSV",
        "--row" => "Select ONNX Runtime TSV row index",
        "--out" => "Write generated output to file or directory",
        "--project" => {
            "Also check a project's recant.toml, .rc sources, energy files (budgets, params, energy.lock), test.roots and [dependencies]"
        }
        "--strict" => "Fail on optional tool checks too",
        "--summary" => "Leave out per-statement R-NRG-001 notes (cost)",
        "--zero-burn" => {
            "Refuse each selected procedure that erases bits or is unbounded (cost), any BURN (build, bindgen), any R-MIR burn or unburn in the module or the selected procedure body (mir), or in the module before it runs (run, fuzz, bench), is traced (debug) or is counted (profile, analyze), or in TARGET before measuring (diff), fail each file or doc-test whose R-MIR burns or unburns (test), or each such doc-test (doc --test), or report each burn or unburn as R-NRG-003 (check), or reject a candidate that holds one (harness)"
        }
        _ => "Command option",
    }
}
