//! The command line, read by hand (no argument-parsing dependency, as
//! recant-emu's CLI): one command, one file, and the command's flags. A flag
//! of another command, a flag given twice, or a second file is a usage
//! error. After `--` every argument is a file; `-` is a file named `-`.

use crate::args_harness::{self, HarnessCmd, USAGE as HARNESS_USAGE};
use crate::args_lint::{self, LintCmd, USAGE as LINT_USAGE};
use crate::args_onnx::{self, OnnxCmd};
use crate::args_test::{self, TestCmd, USAGE as TEST_USAGE};
use crate::completions::{self, CompletionsCmd, USAGE as COMPLETIONS_USAGE};
use crate::diff;
use crate::doc::{self, USAGE as DOC_USAGE};
use crate::man::{self, ManCmd, USAGE as MAN_USAGE};
use crate::sarif::OutputFormat;
use recant_emu::step::DEFAULT_STEPS;
use recant_energy::DEFAULT_PATH;
use recant_syntax::runs::{DEFAULT_BUDGET, DEFAULT_FUEL, store, word};
use std::path::Path;

#[path = "doctor.rs"]
pub(crate) mod doctor;

/// Why `profile --energy --lift` needs `--cmos-ops`: the default N_CMOS
/// (crates/recant-energy/src/lib.rs) is known to be wrong for lifted code.
pub const LIFT_NEEDS_CMOS_OPS: &str = "an energy figure (`profile --energy`, `analyze`) with `--lift` needs `--cmos-rv32 CRATE.rs` (the count measured on RV32IM) or `--cmos-ops N`: a lifted program's forward count is not the CMOS program's operation count (lifted ChaCha has 158 forward operations for the round's 12, #142 stage 2), so the CMOS count must be measured or given";

/// What a usage error message ends with.
pub const HINT: &str = "(`recant --help` prints the usage)";

/// Why `analyze --opt` needs `--lift`.
pub const ANALYZE_OPT_NEEDS_LIFT: &str = "`analyze --opt` needs `--lift`: a native program's cost sites are the lines of its source, and an optimized program's statements are not";

/// The synopsis and flags (`exit::help` adds the exit codes).
pub fn usage() -> String {
    format!(
        "usage:
  recant init [DIR] [--name NAME]
  recant check FILE.rc [--json | --format sarif] [--prove [--explain]] [--budgets FILE] [--params PARAMS]
{TEST_USAGE}{LINT_USAGE}{DOC_USAGE}  recant harness CANDIDATE.rc --vectors VECTORS.txt --budgets BUDGETS.txt [--params PARAMS]
                 [--prove] [--json]
  recant laws [--json]
  recant editions [--json]
  recant doctor [--json]
  recant mir FILE.rc [--opt]
  recant build FILE.rc [-o OUT.s] [--opt] [--msize N] [--budgets FILE]
  recant run FILE.rc [--store W,W,...] [--backward] [--engine mir|emu]
                     [--fuel N] [--budget N] [--steps N] [--opt]
  recant profile FILE [--lift FUNC] [--store W,W,...] [--fuel N] [--budget N]
                      [--steps N] [--opt] [--json]
                      [--energy [--params PARAMS] [--cmos-ops N | --cmos-rv32 CRATE.rs]]
  recant analyze FILE [--lift FUNC [--opt]] [--store W,W,...] [--fuel N] [--budget N]
                      [--steps N] [--json] [--params PARAMS]
                      [--cmos-ops N | --cmos-rv32 CRATE.rs] [--deny-thermodynamic-loss]
  recant diff BASE TARGET [--json | --markdown] [--params PARAMS] [--prove]
  recant cost FILE [--lift FUNC] [--json] [--budgets FILE] [--params PARAMS]
  recant onnx FILE.onnx [--json] [--emit-rc OUT.rc] [--verify-ort RECORD.tsv [--row N]]
  recant fuzz FILE.rc [--iterations N] [--seed S] [--engine mir|emu|both] [--max-steps K] [--json]
{COMPLETIONS_USAGE}{MAN_USAGE}  recant --help

  After `--` every argument is a file; `-` is a file named `-`.
  init       write recant.toml and src/main.rc in DIR (default .)
  Projects use recant.toml for package imports, test roots and energy defaults.
  std/ imports use RECANT_STDLIB, scoped examples above the source, or the compiler checkout.
  Paths in recant.toml are relative to that file. Explicit options override project defaults.

  check      parse and check; diagnostics to stderr as FILE:LINE:COL: ID NAME: MESSAGE
  --json     instead, the diagnostics as recant-syntax's JSON array on stdout ([] when clean),
             each with its fix hint and laws; with --prove or --budgets, one verdict object
             (src/check_gate.rs states it); the exit is 0 only when every check passes
  --prove    check: prove each procedure's requires/ensures contract by the spec certificate with
             the pinned Z3 (RECANT_TOOLS); no Z3, or a contract refuted or undecided, fails the check
             (src/check_prove.rs states the run each claim is for)
  --explain  check: show the counterexample for a refuted contract. Requires --prove.
  --deny-thermodynamic-loss analyze: put every procedure under #[deny(thermodynamic_loss)]: a
             procedure that is Tier B at PISA-T on the run (M below 1 at every eta of the set) is
             refused with R-NRG-004, its M, eta* and erasure and costliest lines (exit 1);
             check honors the attribute on each run line (src/analyze_deny.rs states the gate)
{HARNESS_USAGE}  laws       the built-in laws L1 to L12, their status, passes and codes (--json: spec/lang/laws.json)
  editions   the supported language editions and the default edition
  mir        print the program's R-MIR
  build      print the PISA-T assembly, or write it to OUT.s with -o
  --budgets F build, cost, check: the entry-point budgets (default config/energy.budgets at the program's
             repository root, the nearest directory above it that holds one; programs are named
             by their path from that root; src/energy_budget.rs states the format); an entry point over
             its budget, or with a budget and no worst case, is refused (exit 1, R-NRG codes);
             check: F is required, and the verdict names each budgeted entry point
  --msize N  build: the data memory's size, words 0 .. N, below the frame and stack;
             required for a program that uses the data memory (recant-backend README,
             The data memory); run --engine emu takes it from --store
  run        run main and print the result as a run line writes it: the final store
             [w0, w1, ...], or `stop REASON`; on the emulator also `trap TRAP`,
             `unclean [w0, ...]` or `limit N`
  fuzz       test deterministic inputs (default 256, seed 0x524543414E540001, engine both).
             Keep scope slots zero; filter requires, then check ensures and reverse execution.
             --max-steps is a hard bound per engine run (default 100000); raw memory size
             comes from the first // run: line. Rejected inputs stop at 128*iterations+1024 attempts.
  profile    run main forward on both engines and count each step by class at R-MIR
             and PISA-T level, with u, the burn fraction, the spills and ancillas
             (crates/recant-cli/src/profile.rs defines each; src/profile_json.rs
             states the --json schema)
  analyze    profile's runs, each step given to the procedure it runs in: per procedure,
             the energy figure of its steps with its callees', its tier (A: pays over the
             parameters' ranges, B: never, or depends on eta) and, for B and depends, the
             source lines that carry its cost; labelled by the parameter set (CALIBRATED where the
             gate is closed at its pick, else UNCALIBRATED; with its [I] inputs either way; src/analyze.rs states the rules,
             src/analyze_json.rs the --json schema)
  cost       each procedure's worst-case event counts, inferred from the R-MIR with no run
             (crates/recant-mir/src/cost.rs states the classes; unbounded, with the reason, where
             no bound is proven), priced in aJ by the parameter set and labelled by it
             (CALIBRATED where the gate is closed at its pick, else UNCALIBRATED), each statement's
             events as R-NRG-001 notes
             and the budgets' refusals (src/cost.rs states the --json schema)
  onnx       import a QDQ-quantized ONNX model (recant-onnx): its input and output quantization,
             its stages, ROM and store, and its R-MIR checked well formed; --json: one object
             (src/onnx_json.rs states the schema); exit 1 when a check against the record fails
  --emit-rc P onnx: write the emitted reversible .rc source to P, after it parses, checks and
             lowers to well-formed R-MIR
  --verify-ort R onnx: R is an ONNX Runtime record (crates/recant-onnx/data/*_ort.tsv): the golden
             on every row against ORT's int8 tensors and float outputs, bit for bit; and row N
             (--row N, the data row from 0, default 0) run on R-MIR forward, then backward to
             its start store, with every hidden and scratch word 0 and parked NullZero
  --lift F   profile, analyze, cost: FILE is LLVM IR and F a function in it, lifted by
             recant-lift; --store then gives F's arguments; with --opt, optimized under the
             lifter's entry contract and proved by the lift or lift-mem-opt certificate, a whole run with no
             compute/uncompute halves (u = 0; src/profile_opt.rs states it); its label says
             whether it was proved, refused (run as lifted) or, without Z3, not certified
  --json     profile: the profile as JSON
  --energy   profile: instead, the energy figure against CMOS from the counts, per eta, as
             low-high ranges, labelled by the parameter set, with the tags that carry it (crates/recant-energy
             states the model; src/profile_energy.rs the --json schema)
  --params P --energy, analyze, cost, check --budgets or #[deny(thermodynamic_loss)]: the parameter set file (default {DEFAULT_PATH}: the stage-2
             set at the 10 MHz pick, CALIBRATED with the gate closed; crates/recant-energy/params/stage2_1mhz.params
             is the 1 MHz pick, UNCALIBRATED with the gate open)
  --cmos-ops N --energy, analyze: the CMOS program's operation count (default: the forward count
             of each level; analyze: main's); with --lift, this or --cmos-rv32 is required:
             a lifted forward count is not the CMOS count
  --cmos-rv32 C --energy, analyze, with --lift: N_CMOS measured, the instructions F retires
             on RV32IM (Baseline A's PicoRV32 in Icarus Verilog), F built from the crate root
             C.rs that FILE was made from (crates/recant-baseline/src/kernel.rs states the
             method and its limits); a function it cannot count is refused, with no figure
  --store    the start store, one word (decimal or 0x hex) per variable (default all 0);
             a program that uses the data memory may add its words: W,W m W,W
  --backward run the inverse program (from a final store back to the start)
  --engine   mir: the R-MIR interpreter (default); emu: the compiled program on recant-emu
  --fuel N   R-MIR only (run --engine mir, profile): core.bend fuel (default {DEFAULT_FUEL})
  --budget N R-MIR only (run --engine mir, profile): core.bend iteration budget (default {DEFAULT_BUDGET})
  --steps N  emulator only (run --engine emu, profile): the step limit, a word (default {DEFAULT_STEPS})
  --opt      mir, build, run, profile (analyze: with --lift, above): first optimize the R-MIR (recant-opt: update operands by
             e-graph, then linear regions), each rewrite kept only when neither the
             R-MIR nor the PISA-T count rises and one falls;
             with the pinned Z3 (RECANT_TOOLS) each kept rewrite must be proved by the
             rewrite certificate, else it is refused; without Z3 the rewrites are only
             checked by sampling, and a warning on stderr says they are not certified
"
    )
}

/// Which engine runs the program.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Engine {
    /// The R-MIR interpreter (core.bend's `exec`, with fuel and budget).
    Mir,
    /// The compiled program on the emulator (no fuel, a step limit).
    Emu,
}

/// How to run a program.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RunOpts {
    /// The start store; `None` is all 0.
    pub store: Option<Vec<u32>>,
    /// Run the inverse program.
    pub backward: bool,
    /// The engine.
    pub engine: Engine,
    /// The fuel (R-MIR).
    pub fuel: u32,
    /// The iteration budget (R-MIR).
    pub budget: u32,
    /// The step limit (emulator).
    pub steps: u64,
}

/// A command.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Cmd {
    /// Initialize a project.
    Init(crate::init::Args),
    #[doc = "Compare two source files or revisions."]
    Diff(diff::Args),
    #[doc = "Bounded reversible property fuzzing."]
    Fuzz(crate::fuzz::Args),
    #[doc = "Check the installed Recant toolchain."]
    Doctor(doctor::Args),
    /// `check FILE ...` (`crate::check_gate`).
    Check(CheckCmd),
    #[doc = "Check Recant source for avoidable thermodynamic costs."]
    Lint(LintCmd),
    /// `laws [--json]`.
    Laws {
        /// As spec/lang/laws.json.
        json: bool,
    },
    #[doc = "The edition registry listing."]
    Editions {
        #[doc = "Write JSON output."]
        json: bool,
    },
    /// `mir FILE [--opt]`.
    Mir {
        /// The file.
        file: String,
        /// Rewrite the linear regions first.
        opt: bool,
    },
    /// `build FILE [-o OUT] [--opt] [--msize N]`.
    Build {
        /// The file.
        file: String,
        /// The output file; `None` is stdout.
        out: Option<String>,
        /// Rewrite the linear regions first.
        opt: bool,
        /// The data memory's size (required when the program uses it).
        msize: Option<u32>,
        /// The budget file (`crate::energy_budget`).
        budgets: Option<String>,
    },
    /// `run FILE ...`.
    Run {
        /// The file.
        file: String,
        /// The options.
        opts: RunOpts,
        /// Rewrite the linear regions first.
        opt: bool,
    },
    /// `profile FILE ...` (both engines, forward: `opts.engine` and
    /// `opts.backward` are not used).
    Profile {
        /// The file.
        file: String,
        /// The lifted function, when FILE is LLVM IR.
        lift: Option<String>,
        /// The store, fuel, budget and step limit.
        opts: RunOpts,
        /// Rewrite the linear regions first.
        opt: bool,
        /// The profile as JSON.
        json: bool,
        /// The energy figure instead of the profile (`--energy`).
        energy: Option<EnergyOpts>,
    },
    /// `analyze FILE ...` (`crate::analyze`).
    Analyze {
        /// The file.
        file: String,
        /// The lifted function, when FILE is LLVM IR.
        lift: Option<String>,
        /// With `lift`, optimize it under its entry contract
        /// (`crate::profile_opt`).
        opt: bool,
        /// The store, fuel, budget and step limit.
        opts: RunOpts,
        /// The analysis as JSON.
        json: bool,
        /// The parameter set and the CMOS count.
        energy: EnergyOpts,
        /// `--deny-thermodynamic-loss` (`crate::analyze_deny`).
        deny: bool,
    },
    /// `cost FILE ...`.
    Cost(CostCmd),
    /// `onnx FILE.onnx ...` (`crate::onnx`).
    Onnx(OnnxCmd),
    /// `harness CANDIDATE.rc ...` (`crate::harness`).
    Harness(HarnessCmd),
    #[doc = "Run the tests in the selected files and directories."]
    Test(TestCmd),
    /// `doc [PATH...] ...` (`crate::doc`).
    Doc(doc::Args),
    /// `completions SHELL` (`crate::completions`).
    Completions(CompletionsCmd),
    /// `man [TOOL] [--out DIR]` (`crate::man`).
    Man(ManCmd),
}

/// `check FILE ...` (`crate::check_gate`).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CheckCmd {
    /// The file.
    pub file: String,
    /// Output format (`human`, `json`, or `sarif`).
    pub format: OutputFormat,
    /// Prove the contracts (`crate::check_prove`).
    pub prove: bool,
    #[doc = "Explain refuted contracts."]
    pub explain: bool,
    /// The budget file to check the entry points against.
    pub budgets: Option<String>,
    /// The parameter set file; `None` is the default set.
    pub params: Option<String>,
}

/// `cost FILE ...` (`crate::cost`).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CostCmd {
    /// The file.
    pub file: String,
    /// The lifted function, when FILE is LLVM IR.
    pub lift: Option<String>,
    /// As JSON.
    pub json: bool,
    /// The budget file.
    pub budgets: Option<String>,
    /// The parameter set file; `None` is the default set.
    pub params: Option<String>,
}

/// The options of `profile --energy`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct EnergyOpts {
    /// The parameter set file; `None` is the default set.
    pub params: Option<String>,
    /// The CMOS program's operation count; `None` is each level's forward
    /// count.
    pub cmos_ops: Option<u64>,
    /// The crate root to measure the lifted function's count from
    /// (`--cmos-rv32`, `crate::profile_cmos`); it fills `cmos_ops`.
    pub cmos_rv32: Option<String>,
}

impl EnergyOpts {
    /// The reference count and where it comes from: measured with
    /// `--cmos-rv32`, else given with `--cmos-ops`; `None`: neither.
    pub fn given(&self) -> Option<(u64, recant_energy::Reference)> {
        let from = match self.cmos_rv32 {
            Some(_) => recant_energy::Reference::Measured,
            None => recant_energy::Reference::Given,
        };
        self.cmos_ops.map(|n| (n, from))
    }
}

/// Read the arguments (without the program name); `None` asks for the
/// help.
pub fn parse(args: &[String]) -> Result<Option<Cmd>, String> {
    let Some((cmd, rest)) = args.split_first() else {
        return Err("no command".into());
    };
    let cmd = cmd.as_str();
    match cmd {
        "init" => return crate::init::parse(rest),
        "diff" => return diff::parse(rest),
        "-h" | "--help" | "help" if rest.is_empty() => return Ok(None),
        "check" if matches!(rest, [flag] if flag == "--help" || flag == "-h") => return Ok(None),
        "-h" | "--help" | "help" => return Err(format!("`{cmd}` takes no argument")),
        "fuzz" => return crate::fuzz::parse(rest).map(|a| Some(Cmd::Fuzz(a))),
        "laws" => return listing(cmd, rest).map(|json| Some(Cmd::Laws { json })),
        "editions" => return listing(cmd, rest).map(|json| Some(Cmd::Editions { json })),
        "doctor" => return doctor::parse(rest).map(|args| args.map(Cmd::Doctor)),
        "completions" => return completions::parse(rest).map(|c| Some(Cmd::Completions(c))),
        "man" => return man::parse(rest).map(|c| Some(Cmd::Man(c))),
        "check" | "mir" | "build" | "run" | "profile" | "analyze" | "cost" | "onnx" | "harness"
        | "test" | "lint" | "doc" => {}
        _ => return Err(format!("unknown command `{cmd}`")),
    }
    let mut files = Vec::new();
    let mut seen: Vec<(&str, Option<&str>)> = Vec::new();
    let mut files_only = false;
    let mut it = rest.iter();
    while let Some(a) = it.next() {
        let a = a.as_str();
        if a == "--" && !files_only {
            files_only = true;
            continue;
        }
        if files_only || !a.starts_with('-') || a == "-" {
            if !matches!(cmd, "test" | "lint" | "doc") && !files.is_empty() {
                return Err(format!("a second file `{a}`"));
            }
            files.push(a.to_owned());
            continue;
        }
        let takes = crate::args_flags::flags(cmd)
            .iter()
            .find_map(|f| match f.strip_suffix('=') {
                Some(f) if f == a => Some(true),
                None if *f == a => Some(false),
                _ => None,
            });
        let value = match takes {
            None => return Err(format!("`{cmd}` takes no flag `{a}`")),
            Some(true) => Some(
                it.next()
                    .map(String::as_str)
                    .ok_or_else(|| format!("`{a}` needs a value"))?,
            ),
            Some(false) => None,
        };
        if seen.iter().any(|(f, _)| *f == a) {
            return Err(format!("`{a}` is given twice"));
        }
        seen.push((a, value));
    }
    let get = |f: &str| seen.iter().find(|(g, _)| *g == f).map(|(_, v)| *v);
    let val = |f: &str| get(f).flatten();
    if cmd == "test" {
        return args_test::test(files, &get).map(|c| Some(Cmd::Test(c)));
    }
    if cmd == "lint" {
        return args_lint::lint(files, &get).map(|c| Some(Cmd::Lint(c)));
    }
    if cmd == "doc" {
        return doc::parse_args(files, &get).map(|c| Some(Cmd::Doc(c)));
    }
    let file = files.pop().ok_or("no input file")?;
    if let Some(out) = val("-o")
        && same_file(out, &file)
    {
        return Err(format!("`-o {out}` would overwrite the input"));
    }
    Ok(Some(match cmd {
        "check" => Cmd::Check(CheckCmd {
            file,
            format: OutputFormat::parse(get("--json").is_some(), val("--format"))?,
            prove: get("--prove").is_some(),
            explain: get("--explain").is_some(),
            budgets: val("--budgets").map(String::from),
            params: val("--params").map(String::from),
        }),
        "mir" => Cmd::Mir {
            file,
            opt: get("--opt").is_some(),
        },
        "build" => Cmd::Build {
            file,
            out: val("-o").map(String::from),
            opt: get("--opt").is_some(),
            msize: val("--msize")
                .map(|v| word(v).map_err(|e| format!("--msize: {e}")))
                .transpose()?,
            budgets: val("--budgets").map(String::from),
        },
        "onnx" => Cmd::Onnx(args_onnx::onnx(file, get("--json").is_some(), &val)?),
        "harness" => Cmd::Harness(args_harness::harness(
            file,
            get("--prove").is_some(),
            get("--json").is_some(),
            &val,
        )?),
        "cost" => Cmd::Cost(CostCmd {
            file,
            lift: val("--lift").map(String::from),
            json: get("--json").is_some(),
            budgets: val("--budgets").map(String::from),
            params: val("--params").map(String::from),
        }),
        "profile"
            if get("--energy").is_some()
                && get("--lift").is_some()
                && get("--cmos-ops").is_none()
                && get("--cmos-rv32").is_none() =>
        {
            return Err(LIFT_NEEDS_CMOS_OPS.into());
        }
        "profile" => Cmd::Profile {
            file,
            lift: val("--lift").map(String::from),
            opts: run_opts(&val, false, true)?,
            opt: get("--opt").is_some(),
            json: get("--json").is_some(),
            energy: energy_opts(&val, get("--energy").is_some())?,
        },
        "analyze"
            if get("--lift").is_some()
                && get("--cmos-ops").is_none()
                && get("--cmos-rv32").is_none() =>
        {
            return Err(LIFT_NEEDS_CMOS_OPS.into());
        }
        "analyze" if get("--opt").is_some() && get("--lift").is_none() => {
            return Err(ANALYZE_OPT_NEEDS_LIFT.into());
        }
        "analyze" => Cmd::Analyze {
            file,
            lift: val("--lift").map(String::from),
            opt: get("--opt").is_some(),
            opts: run_opts(&val, false, true)?,
            json: get("--json").is_some(),
            energy: energy_opts(&val, true)?.unwrap_or(EnergyOpts {
                params: None,
                cmos_ops: None,
                cmos_rv32: None,
            }),
            deny: get("--deny-thermodynamic-loss").is_some(),
        },
        _ => Cmd::Run {
            file,
            opts: run_opts(&val, get("--backward").is_some(), false)?,
            opt: get("--opt").is_some(),
        },
    }))
}

/// Whether the paths `a` and `b` name one file (spelled alike, or the
/// same file once both exist, including hard links).
pub(crate) fn same_file(a: &str, b: &str) -> bool {
    if a == b || Path::new(a) == Path::new(b) {
        return true;
    }
    if std::fs::canonicalize(a)
        .ok()
        .is_some_and(|p| Some(p) == std::fs::canonicalize(b).ok())
    {
        return true;
    }
    #[cfg(unix)]
    if let (Ok(ma), Ok(mb)) = (std::fs::metadata(a), std::fs::metadata(b)) {
        use std::os::unix::fs::MetadataExt;
        return ma.dev() == mb.dev() && ma.ino() == mb.ino();
    }
    false
}

fn listing(cmd: &str, rest: &[String]) -> Result<bool, String> {
    match rest {
        [] => Ok(false),
        [j] if j == "--json" => Ok(true),
        [j, ..] if j == "--json" => Err(format!("`{cmd}` takes only `--json`, once")),
        [a, ..] => Err(format!("`{cmd}` takes no argument `{a}`")),
    }
}

/// The options of `profile --energy` from its flag values; `--params`
/// and `--cmos-ops` need `--energy`.
fn energy_opts<'a>(
    val: &impl Fn(&str) -> Option<&'a str>,
    energy: bool,
) -> Result<Option<EnergyOpts>, String> {
    for f in ["--params", "--cmos-ops", "--cmos-rv32"] {
        if val(f).is_some() && !energy {
            return Err(format!("`{f}` is for --energy"));
        }
    }
    if val("--cmos-rv32").is_some() && val("--cmos-ops").is_some() {
        return Err(
            "`--cmos-rv32` and `--cmos-ops` together: N_CMOS is measured or given, not both".into(),
        );
    }
    if val("--cmos-rv32").is_some() && val("--lift").is_none() {
        return Err("`--cmos-rv32` measures a lifted function: it needs `--lift`".into());
    }
    let cmos_ops = match val("--cmos-ops").map(word).transpose() {
        Ok(Some(0)) => {
            return Err("--cmos-ops: the CMOS program runs at least one operation".into());
        }
        Ok(n) => n,
        Err(e) => return Err(format!("--cmos-ops: {e}")),
    };
    Ok(energy.then(|| EnergyOpts {
        params: val("--params").map(String::from),
        cmos_ops: cmos_ops.map(u64::from),
        cmos_rv32: val("--cmos-rv32").map(String::from),
    }))
}

/// The options of `run` from its flag values; `both` (`profile`) runs
/// both engines, so each engine's flags apply.
fn run_opts<'a>(
    val: &impl Fn(&str) -> Option<&'a str>,
    backward: bool,
    both: bool,
) -> Result<RunOpts, String> {
    let engine = match val("--engine") {
        None | Some("mir") => Engine::Mir,
        Some("emu") => Engine::Emu,
        Some(e) => return Err(format!("unknown engine `{e}`: mir or emu")),
    };
    let only = |f: &str, e: Engine, why: &str| match val(f) {
        Some(_) if engine != e && !both => Err(format!("`{f}` is for --engine {why}")),
        _ => Ok(()),
    };
    only(
        "--fuel",
        Engine::Mir,
        "mir: PISA-T has no fuel (recant-backend README, Stops)",
    )?;
    only(
        "--budget",
        Engine::Mir,
        "mir: PISA-T has no iteration budget",
    )?;
    only(
        "--steps",
        Engine::Emu,
        "emu: the R-MIR interpreter is bounded by fuel",
    )?;
    let num = |f: &str, d: u32| val(f).map_or(Ok(d), |v| word(v).map_err(|e| format!("{f}: {e}")));
    // a step count is a word, as fuel and budget are (decimal or 0x hex)
    let steps = match val("--steps") {
        None => DEFAULT_STEPS,
        Some(v) => u64::from(word(v).map_err(|e| format!("--steps: {e}"))?),
    };
    Ok(RunOpts {
        store: val("--store")
            .map(|s| store(s).map_err(|e| format!("--store: {e}")))
            .transpose()?,
        backward,
        engine,
        fuel: num("--fuel", DEFAULT_FUEL)?,
        budget: num("--budget", DEFAULT_BUDGET)?,
        steps,
    })
}
