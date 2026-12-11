//! The command line, read by hand (no argument-parsing dependency, as
//! recant-emu's CLI): one command, one file, and the command's flags. A flag
//! of another command, a flag given twice, or a second file is a usage
//! error. After `--` every argument is a file; `-` is a file named `-`.
//! Before `--`, `lint`, `check`, `cost`, `mir`, `build`, `bindgen` and `run`
//! read `-` as standard input.

use crate::args_check;
use crate::args_cost::{self, CostCmd};
use crate::args_harness::{self, HarnessCmd};
use crate::args_lint::{self, LintCmd};
use crate::args_onnx::{self, OnnxCmd};
use crate::args_test::{self, TestCmd};
use crate::completions::{self, CompletionsCmd};
use crate::diff;
use crate::doc;
use crate::man::{self, ManCmd};
use crate::sarif::OutputFormat;
use recant_ast::runs::{DEFAULT_BUDGET, DEFAULT_FUEL, store, word, words};
use recant_emu::step::DEFAULT_STEPS;

#[path = "doctor.rs"]
pub(crate) mod doctor;

/// Why `profile --energy --lift` needs `--cmos-ops`: the default N_CMOS
/// (crates/recant-energy/src/lib.rs) is known to be wrong for lifted code.
pub const LIFT_NEEDS_CMOS_OPS: &str = "an energy figure (`profile --energy`, `analyze`) with `--lift` needs `--cmos-rv32 CRATE.rs` (the count measured on RV32IM) or `--cmos-ops N`: a lifted program's forward count is not the CMOS program's operation count (lifted ChaCha has 158 forward operations for the round's 12, #142 stage 2), so the CMOS count must be measured or given";

/// What a usage error message ends with.
pub const HINT: &str = "(`recant --help` prints the usage)";

/// Why `analyze --opt` needs `--lift`.
pub const ANALYZE_OPT_NEEDS_LIFT: &str = "`analyze --opt` needs `--lift`: a native program's cost sites are the lines of its source, and an optimized program's statements are not";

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
    #[doc = "Inspect a reversible execution trace."]
    Debug(crate::debug::args::Args),
    #[doc = "Format source files or stdin."]
    Fmt(crate::fmt_cmd::Args),
    /// Initialize a project.
    Init(crate::init::Args),
    #[doc = "Compare two source files or revisions."]
    Diff(diff::Args),
    #[doc = "Bounded reversible property fuzzing."]
    Fuzz(crate::fuzz::Args),
    #[doc = "Verified, timed executions with an optional optimizer comparison."]
    Bench(crate::bench::args::Args),
    #[doc = "An interactive or scripted reversible scratchpad."]
    Repl(crate::repl::args::Args),
    #[doc = "Check the installed Recant toolchain."]
    Doctor(doctor::Args),
    #[doc = "Generate host bindings."]
    Bindgen(crate::bindgen::args::Args),
    /// `check PATH... ...` (`crate::check_gate`).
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
    #[doc = "`mir FILE|- [--opt] [--dot | --json] [--proc NAME] [--stats | --callgraph]`."]
    Mir(crate::mir_export::Args),
    #[doc = "`build FILE|- ...` (`crate::build_cmd`)."]
    Build(crate::build_cmd::BuildArgs),
    /// `run FILE|- ...`.
    Run {
        /// The file; empty when reading standard input.
        file: String,
        #[doc = "Read the one source from standard input (`-`)."]
        stdin: bool,
        #[doc = "The name of standard input in diagnostics and relative import resolution."]
        stdin_filepath: Option<String>,
        /// The options.
        opts: RunOpts,
        #[doc = "Input words in stream order."]
        input: Vec<u32>,
        /// Rewrite the linear regions first.
        opt: bool,
        #[doc = "Maximum recorded events when tracing is enabled."]
        trace: Option<usize>,
        #[doc = "Emit a structured run result."]
        json: bool,
        #[doc = "Named `--set PATH=VALUE` start values."]
        sets: Vec<(String, String)>,
        #[doc = "Decode the final store as declared globals."]
        named: bool,
        #[doc = "Round-trip and cross-engine checks."]
        check: crate::run_check::Mode,
        #[doc = "Refuse a lowered module with a burn or unburn before running it."]
        zero_burn: bool,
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
        #[doc = "Input words in stream order."]
        input: Vec<u32>,
        /// Rewrite the linear regions first.
        opt: bool,
        /// The profile as JSON.
        json: bool,
        /// The energy figure instead of the profile (`--energy`).
        energy: Option<EnergyOpts>,
        #[doc = "Named `--set PATH=VALUE` start values."]
        sets: Vec<(String, String)>,
        #[doc = "Refuse a burn or unburn before the runs (`--zero-burn`)."]
        zero_burn: bool,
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
        #[doc = "Input words in stream order."]
        input: Vec<u32>,
        /// The analysis as JSON.
        json: bool,
        /// The parameter set and the CMOS count.
        energy: EnergyOpts,
        /// `--deny-thermodynamic-loss` (`crate::analyze_deny`).
        deny: bool,
        #[doc = "Named `--set PATH=VALUE` start values."]
        sets: Vec<(String, String)>,
        #[doc = "Refuse a burn or unburn before the runs (`--zero-burn`)."]
        zero_burn: bool,
    },
    /// `cost FILE|- ...`.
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

/// `check PATH... ...` (`crate::check_gate`).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CheckCmd {
    /// The files and directories.
    pub files: Vec<String>,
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
    /// Accept a module with no entry point.
    pub library: bool,
    /// Stop at the first file that fails.
    pub fail_fast: bool,
    /// Refuse each burn or unburn (`crate::zero_burn`).
    pub zero_burn: bool,
    #[doc = "Check one source from standard input (`-`)."]
    pub(crate) stdin: bool,
    #[doc = "The name of standard input in the output; its directory resolves imports."]
    pub(crate) stdin_filepath: Option<String>,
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
        "debug" => return crate::debug::args::parse(rest).map(|c| Some(Cmd::Debug(c))),
        "repl" => return crate::repl::args::parse(rest).map(|c| Some(Cmd::Repl(c))),
        "fmt" => return crate::fmt_cmd::parse(rest),
        "init" => return crate::init::parse(rest),
        "diff" => return diff::parse(rest),
        "-h" | "--help" | "help" if rest.is_empty() => return Ok(None),
        "check" | "lint" if matches!(rest, [flag] if flag == "--help" || flag == "-h") => {
            return Ok(None);
        }
        "-h" | "--help" | "help" => return Err(format!("`{cmd}` takes no argument")),
        "fuzz" => return crate::fuzz::parse(rest).map(|a| Some(Cmd::Fuzz(a))),
        "bindgen" => return crate::bindgen::args::parse(rest).map(|c| Some(Cmd::Bindgen(c))),
        "laws" => return listing(cmd, rest).map(|json| Some(Cmd::Laws { json })),
        "editions" => return listing(cmd, rest).map(|json| Some(Cmd::Editions { json })),
        "doctor" => return doctor::parse(rest).map(|args| args.map(Cmd::Doctor)),
        "completions" => return completions::parse(rest).map(|c| Some(Cmd::Completions(c))),
        "man" => return man::parse(rest).map(|c| Some(Cmd::Man(c))),
        "check" | "mir" | "build" | "run" | "profile" | "analyze" | "cost" | "onnx" | "harness"
        | "test" | "lint" | "doc" | "bench" => {}
        _ => return Err(format!("unknown command `{cmd}`")),
    }
    let mut files = Vec::new();
    let mut seen: Vec<(&str, Option<&str>)> = Vec::new();
    let mut files_only = false;
    let mut stdin_count = 0usize;
    let mut it = rest.iter();
    while let Some(a) = it.next() {
        let a = a.as_str();
        if a == "--" && !files_only {
            files_only = true;
            continue;
        }
        if files_only || !a.starts_with('-') || a == "-" {
            if matches!(cmd, "lint" | "check" | "cost" | "mir" | "build" | "run")
                && !files_only
                && a == "-"
            {
                stdin_count += 1;
                continue;
            }
            if !matches!(cmd, "test" | "lint" | "doc" | "check") && !files.is_empty() {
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
        if seen.iter().any(|(f, _)| *f == a)
            && !(cmd == "lint" && matches!(a, "--rule" | "--exclude"))
            && a != "--set"
        {
            return Err(format!("`{a}` is given twice"));
        }
        seen.push((a, value));
    }
    let get = |f: &str| seen.iter().find(|(g, _)| *g == f).map(|(_, v)| *v);
    let val = |f: &str| get(f).flatten();
    if cmd == "test" {
        return args_test::test(files, &get).map(|c| Some(Cmd::Test(c)));
    }
    if cmd == "check" {
        return args_check::check(files, stdin_count, &get).map(|c| Some(Cmd::Check(c)));
    }
    if cmd == "lint" {
        return args_lint::lint(files, stdin_count, &get, &seen).map(|c| Some(Cmd::Lint(c)));
    }
    if cmd == "doc" {
        return doc::parse_args(files, &get).map(|c| Some(Cmd::Doc(c)));
    }
    if cmd == "cost" {
        return args_cost::parse(files, stdin_count, &get).map(|c| Some(Cmd::Cost(c)));
    }
    if cmd == "mir" {
        let args = crate::mir_export::parse(files, stdin_count, &get)?;
        let named = args.stdin_filepath.as_deref();
        crate::args_path::guard_output(args.out.as_deref(), args.stdin, &args.file, named)?;
        return Ok(Some(Cmd::Mir(args)));
    }
    if cmd == "build" {
        let args = crate::build_cmd::parse(files, stdin_count, &get)?;
        let named = args.stdin_filepath.as_deref();
        crate::args_path::guard_output(args.out.as_deref(), args.stdin, &args.file, named)?;
        return Ok(Some(Cmd::Build(args)));
    }
    if cmd == "run" {
        return run_cmd(files, stdin_count, &seen, &get, &val).map(Some);
    }
    let file = files.pop().ok_or("no input file")?;
    let sets = crate::named_store::sets(
        seen.iter()
            .filter(|(f, _)| *f == "--set")
            .filter_map(|(_, v)| *v),
        get("--store").is_some(),
    )?;
    if !sets.is_empty() && get("--lift").is_some() {
        return Err("--set requires a Recant source file, not --lift".into());
    }
    crate::args_path::guard_output(val("-o"), false, &file, None)?;
    Ok(Some(match cmd {
        "bench" => Cmd::Bench(crate::bench::args::parse(file, sets, &get)?),
        "onnx" => Cmd::Onnx(args_onnx::onnx(file, get("--json").is_some(), &val)?),
        "harness" => Cmd::Harness(args_harness::harness(
            file,
            get("--prove").is_some(),
            get("--json").is_some(),
            get("--zero-burn").is_some(),
            &val,
        )?),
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
            input: input_words(val("--input"))?,
            opt: get("--opt").is_some(),
            json: get("--json").is_some(),
            energy: energy_opts(&val, get("--energy").is_some())?,
            sets,
            zero_burn: get("--zero-burn").is_some(),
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
            input: input_words(val("--input"))?,
            json: get("--json").is_some(),
            energy: energy_opts(&val, true)?.unwrap_or(EnergyOpts {
                params: None,
                cmos_ops: None,
                cmos_rv32: None,
            }),
            deny: get("--deny-thermodynamic-loss").is_some(),
            sets,
            zero_burn: get("--zero-burn").is_some(),
        },
        _ => return Err(format!("unknown command `{cmd}`")),
    }))
}

fn run_cmd<'a>(
    mut files: Vec<String>,
    stdin_count: usize,
    seen: &[(&str, Option<&str>)],
    get: &impl Fn(&str) -> Option<Option<&'a str>>,
    val: &impl Fn(&str) -> Option<&'a str>,
) -> Result<Cmd, String> {
    if stdin_count > 1 {
        return Err("stdin `-` cannot be given twice".into());
    }
    let stdin = stdin_count == 1;
    if let Some(second) = files.get(1) {
        return Err(format!("a second file `{second}`"));
    }
    if let (true, Some(file)) = (stdin, files.first()) {
        return Err(format!(
            "stdin `-` and the file `{file}` together: `run` takes one input"
        ));
    }
    if !stdin && files.is_empty() {
        return Err("no input file".into());
    }
    let stdin_filepath = val("--stdin-filepath");
    if get("--stdin-filepath").is_some() {
        if stdin_filepath.is_none_or(str::is_empty) {
            return Err("--stdin-filepath needs a non-empty PATH".into());
        }
        if !stdin {
            return Err("--stdin-filepath requires stdin `-`".into());
        }
    }
    let sets = crate::named_store::sets(
        seen.iter()
            .filter(|(f, _)| *f == "--set")
            .filter_map(|(_, v)| *v),
        get("--store").is_some(),
    )?;
    let check = crate::run_check::mode(get)?;
    let run_val = |f: &str| val(f).filter(|_| !(check.both && f == "--engine"));
    Ok(Cmd::Run {
        trace: crate::run_trace::parse_limit(
            get("--trace").is_some(),
            run_val("--trace-limit"),
            run_val("--engine"),
        )?,
        json: get("--json").is_some(),
        file: files.pop().unwrap_or_default(),
        stdin,
        stdin_filepath: stdin_filepath.map(str::to_owned),
        opts: run_opts(&run_val, get("--backward").is_some(), check.both)?,
        input: input_words(run_val("--input"))?,
        opt: get("--opt").is_some(),
        sets,
        named: get("--named").is_some(),
        check,
        zero_burn: get("--zero-burn").is_some(),
    })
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
fn input_words(value: Option<&str>) -> Result<Vec<u32>, String> {
    words(value.unwrap_or_default()).map_err(|e| format!("--input: {e}"))
}

fn run_opts<'a>(
    val: &impl Fn(&str) -> Option<&'a str>,
    backward: bool,
    both: bool,
) -> Result<RunOpts, String> {
    let engine = match val("--engine") {
        None | Some("mir") => Engine::Mir,
        Some("emu") => Engine::Emu,
        Some(e) => return Err(format!("unknown engine `{e}`: mir, emu or both")),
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
