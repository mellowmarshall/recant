#![doc = "Command-line interface for the Recant source formatter."]

mod walk;

use recant_syntax::render::{human_all, string};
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
    stdin_label: String,
    targets: Vec<Target>,
}

fn options() -> Result<Option<Options>, String> {
    let mut mode = None;
    let mut targets = Vec::new();
    let mut stdin_label = None;
    let mut flags = true;
    let mut json = false;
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
    source: String,
    formatted: String,
}

fn run(options: Options) -> u8 {
    let mut files = BTreeSet::new();
    let mut stdin = false;
    let mut failed = false;
    for target in options.targets {
        match target {
            Target::Stdin => stdin = true,
            Target::File(path) => {
                if let Err(error) = walk::collect(&path, &mut files) {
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
    let mut inputs: Vec<_> = files.into_iter().map(Some).collect();
    if stdin {
        inputs.push(None);
    }
    let prepared: Vec<_> = inputs
        .into_iter()
        .map(|path| prepare(path, &options.stdin_label))
        .collect();
    if prepared.iter().any(Option::is_none) {
        return 2;
    }
    let mut output = io::stdout().lock();
    let mut status = 0;
    if options.json {
        status = report(prepared.iter().flatten(), options.mode, &mut output);
    } else {
        for input in prepared.iter().flatten() {
            status = status.max(apply(input, options.mode, &mut output));
        }
    }
    if let Err(error) = output.flush() {
        eprintln!("stdout: {error}");
        status = 2;
    }
    status
}

fn prepare(path: Option<PathBuf>, stdin_label: &str) -> Option<Prepared> {
    let label = path
        .as_ref()
        .map_or_else(|| stdin_label.to_owned(), |path| path.display().to_string());
    let source = match path.as_ref().map_or_else(
        || io::read_to_string(io::stdin().lock()),
        fs::read_to_string,
    ) {
        Ok(source) => source,
        Err(error) => {
            eprintln!("{label}: {error}");
            return None;
        }
    };
    match recant_fmt::format_str(&source) {
        Ok(formatted) => Some(Prepared {
            path,
            label,
            source,
            formatted,
        }),
        Err(diagnostics) => {
            eprint!("{label}:\n{}", human_all(&diagnostics, &source));
            None
        }
    }
}

fn apply(input: &Prepared, mode: Mode, output: &mut impl Write) -> u8 {
    let Prepared {
        path,
        label,
        source,
        formatted,
    } = input;
    let changed = formatted != source;
    let (result, differs) = match (mode, path) {
        (Mode::Check, _) => {
            if changed {
                eprintln!("{label}");
            }
            (Ok(()), changed)
        }
        (Mode::Diff, _) if changed => {
            let diff = recant_fmt::unified_diff(label, source, formatted);
            (output.write_all(diff.as_bytes()), true)
        }
        (Mode::Diff, _) => (Ok(()), false),
        (Mode::Stdout, _) | (Mode::Rewrite, None) => {
            (output.write_all(formatted.as_bytes()), false)
        }
        (Mode::Rewrite, Some(path)) if changed => {
            (recant_fmt::replace_file(path, formatted), false)
        }
        (Mode::Rewrite, Some(_)) => (Ok(()), false),
    };
    if let Err(error) = result {
        eprintln!("{label}: {error}");
        return 2;
    }
    u8::from(differs)
}

fn report<'a>(
    inputs: impl Iterator<Item = &'a Prepared>,
    mode: Mode,
    output: &mut impl Write,
) -> u8 {
    let mut files = Vec::new();
    for input in inputs {
        let changed = input.formatted != input.source;
        if let (Mode::Rewrite, Some(path), true) = (mode, &input.path, changed)
            && let Err(error) = recant_fmt::replace_file(path, &input.formatted)
        {
            eprintln!("{}: {error}", input.label);
            return 2;
        }
        let diff = if mode == Mode::Diff && changed {
            recant_fmt::unified_diff(&input.label, &input.source, &input.formatted)
        } else {
            String::new()
        };
        files.push((input.label.as_str(), changed, diff));
    }
    let changed = files.iter().filter(|f| f.1).count();
    let entries: Vec<String> = files
        .iter()
        .map(|(path, changed, diff)| {
            let diff = if mode == Mode::Diff && *changed {
                format!(",\"diff\":{}", string(diff))
            } else {
                String::new()
            };
            format!("{{\"path\":{},\"changed\":{changed}{diff}}}", string(path))
        })
        .collect();
    let name = match mode {
        Mode::Check => "check",
        Mode::Diff => "diff",
        Mode::Rewrite | Mode::Stdout => "write",
    };
    let json = format!(
        "{{\"schema\":\"recant.fmt.v1\",\"mode\":{},\"clean\":{},\"checked\":{},\"changed\":{changed},\"files\":[{}]}}\n",
        string(name),
        changed == 0,
        files.len(),
        entries.join(",")
    );
    if let Err(error) = output.write_all(json.as_bytes()) {
        eprintln!("stdout: {error}");
        return 2;
    }
    u8::from(changed > 0 && mode != Mode::Rewrite)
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
            0
        }
        Err(error) => {
            eprintln!("{error}\n{USAGE}");
            2
        }
    })
}
