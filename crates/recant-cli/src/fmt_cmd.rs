use crate::{args::Cmd, exit::Exit, stages, test_runner};
use recant_syntax::manifest::Manifest;
use std::io::Read;
use std::path::Path;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Mode {
    Stdout,
    Check,
    Write,
}

#[doc = "Arguments for source formatting."]
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Args {
    mode: Mode,
    paths: Vec<String>,
}

pub(crate) fn parse(args: &[String]) -> Result<Option<Cmd>, String> {
    if matches!(args, [flag] if flag == "--help" || flag == "-h") {
        return Ok(None);
    }
    let mut mode = Mode::Stdout;
    let mut paths = Vec::new();
    let mut positional = false;
    for arg in args {
        match arg.as_str() {
            "--" if !positional => positional = true,
            "--check" | "--write" if !positional => {
                if mode != Mode::Stdout {
                    return Err("fmt accepts only one of --check or --write, once".into());
                }
                mode = if arg == "--check" {
                    Mode::Check
                } else {
                    Mode::Write
                };
            }
            flag if !positional && flag.starts_with('-') && flag != "-" => {
                return Err(format!("fmt: unknown flag {flag}"));
            }
            _ => paths.push(arg.clone()),
        }
    }
    if mode == Mode::Stdout && paths.len() != 1 {
        return Err("fmt needs one file or -; use --check or --write for multiple paths".into());
    }
    let stdin = paths.iter().filter(|p| p.as_str() == "-").count();
    if stdin > 1 || (stdin != 0 && mode == Mode::Write) {
        return Err("fmt: stdin is accepted once and cannot be used with --write".into());
    }
    Ok(Some(Cmd::Fmt(Args { mode, paths })))
}

fn paths(c: &Args) -> Result<Vec<String>, (Exit, String)> {
    if c.mode == Mode::Stdout {
        let path = &c.paths[0];
        if path != "-" && Path::new(path).is_dir() {
            return Err((
                Exit::Usage,
                format!("{path}: is a directory; use --check or --write for directories"),
            ));
        }
        return Ok(c.paths.clone());
    }
    if c.paths.is_empty() {
        if let Some(manifest) =
            Manifest::discover(Path::new(".")).map_err(|e| (Exit::Io, e.to_string()))?
        {
            return test_runner::project_sources(&manifest).map_err(|e| (Exit::Io, e));
        }
        return discover(&[".".into()]).map_err(|e| (Exit::Io, e));
    }
    let files: Vec<_> = c
        .paths
        .iter()
        .filter(|p| p.as_str() != "-")
        .cloned()
        .collect();
    let mut selected = if files.is_empty() {
        Vec::new()
    } else {
        discover(&files).map_err(|e| (Exit::Io, e))?
    };
    if c.paths.iter().any(|p| p == "-") {
        selected.push("-".into());
    }
    Ok(selected)
}

fn discover(paths: &[String]) -> Result<Vec<String>, String> {
    let mut errors = Vec::new();
    let selected = test_runner::discover(paths, None, &mut errors);
    if errors.is_empty() {
        Ok(selected)
    } else {
        Err(errors.join("\n"))
    }
}

pub(crate) fn command(c: &Args) -> Result<Exit, Exit> {
    let paths = paths(c).map_err(|(code, e)| stages::fail(code, e))?;
    let mut formatted = Vec::new();
    for path in paths {
        let source = if path == "-" {
            let mut source = String::new();
            std::io::stdin()
                .read_to_string(&mut source)
                .map_err(|e| stages::fail(Exit::Io, format!("stdin: {e}")))?;
            source
        } else {
            std::fs::read_to_string(&path)
                .map_err(|e| stages::fail(Exit::Io, format!("{path}: {e}")))?
        };
        let canonical = recant_fmt::format_str(&source).map_err(|ds| {
            stages::fail(
                Exit::Diagnostics,
                format!("{path}: {}", recant_syntax::render::human_all(&ds, &source)),
            )
        })?;
        formatted.push((path, source != canonical, canonical));
    }
    let mut drift = false;
    for (path, changed, canonical) in formatted {
        match c.mode {
            Mode::Stdout => stages::say(&canonical)?,
            Mode::Check if changed => {
                stages::say(&format!("{path}\n"))?;
                drift = true;
            }
            Mode::Write if changed => std::fs::write(&path, canonical)
                .map_err(|e| stages::fail(Exit::Io, format!("{path}: {e}")))?,
            _ => {}
        }
    }
    Ok(if drift { Exit::Diagnostics } else { Exit::Ok })
}
