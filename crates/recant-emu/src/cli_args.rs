//! The `recant-emu` command line: options, their values and conflicts.

use std::path::{PathBuf, absolute};

use recant_emu::step::DEFAULT_STEPS;

use crate::overrides::Overrides;

/// The usage text.
pub fn usage() -> String {
    format!(
        "usage: recant-emu [--trace [--trace-limit N]] [--backward] [--steps N] [--stats] [--json]
                  [--reg rN=V]... [--mem A=V]... [--input W,W,...]
                  [--zero-burn] [--check | --disasm | --round-trip]
                  [--stdin-filepath PATH] [--] FILE.s | -
       recant-emu --debug [--script FILE | --commands STR] [--steps N] [--reg rN=V]... [--mem A=V]...
                  [--input W,W,...] [--zero-burn] [--stdin-filepath PATH] [--] FILE.s | -

  --trace          print one line per step
  --trace-limit N  print only the first N trace lines; the run goes on (needs --trace)
  --backward       start in the backward direction (overrides .dir)
  --steps N        stop after at most N steps (default {DEFAULT_STEPS})
  --stats          print execution statistics
  --json           print one JSON object instead of text
  --reg rN=V       set register N to V before the run (r0 takes only 0)
  --mem A=V        set data word A to V before the run
  --input W,W,...  replace the input stream (an empty argument empties it)
  --check          run, back-run, and check the file's .expect directives
  --disasm         print the assembled program and exit
  --round-trip     run, back-run, and check that the initial machine comes back
  --zero-burn      refuse a program that contains any BURN instruction (works with every mode)
  --debug          read debugger commands from stdin
  --script FILE    read debugger commands from FILE, or stdin for - (implies --debug)
  --commands STR   run debugger commands split on ; or newlines (implies --debug)
  --stdin-filepath PATH  name stdin (-) in diagnostics, check errors, and --zero-burn refusals
  --               end of options: the next argument is FILE.s, even when it is -
  -                read the assembly from stdin (stdin cannot also supply debugger commands)

Values are decimal, -N (two's complement) or 0x hex, with optional _ separators.
In debug mode, --steps sets the limit per execution command."
    )
}

/// Include profiling options in help without changing existing usage errors.
pub fn help() -> String {
    format!(
        "{}

Call-stack profiling (forward or --backward, respects --steps):
  --stack-profile           show the top 10 stacks by self steps and architecture costs
                            in text or in the stack_profile field with --json
  --flamegraph-folded PATH  write folded stacks weighted by completed self steps
  --flamegraph-svg PATH     write a standalone SVG sized by inclusive steps
Use distinct input and output files. Exports alone leave stdout unchanged.
PISA counts instructions. 2LAL, S2LAL, RTWO and optical costs are uncalibrated.
2LAL and S2LAL share the same opcode weights.
Profiling conflicts with --debug, --trace, --stats, --check, --disasm and --round-trip.",
        usage()
    )
}

/// Where the program source comes from.
#[derive(Default)]
pub enum Input {
    File(String),
    #[default]
    Stdin,
}

/// Where `--script` reads debugger commands from.
pub enum Script {
    File(String),
    Stdin,
}

/// Command-line options.
#[derive(Default)]
pub struct Opts {
    pub trace: bool,
    pub trace_limit: Option<u64>,
    pub backward: bool,
    pub steps: u64,
    pub stats: bool,
    pub json: bool,
    pub stack_profile: bool,
    pub flamegraph_folded: Option<PathBuf>,
    pub flamegraph_svg: Option<PathBuf>,
    pub check: bool,
    pub disasm: bool,
    pub round_trip: bool,
    pub debug: bool,
    pub zero_burn: bool,
    pub script: Option<Script>,
    pub commands: Option<String>,
    pub stdin_filepath: Option<String>,
    pub overrides: Overrides,
    pub input: Input,
}

const FLAGS: &[&str] = &[
    "--",
    "-h",
    "--help",
    "--version",
    "--trace",
    "--trace-limit",
    "--backward",
    "--steps",
    "--stats",
    "--json",
    "--stack-profile",
    "--flamegraph-folded",
    "--flamegraph-svg",
    "--reg",
    "--mem",
    "--input",
    "--check",
    "--disasm",
    "--round-trip",
    "--zero-burn",
    "--debug",
    "--script",
    "--commands",
    "--stdin-filepath",
];

impl Opts {
    /// Collect a single profile for any combination of reports.
    pub fn profiling(&self) -> bool {
        self.stack_profile || self.flamegraph_folded.is_some() || self.flamegraph_svg.is_some()
    }

    /// The name of the program source in messages.
    pub fn source_name(&self) -> &str {
        match &self.input {
            Input::File(path) => path,
            Input::Stdin => self.stdin_filepath.as_deref().unwrap_or("stdin"),
        }
    }
}

/// The value after `flag`.
fn value<'a>(it: &mut impl Iterator<Item = &'a String>, flag: &str) -> Result<&'a str, String> {
    it.next()
        .map(String::as_str)
        .ok_or_else(|| format!("{flag} needs a value"))
}

/// The flags in `flags` that are set, joined for a message.
fn set(flags: &[(bool, &str)]) -> Vec<String> {
    flags
        .iter()
        .filter(|(on, _)| *on)
        .map(|(_, f)| f.to_string())
        .collect()
}

/// Parse the arguments after the program name. `Err("")` asks for help.
pub fn parse(args: &[String]) -> Result<Opts, String> {
    let mut o = Opts {
        steps: DEFAULT_STEPS,
        ..Opts::default()
    };
    let mut input: Option<Input> = None;
    let mut positional = false;
    let mut it = args.iter();
    while let Some(a) = it.next() {
        if positional || a == "-" || !a.starts_with('-') {
            if input.is_some() {
                return Err(format!("unexpected argument `{a}`"));
            }
            input = Some(if !positional && a == "-" {
                Input::Stdin
            } else {
                Input::File(a.clone())
            });
            continue;
        }
        match a.as_str() {
            "--" => positional = true,
            "--trace" => o.trace = true,
            "--backward" => o.backward = true,
            "--stats" => o.stats = true,
            "--json" => o.json = true,
            "--stack-profile" => {
                if o.stack_profile {
                    return Err("--stack-profile can only be given once".into());
                }
                o.stack_profile = true;
            }
            "--flamegraph-folded" | "--flamegraph-svg" => {
                let target = if a == "--flamegraph-folded" {
                    &mut o.flamegraph_folded
                } else {
                    &mut o.flamegraph_svg
                };
                if target.is_some() {
                    return Err(format!("{a} can only be given once"));
                }
                let path = it
                    .next()
                    .filter(|p| !p.trim().is_empty() && !p.starts_with('-'))
                    .ok_or_else(|| format!("{a} needs a non-empty PATH"))?;
                *target = Some(PathBuf::from(path));
            }
            "--check" => o.check = true,
            "--disasm" => o.disasm = true,
            "--round-trip" => o.round_trip = true,
            "--debug" => o.debug = true,
            "--zero-burn" => o.zero_burn = true,
            "--script" => {
                if o.script.is_some() {
                    return Err("--script can only be given once".into());
                }
                let path = it
                    .next()
                    .filter(|p| !p.is_empty() && (*p == "-" || !p.starts_with('-')));
                let path = path.ok_or("--script needs a file")?;
                o.script = Some(if path == "-" {
                    Script::Stdin
                } else {
                    Script::File(path.clone())
                });
                o.debug = true;
            }
            "--commands" => {
                if o.commands.is_some() {
                    return Err("--commands can only be given once".into());
                }
                let text = it.next().filter(|t| !t.is_empty());
                o.commands = Some(text.ok_or("--commands needs a command string")?.clone());
                o.debug = true;
            }
            "--stdin-filepath" => {
                if o.stdin_filepath.is_some() {
                    return Err("--stdin-filepath can only be given once".into());
                }
                let path = it
                    .next()
                    .filter(|p| !p.is_empty() && !FLAGS.contains(&p.as_str()));
                o.stdin_filepath = Some(
                    path.ok_or("--stdin-filepath needs a non-empty PATH")?
                        .clone(),
                );
            }
            "--steps" => {
                let n = value(&mut it, a)?;
                o.steps = n.parse().map_err(|_| format!("bad step count `{n}`"))?;
            }
            "--trace-limit" => {
                if o.trace_limit.is_some() {
                    return Err("--trace-limit can only be given once".into());
                }
                let n = value(&mut it, a)?;
                let limit = n.parse::<u64>().ok().filter(|&n| n >= 1);
                o.trace_limit = Some(limit.ok_or_else(|| {
                    format!("bad trace limit `{n}`: expected a positive integer")
                })?);
            }
            "--reg" => o.overrides.reg(value(&mut it, a)?)?,
            "--mem" => o.overrides.mem(value(&mut it, a)?)?,
            "--input" => o.overrides.input(value(&mut it, a)?)?,
            "-h" | "--help" => return Err(String::new()),
            f => return Err(format!("unexpected argument `{f}`")),
        }
    }
    validate(&o, matches!(input, Some(Input::Stdin)))?;
    o.input = input.ok_or("no input file")?;
    Ok(o)
}

/// Reject flags that conflict. `stdin_program` is true when the program is read from stdin.
fn validate(o: &Opts, stdin_program: bool) -> Result<(), String> {
    if o.profiling() {
        let bad = set(&[
            (o.debug, "--debug"),
            (o.check, "--check"),
            (o.disasm, "--disasm"),
            (o.round_trip, "--round-trip"),
            (o.trace, "--trace"),
            (o.trace_limit.is_some(), "--trace-limit"),
            (o.stats, "--stats"),
        ]);
        if !bad.is_empty() {
            let requested = set(&[
                (o.stack_profile, "--stack-profile"),
                (o.flamegraph_folded.is_some(), "--flamegraph-folded"),
                (o.flamegraph_svg.is_some(), "--flamegraph-svg"),
            ]);
            return Err(format!(
                "{} conflicts with {}",
                requested.join(", "),
                bad.join(", ")
            ));
        }
        if let (Some(folded), Some(svg)) = (&o.flamegraph_folded, &o.flamegraph_svg)
            && absolute(folded).map_err(|e| e.to_string())?
                == absolute(svg).map_err(|e| e.to_string())?
        {
            return Err("--flamegraph-folded and --flamegraph-svg need distinct paths".into());
        }
    }
    if o.script.is_some() && o.commands.is_some() {
        return Err("--script and --commands cannot be combined".into());
    }
    if o.debug {
        let bad = set(&[
            (o.check, "--check"),
            (o.disasm, "--disasm"),
            (o.round_trip, "--round-trip"),
            (o.trace, "--trace"),
            (o.trace_limit.is_some(), "--trace-limit"),
            (o.backward, "--backward"),
            (o.stats, "--stats"),
            (o.json, "--json"),
        ]);
        if !bad.is_empty() {
            return Err(format!("--debug conflicts with {}", bad.join(", ")));
        }
    }
    let modes = set(&[
        (o.check, "--check"),
        (o.disasm, "--disasm"),
        (o.round_trip, "--round-trip"),
    ]);
    if modes.len() > 1 {
        return Err(format!(
            "{} conflict: give at most one",
            modes.join(" and ")
        ));
    }
    if o.trace_limit.is_some() && !o.trace {
        return Err("--trace-limit needs --trace".into());
    }
    if o.stdin_filepath.is_some() && !stdin_program {
        return Err("--stdin-filepath requires stdin `-`".into());
    }
    let commands_from_stdin =
        o.debug && o.commands.is_none() && !matches!(o.script, Some(Script::File(_)));
    if stdin_program && commands_from_stdin {
        return Err(
            "stdin cannot supply both the program and debugger commands: pass --commands or --script FILE"
                .into(),
        );
    }
    if o.check || o.disasm {
        let extra = set(&[(o.trace, "--trace"), (o.stats, "--stats")]);
        if !extra.is_empty() {
            return Err(format!("{} conflicts with {}", modes[0], extra.join(", ")));
        }
    }
    Ok(())
}
