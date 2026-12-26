#![doc = "Command-line interface for the Recant source formatter."]

mod walk;

use recant_fmt::{JsonEntry, TextEdit, par};
use recant_syntax::render::human_all;
use std::collections::BTreeSet;
use std::env;
use std::ffi::OsStr;
use std::fs;
use std::io::{self, Write};
use std::path::PathBuf;
use std::process::ExitCode;

const USAGE: &str =
    "Usage: recant-fmt [--check | --diff | --stdout] [--json] [--stdin-filepath PATH] [PATH...]";

#[derive(Clone, Copy, PartialEq, Eq)]
enum Mode {
    Rewrite,
    Check,
    Diff,
    Stdout,
}

enum Target {
    Stdin,
    File(PathBuf),
}

struct Options {
    mode: Mode,
    json: bool,
    edits: bool,
    jobs: usize,
    lines: Option<(usize, usize)>,
    stdin_label: String,
    targets: Vec<Target>,
}

fn positive(value: &str) -> Option<usize> {
    if !value.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    value.parse().ok().filter(|&n| n > 0)
}

fn parse_lines(value: &str) -> Option<(usize, usize)> {
    let (a, b) = value.split_once(':')?;
    let (start, end) = (positive(a)?, positive(b)?);
    (start <= end).then_some((start, end))
}

fn options() -> Result<Option<Options>, String> {
    let mut mode = None;
    let mut targets = Vec::new();
    let mut stdin_label = None;
    let mut flags = true;
    let mut json = false;
    let mut edits = false;
    let mut jobs = None;
    let mut lines = None;
    let mut args = env::args_os().skip(1);
    while let Some(arg) = args.next() {
        match (flags, arg.to_str()) {
            (true, Some("--")) => flags = false,
            (true, Some(flag @ ("--check" | "--diff" | "--stdout"))) => {
                let next = match flag {
                    "--check" => Mode::Check,
                    "--diff" => Mode::Diff,
                    _ => Mode::Stdout,
                };
                if mode.replace(next).is_some() {
                    return Err("use one of --check, --diff, and --stdout, once".into());
                }
            }
            (true, Some("--json")) => {
                if json {
                    return Err("use --json once".into());
                }
                json = true;
            }
            (true, Some("--edits")) => {
                if edits {
                    return Err("use --edits once".into());
                }
                edits = true;
            }
            (true, Some(flag)) if matches!(flag.split('=').next(), Some("--jobs" | "--lines")) => {
                let (name, value) = match flag.split_once('=') {
                    Some((name, value)) => (name, value.to_owned()),
                    None => (
                        flag,
                        args.next()
                            .and_then(|v| v.into_string().ok())
                            .unwrap_or_default(),
                    ),
                };
                if name == "--jobs" {
                    let count = positive(&value).ok_or("--jobs requires an integer >= 1")?;
                    if jobs.replace(count).is_some() {
                        return Err("use --jobs once".into());
                    }
                } else {
                    let range = parse_lines(&value)
                        .ok_or("--lines requires START:END with 1 <= START <= END")?;
                    if lines.replace(range).is_some() {
                        return Err("use --lines once".into());
                    }
                }
            }
            (true, _) if is_stdin_filepath(&arg) => {
                let text = arg.to_string_lossy();
                let value = match text.strip_prefix("--stdin-filepath=") {
                    Some(value) => value.to_owned(),
                    None => args
                        .next()
                        .ok_or("--stdin-filepath requires a PATH")?
                        .to_string_lossy()
                        .into_owned(),
                };
                if value.is_empty() {
                    return Err("--stdin-filepath requires a non-empty PATH".into());
                }
                if stdin_label.replace(value).is_some() {
                    return Err("use --stdin-filepath once".into());
                }
            }
            (true, Some("--help" | "-h")) => return Ok(None),
            (true, Some("-")) => targets.push(Target::Stdin),
            (true, _) if arg.as_encoded_bytes().starts_with(b"-") => {
                return Err(format!("unknown option {}", arg.to_string_lossy()));
            }
            _ => targets.push(Target::File(arg.into())),
        }
    }
    let stdin_count = targets
        .iter()
        .filter(|t| matches!(t, Target::Stdin))
        .count();
    if stdin_count > 1 {
        return Err("stdin is accepted once".into());
    }
    if stdin_label.is_some() && stdin_count == 0 {
        return Err("--stdin-filepath requires -".into());
    }
    if edits && !json {
        return Err("--edits requires --json".into());
    }
    if lines.is_some() && targets.len() != 1 {
        return Err("--lines requires exactly one file or -".into());
    }
    if lines.is_some() && matches!(targets.as_slice(), [Target::File(path)] if path.is_dir()) {
        return Err("--lines cannot be used with a directory".into());
    }
    let mode = mode.unwrap_or(Mode::Rewrite);
    if json && mode == Mode::Stdout {
        return Err("--json cannot be combined with --stdout".into());
    }
    if json && mode == Mode::Rewrite && stdin_count > 0 {
        return Err("--json with - requires --check or --diff".into());
    }
    if targets.is_empty() {
        targets.push(Target::File(PathBuf::from(".")));
    }
    Ok(Some(Options {
        mode,
        json,
        edits,
        jobs: jobs.unwrap_or_else(|| {
            std::thread::available_parallelism()
                .map(usize::from)
                .unwrap_or(1)
        }),
        lines,
        stdin_label: stdin_label.unwrap_or_else(|| "-".into()),
        targets,
    }))
}

fn is_stdin_filepath(arg: &OsStr) -> bool {
    arg == "--stdin-filepath" || arg.as_encoded_bytes().starts_with(b"--stdin-filepath=")
}

struct Prepared {
    path: Option<PathBuf>,
    label: String,
    formatted: String,
    changed: bool,
    diff: Option<String>,
    edits: Vec<TextEdit>,
}

fn run(options: Options) -> u8 {
    let mut files = BTreeSet::new();
    let mut stdin = false;
    let mut failed = false;
    for target in &options.targets {
        match target {
            Target::Stdin => stdin = true,
            Target::File(path) => {
                if let Err(error) = walk::collect(path, &mut files) {
                    eprintln!("{}: {error}", path.display());
                    failed = true;
                }
            }
        }
    }
    if failed {
        return 2;
    }
    let files = match walk::deduplicate(files) {
        Ok(files) => files,
        Err((path, error)) => {
            eprintln!("{}: {error}", path.display());
            return 2;
        }
    };
    let mut inputs = par::map(files, options.jobs, |path| prepare(Some(path), &options));
    if stdin {
        inputs.push(prepare(None, &options));
    }
    let mut prepared = Vec::with_capacity(inputs.len());
    for input in inputs {
        match input {
            Ok(input) => prepared.push(input),
            Err(error) => {
                eprint!("{error}");
                failed = true;
            }
        }
    }
    if failed {
        return 2;
    }
    let mut output = io::stdout().lock();
    let mut status = 0;
    if options.json {
        status = report(&prepared, options.mode, options.edits, &mut output);
    } else {
        for input in &prepared {
            status = status.max(apply(input, options.mode, &mut output));
        }
    }
    if let Err(error) = output.flush() {
        eprintln!("stdout: {error}");
        status = 2;
    }
    status
}

fn prepare(path: Option<PathBuf>, options: &Options) -> Result<Prepared, String> {
    let label = path.as_ref().map_or_else(
        || options.stdin_label.clone(),
        |path| path.display().to_string(),
    );
    let source = path
        .as_ref()
        .map_or_else(
            || io::read_to_string(io::stdin().lock()),
            fs::read_to_string,
        )
        .map_err(|error| format!("{label}: {error}\n"))?;
    let formatted = match options.lines {
        Some((start, end)) => recant_fmt::format_lines(&source, start, end),
        None => recant_fmt::format_str(&source),
    }
    .map_err(|diagnostics| format!("{label}:\n{}", human_all(&diagnostics, &source)))?;
    let changed = source != formatted;
    let diff = (options.mode == Mode::Diff && changed)
        .then(|| recant_fmt::unified_diff(&label, &source, &formatted));
    let edits = if options.edits && changed {
        recant_fmt::format_edits(&source, &formatted)
    } else {
        Vec::new()
    };
    Ok(Prepared {
        path,
        label,
        formatted,
        changed,
        diff,
        edits,
    })
}

fn apply(input: &Prepared, mode: Mode, output: &mut impl Write) -> u8 {
    let label = &input.label;
    let (result, differs) = match (mode, &input.path) {
        (Mode::Check, _) => {
            if input.changed {
                eprintln!("{label}");
            }
            (Ok(()), input.changed)
        }
        (Mode::Diff, _) => {
            let diff = input.diff.as_deref().unwrap_or_default();
            (output.write_all(diff.as_bytes()), input.changed)
        }
        (Mode::Stdout, _) | (Mode::Rewrite, None) => {
            (output.write_all(input.formatted.as_bytes()), false)
        }
        (Mode::Rewrite, Some(path)) if input.changed => {
            (recant_fmt::replace_file(path, &input.formatted), false)
        }
        (Mode::Rewrite, Some(_)) => (Ok(()), false),
    };
    if let Err(error) = result {
        eprintln!("{label}: {error}");
        return 2;
    }
    u8::from(differs)
}

fn report(inputs: &[Prepared], mode: Mode, edits: bool, output: &mut impl Write) -> u8 {
    if mode == Mode::Rewrite {
        for input in inputs {
            if apply(input, mode, output) != 0 {
                return 2;
            }
        }
    }
    let entries = inputs.iter().map(|input| JsonEntry {
        path: &input.label,
        changed: input.changed,
        diff: input.diff.as_deref(),
    });
    let name = match mode {
        Mode::Check => "check",
        Mode::Diff => "diff",
        Mode::Rewrite | Mode::Stdout => "write",
    };
    let json = if edits {
        let files: Vec<_> = entries
            .zip(inputs.iter().map(|input| input.edits.as_slice()))
            .collect();
        recant_fmt::format_json_with_edits(name, &files)
    } else {
        recant_fmt::format_json(name, &entries.collect::<Vec<_>>())
    };
    if let Err(error) = output.write_all(json.as_bytes()) {
        eprintln!("stdout: {error}");
        return 2;
    }
    u8::from(mode != Mode::Rewrite && inputs.iter().any(|input| input.changed))
}

fn main() -> ExitCode {
    if env::args_os().skip(1).eq(["--version"]) {
        println!("recant-fmt {}", env!("CARGO_PKG_VERSION"));
        return ExitCode::SUCCESS;
    }
    ExitCode::from(match options() {
        Ok(Some(options)) => run(options),
        Ok(None) => {
            println!("{USAGE}");
            println!("  --jobs N           Use up to N workers for file inputs");
            println!("  --lines START:END  Format an inclusive line range in one file or -");
            println!("  --edits            Include replacement spans in --json reports");
            0
        }
        Err(error) => {
            eprintln!("{error}\n{USAGE}");
            2
        }
    })
}
