use crate::{args::Cmd, exit::Exit, stages, test_runner};
use recant_syntax::manifest::Manifest;
use recant_syntax::render::string;
use std::io::Read;
use std::path::Path;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Mode {
    Stdout,
    Check,
    Write,
    Diff,
}

impl Mode {
    fn name(self) -> &'static str {
        match self {
            Mode::Stdout => "stdout",
            Mode::Check => "check",
            Mode::Write => "write",
            Mode::Diff => "diff",
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
enum Target {
    Stdin,
    File(String),
}

#[doc = "Arguments for source formatting."]
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Args {
    mode: Mode,
    json: bool,
    stdin_path: Option<String>,
    targets: Vec<Target>,
}

pub(crate) fn parse(args: &[String]) -> Result<Option<Cmd>, String> {
    if matches!(args, [flag] if flag == "--help" || flag == "-h") {
        return Ok(None);
    }
    let mut mode = Mode::Stdout;
    let mut json = false;
    let mut stdin_path = None;
    let mut targets = Vec::new();
    let mut positional = false;
    let mut rest = args.iter();
    while let Some(arg) = rest.next() {
        match arg.as_str() {
            "--" if !positional => positional = true,
            "--check" | "--write" | "--diff" if !positional => {
                if mode != Mode::Stdout {
                    return Err("fmt accepts only one of --check, --write or --diff, once".into());
                }
                mode = match arg.as_str() {
                    "--check" => Mode::Check,
                    "--write" => Mode::Write,
                    _ => Mode::Diff,
                };
            }
            "--json" if !positional => {
                if json {
                    return Err("fmt accepts --json once".into());
                }
                json = true;
            }
            flag if !positional && flag.split('=').next() == Some("--stdin-filepath") => {
                let value = match flag.strip_prefix("--stdin-filepath=") {
                    Some(value) => value,
                    None => rest
                        .next()
                        .ok_or("fmt: --stdin-filepath needs a PATH")?
                        .as_str(),
                };
                if value.is_empty() {
                    return Err("fmt: --stdin-filepath needs a non-empty PATH".into());
                }
                if stdin_path.replace(value.to_owned()).is_some() {
                    return Err("fmt accepts --stdin-filepath once".into());
                }
            }
            "-" if !positional => targets.push(Target::Stdin),
            flag if !positional && flag.starts_with('-') => {
                return Err(format!("fmt: unknown flag {flag}"));
            }
            _ => targets.push(Target::File(arg.clone())),
        }
    }
    if mode == Mode::Stdout && targets.len() != 1 {
        return Err(
            "fmt needs one file or -; use --check, --write or --diff for multiple paths".into(),
        );
    }
    if json && mode == Mode::Stdout {
        return Err("fmt: --json needs --check, --write or --diff".into());
    }
    let stdin = targets
        .iter()
        .filter(|t| matches!(t, Target::Stdin))
        .count();
    if stdin > 1 || (stdin != 0 && mode == Mode::Write) {
        return Err("fmt: stdin is accepted once and cannot be used with --write".into());
    }
    if stdin_path.is_some() && stdin == 0 {
        return Err("fmt: --stdin-filepath needs the stdin path -".into());
    }
    Ok(Some(Cmd::Fmt(Args {
        mode,
        json,
        stdin_path,
        targets,
    })))
}

fn paths(c: &Args) -> Result<Vec<Target>, (Exit, String)> {
    if c.mode == Mode::Stdout {
        if let Target::File(path) = &c.targets[0]
            && Path::new(path).is_dir()
        {
            return Err((
                Exit::Usage,
                format!("{path}: is a directory; use --check, --write or --diff for directories"),
            ));
        }
        return Ok(c.targets.clone());
    }
    let files: Vec<String> = if c.targets.is_empty() {
        match Manifest::discover(Path::new(".")).map_err(|e| (Exit::Io, e.to_string()))? {
            Some(manifest) => test_runner::project_sources(&manifest).map_err(|e| (Exit::Io, e))?,
            None => discover(&[".".into()]).map_err(|e| (Exit::Io, e))?,
        }
    } else {
        let named: Vec<String> = c
            .targets
            .iter()
            .filter_map(|t| match t {
                Target::File(path) => Some(path.clone()),
                Target::Stdin => None,
            })
            .collect();
        if named.is_empty() {
            Vec::new()
        } else {
            discover(&named).map_err(|e| (Exit::Io, e))?
        }
    };
    let mut selected: Vec<Target> = files.into_iter().map(Target::File).collect();
    if c.targets.contains(&Target::Stdin) {
        selected.push(Target::Stdin);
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
    for target in paths {
        let (path, display, source) = match target {
            Target::Stdin => {
                let mut source = String::new();
                std::io::stdin()
                    .read_to_string(&mut source)
                    .map_err(|e| stages::fail(Exit::Io, format!("stdin: {e}")))?;
                let display = c.stdin_path.clone().unwrap_or_else(|| "-".into());
                (None, display, source)
            }
            Target::File(path) => {
                let source = std::fs::read_to_string(&path)
                    .map_err(|e| stages::fail(Exit::Io, format!("{path}: {e}")))?;
                (Some(path.clone()), path, source)
            }
        };
        let canonical = recant_fmt::format_str(&source).map_err(|ds| {
            stages::fail(
                Exit::Diagnostics,
                format!(
                    "{display}: {}",
                    recant_syntax::render::human_all(&ds, &source)
                ),
            )
        })?;
        formatted.push((path, display, source, canonical));
    }
    let mut files = Vec::new();
    for (path, display, source, canonical) in formatted {
        let changed = source != canonical;
        let mut diff = String::new();
        match c.mode {
            Mode::Stdout => stages::say(&canonical)?,
            Mode::Check if changed && !c.json => stages::say(&format!("{display}\n"))?,
            Mode::Write if changed => {
                if let Some(path) = &path {
                    recant_fmt::replace_file(Path::new(path), &canonical)
                        .map_err(|e| stages::fail(Exit::Io, format!("{path}: {e}")))?;
                }
            }
            Mode::Diff => {
                diff = recant_fmt::unified_diff(&display, &source, &canonical);
                if !c.json {
                    stages::say(&diff)?;
                }
            }
            _ => {}
        }
        files.push((display, changed, diff));
    }
    let changed = files.iter().filter(|f| f.1).count();
    if c.json {
        stages::say(&json(c.mode, &files))?;
    }
    Ok(match c.mode {
        Mode::Check | Mode::Diff if changed > 0 => Exit::Diagnostics,
        _ => Exit::Ok,
    })
}

fn json(mode: Mode, files: &[(String, bool, String)]) -> String {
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
    format!(
        "{{\"schema\":\"recant.fmt.v1\",\"mode\":{},\"clean\":{},\"checked\":{},\"changed\":{changed},\"files\":[{}]}}\n",
        string(mode.name()),
        changed == 0,
        files.len(),
        entries.join(",")
    )
}
