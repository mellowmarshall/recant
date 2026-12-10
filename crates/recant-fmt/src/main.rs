#![doc = "Command-line interface for the Recant source formatter."]

mod rewrite;
mod walk;

use recant_syntax::render::human_all;
use std::collections::BTreeSet;
use std::env;
use std::ffi::OsStr;
use std::fs;
use std::io::{self, Write};
use std::path::{Path, PathBuf};
use std::process::ExitCode;

const USAGE: &str =
    "Usage: recant-fmt [--check | --diff | --stdout] [--stdin-filepath PATH] [PATH...]";

#[derive(Clone, Copy, PartialEq, Eq)]
enum Mode {
    Rewrite,
    Check,
    Diff,
    Stdout,
}

struct Options {
    mode: Mode,
    stdin_label: String,
    paths: Vec<PathBuf>,
}

fn options() -> Result<Option<Options>, String> {
    let mut mode = None;
    let mut paths = Vec::new();
    let mut stdin_label = None;
    let mut flags = true;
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
            (true, _) if arg.as_encoded_bytes().starts_with(b"-") && arg != "-" => {
                return Err(format!("unknown option {}", arg.to_string_lossy()));
            }
            _ => paths.push(arg.into()),
        }
    }
    if stdin_label.is_some() && !paths.iter().any(|path| path == Path::new("-")) {
        return Err("--stdin-filepath requires -".into());
    }
    if paths.is_empty() {
        paths.push(PathBuf::from("."));
    }
    Ok(Some(Options {
        mode: mode.unwrap_or(Mode::Rewrite),
        stdin_label: stdin_label.unwrap_or_else(|| "-".into()),
        paths,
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
    for path in options.paths {
        if path == Path::new("-") {
            stdin = true;
        } else if let Err(error) = walk::collect(&path, &mut files) {
            eprintln!("{}: {error}", path.display());
            failed = true;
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
    for input in prepared.iter().flatten() {
        status = status.max(apply(input, options.mode, &mut output));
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
        (Mode::Rewrite, Some(path)) if changed => (rewrite::replace(path, formatted), false),
        (Mode::Rewrite, Some(_)) => (Ok(()), false),
    };
    if let Err(error) = result {
        eprintln!("{label}: {error}");
        return 2;
    }
    u8::from(differs)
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
