use crate::{args::Cmd, exit::Exit, fmt_diff, stages, test_runner};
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

#[doc = "Arguments for source formatting."]
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Args {
    mode: Mode,
    json: bool,
    stdin_path: Option<String>,
    paths: Vec<String>,
}

pub(crate) fn parse(args: &[String]) -> Result<Option<Cmd>, String> {
    if matches!(args, [flag] if flag == "--help" || flag == "-h") {
        return Ok(None);
    }
    let mut mode = Mode::Stdout;
    let mut json = false;
    let mut stdin_path = None;
    let mut paths = Vec::new();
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
            flag if !positional && flag.starts_with('-') && flag != "-" => {
                return Err(format!("fmt: unknown flag {flag}"));
            }
            _ => paths.push(arg.clone()),
        }
    }
    if mode == Mode::Stdout && paths.len() != 1 {
        return Err(
            "fmt needs one file or -; use --check, --write or --diff for multiple paths".into(),
        );
    }
    if json && mode == Mode::Stdout {
        return Err("fmt: --json needs --check, --write or --diff".into());
    }
    let stdin = paths.iter().filter(|p| p.as_str() == "-").count();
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
        paths,
    })))
}

fn paths(c: &Args) -> Result<Vec<String>, (Exit, String)> {
    if c.mode == Mode::Stdout {
        let path = &c.paths[0];
        if path != "-" && Path::new(path).is_dir() {
            return Err((
                Exit::Usage,
                format!("{path}: is a directory; use --check, --write or --diff for directories"),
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
        let (display, source) = if path == "-" {
            let mut source = String::new();
            std::io::stdin()
                .read_to_string(&mut source)
                .map_err(|e| stages::fail(Exit::Io, format!("stdin: {e}")))?;
            (c.stdin_path.clone().unwrap_or(path.clone()), source)
        } else {
            let source = std::fs::read_to_string(&path)
                .map_err(|e| stages::fail(Exit::Io, format!("{path}: {e}")))?;
            (path.clone(), source)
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
            Mode::Write if changed => std::fs::write(&path, &canonical)
                .map_err(|e| stages::fail(Exit::Io, format!("{path}: {e}")))?,
            Mode::Diff => {
                diff = fmt_diff::unified(&display, &source, &canonical);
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
