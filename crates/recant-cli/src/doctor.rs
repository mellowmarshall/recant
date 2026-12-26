use crate::{exit::Exit, stages};
use recant_smt::solver;
use recant_syntax::render::string;
use std::ffi::OsStr;
use std::fmt::Write;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

const VERSION: &str = env!("CARGO_PKG_VERSION");
const INSTALL: &str =
    "Extract the Recant release bundle and keep its bin and share directories together.";
const STDLIB: &str = "spec/lang/examples/scoped";
const USAGE: &str = "expected recant doctor [--json] [--project DIR] [--strict] [--agent]";

#[path = "doctor_agent.rs"]
mod agent;
#[path = "doctor_project.rs"]
mod project;

#[doc = "Options for the toolchain health check."]
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Args {
    json: bool,
    strict: bool,
    agent: bool,
    project: Option<PathBuf>,
}

pub(crate) fn parse(args: &[String]) -> Result<Option<Args>, String> {
    let mut out = Args {
        json: false,
        strict: false,
        agent: false,
        project: None,
    };
    let mut rest = args.iter();
    while let Some(arg) = rest.next() {
        match arg.as_str() {
            "--help" | "-h" => return Ok(None),
            "--json" if !out.json => out.json = true,
            "--strict" if !out.strict => out.strict = true,
            "--agent" if !out.agent => out.agent = true,
            "--project" if out.project.is_none() => {
                let dir = rest
                    .next()
                    .filter(|dir| !dir.is_empty() && !dir.starts_with('-'))
                    .ok_or_else(|| format!("--project needs a directory; {USAGE}"))?;
                if !fs::metadata(dir).is_ok_and(|meta| meta.is_dir()) {
                    return Err(format!("--project {dir} is not a directory"));
                }
                out.project = Some(PathBuf::from(dir));
            }
            "--json" | "--strict" | "--agent" | "--project" => {
                return Err(format!("duplicate {arg}; {USAGE}"));
            }
            _ => return Err(USAGE.into()),
        }
    }
    Ok(Some(out))
}

#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
enum Status {
    Ok,
    Missing,
    Mismatch,
}

impl Status {
    fn name(self) -> &'static str {
        match self {
            Self::Ok => "ok",
            Self::Missing => "missing",
            Self::Mismatch => "mismatch",
        }
    }
}

struct Check {
    name: &'static str,
    required: bool,
    status: Status,
    path: Option<PathBuf>,
    version: Option<String>,
    pin: Option<&'static str>,
    hint: String,
}

impl Check {
    fn new(name: &'static str, required: bool, path: Option<PathBuf>, hint: &str) -> Self {
        Self {
            name,
            required,
            status: if path.is_some() {
                Status::Ok
            } else {
                Status::Missing
            },
            path,
            version: None,
            pin: None,
            hint: hint.into(),
        }
    }

    fn mismatch(&mut self, reason: &str) {
        self.status = Status::Mismatch;
        self.hint = format!("{reason}. {}", self.hint);
    }

    fn group(&self) -> &'static str {
        if self.required {
            "required"
        } else {
            "optional"
        }
    }

    fn json(&self) -> String {
        let nullable = |s: Option<&str>| s.map_or_else(|| "null".into(), string);
        let path = self.path.as_deref().map(Path::to_string_lossy);
        format!(
            "{{\"name\":{},\"required\":{},\"status\":{},\"path\":{},\"version\":{},\"pin\":{},\"hint\":{}}}",
            string(self.name),
            self.required,
            string(self.status.name()),
            nullable(path.as_deref()),
            nullable(self.version.as_deref()),
            nullable(self.pin),
            string(&self.hint),
        )
    }
}

fn executable(path: &Path) -> bool {
    fs::metadata(path).is_ok_and(|meta| {
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            meta.is_file() && meta.permissions().mode() & 0o111 != 0
        }
        #[cfg(not(unix))]
        meta.is_file()
    })
}

fn find<'a>(name: &OsStr, dirs: impl IntoIterator<Item = &'a Path>) -> Option<PathBuf> {
    let name = Path::new(name);
    if name.components().count() > 1 || name.is_absolute() {
        return std::path::absolute(name)
            .ok()
            .filter(|path| executable(path));
    }
    dirs.into_iter()
        .map(|dir| {
            let mut file = name.as_os_str().to_owned();
            file.push(std::env::consts::EXE_SUFFIX);
            dir.join(file)
        })
        .find(|path| executable(path))
}

fn probe(path: &Path, arg: &str) -> Result<String, String> {
    let out = Command::new(path)
        .arg(arg)
        .stdin(Stdio::null())
        .output()
        .map_err(|e| e.to_string())?;
    if !out.status.success() {
        return Err(format!("{arg} returned {}", out.status));
    }
    let stdout = String::from_utf8_lossy(&out.stdout);
    let stderr = String::from_utf8_lossy(&out.stderr);
    stdout
        .lines()
        .chain(stderr.lines())
        .map(|line| line.trim().trim_start_matches('*').trim())
        .find(|line| line.bytes().any(|byte| byte.is_ascii_digit()))
        .map(str::to_owned)
        .ok_or_else(|| format!("{arg} did not report a version"))
}

fn companion(name: &'static str, bin: Option<&Path>, dirs: &[PathBuf]) -> Check {
    let path = find(
        name.as_ref(),
        bin.into_iter().chain(dirs.iter().map(PathBuf::as_path)),
    );
    let mut check = Check::new(name, true, path, INSTALL);
    if let Some(path) = &check.path {
        match probe(path, "--version") {
            Ok(line) => {
                let actual = line
                    .strip_prefix(name)
                    .and_then(|rest| rest.strip_prefix(' '));
                check.version = Some(actual.unwrap_or(&line).to_owned());
                if actual != Some(VERSION) {
                    check.mismatch(&format!("Expected {name} {VERSION}"));
                }
            }
            Err(e) => check.mismatch(&e),
        }
    }
    check
}

fn has_sources(dir: &Path) -> bool {
    fs::read_dir(dir).is_ok_and(|mut entries| {
        entries.any(|entry| {
            entry
                .is_ok_and(|e| e.path().extension() == Some(OsStr::new("rc")) && e.path().is_file())
        })
    })
}

fn stdlib(bin: Option<&Path>) -> Check {
    let installed = bin
        .and_then(Path::parent)
        .map(|prefix| prefix.join("share/recant/stdlib"));
    let cwd = std::env::current_dir().ok();
    let sources = cwd
        .as_deref()
        .into_iter()
        .chain(bin)
        .flat_map(|path| path.ancestors().map(|p| p.join(STDLIB)));
    let path = installed
        .into_iter()
        .chain(sources)
        .find(|p| has_sources(p));
    Check::new("stdlib", true, path, INSTALL)
}

fn z3() -> Check {
    let bin = solver::binary_path();
    let bin = std::path::absolute(&bin).unwrap_or(bin);
    let mut check = Check::new(
        "z3",
        true,
        Some(bin.clone()),
        &format!(
            "Run scripts/smt/setup.sh from a Recant checkout to install Z3 {}, or set RECANT_TOOLS to the tools directory.",
            solver::version(),
        ),
    );
    check.pin = Some(solver::binary_sha256());
    match fs::metadata(&bin) {
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => check.status = Status::Missing,
        Ok(meta) if !meta.is_file() => {
            check.mismatch(&format!("{} is not a regular file", bin.display()))
        }
        _ => match solver::verified_version(&bin) {
            Ok(line) => check.version = Some(line),
            Err(e) => check.mismatch(&e),
        },
    }
    check
}

fn optional(dirs: &[PathBuf]) -> impl Iterator<Item = Check> + '_ {
    [
        (
            "bend",
            "version",
            "Install Bend 2 from https://github.com/bendlang/bend and add it to PATH.",
        ),
        (
            "clang",
            "--version",
            "Install Clang and add it to PATH, or set RECANT_CLANG.",
        ),
        (
            "rustc",
            "--version",
            "Install Rust from https://rustup.rs and add rustc to PATH.",
        ),
        (
            "ngspice",
            "--version",
            "Install ngspice and add it to PATH.",
        ),
        (
            "iverilog",
            "-V",
            "Install Icarus Verilog and add iverilog to PATH.",
        ),
    ]
    .into_iter()
    .map(|(name, arg, hint)| {
        let bin = if name == "clang" {
            recant_lift::clang::clang_bin()
        } else {
            name.into()
        };
        let mut check = Check::new(
            name,
            false,
            find(&bin, dirs.iter().map(PathBuf::as_path)),
            hint,
        );
        if let Some(path) = &check.path {
            let version = probe(path, arg).or_else(|err| {
                if name == "bend" {
                    probe(path, "--version")
                } else {
                    Err(err)
                }
            });
            match version {
                Ok(line) => {
                    if name == "bend" && !line.to_ascii_lowercase().starts_with("bend 2.") {
                        check.mismatch("Expected Bend 2");
                    }
                    check.version = Some(line);
                }
                Err(e) => check.mismatch(&e),
            }
        }
        check
    })
}

fn human(checks: &[Check], status: Status, required: usize, strict: bool) -> String {
    let version_width = checks
        .iter()
        .filter_map(|check| check.version.as_deref())
        .map(|version| version.chars().count())
        .fold("Version".len(), usize::max);
    let mut out = format!(
        "{:<12} {:<8} {:<8} {:<version_width$} {}\n",
        "Check", "Group", "Status", "Version", "Path",
    );
    for check in checks {
        let path = check.path.as_deref().map(Path::to_string_lossy);
        let _ = writeln!(
            out,
            "{:<12} {:<8} {:<8} {:<version_width$} {}",
            check.name,
            check.group(),
            check.status.name(),
            check.version.as_deref().unwrap_or("-"),
            path.as_deref().unwrap_or("-"),
        );
    }
    for check in checks {
        if let Some(pin) = check.pin {
            let _ = writeln!(out, "{} pin (SHA-256): {pin}", check.name);
        }
        if check.status != Status::Ok {
            let _ = writeln!(out, "{}: {}", check.name, check.hint);
        }
    }
    let _ = writeln!(
        out,
        "Toolchain: {} ({required} required, {} optional{})",
        status.name(),
        checks.len() - required,
        if strict { ", strict" } else { "" },
    );
    out
}

pub(crate) fn command(args: Args) -> Result<Exit, Exit> {
    let exe = std::env::current_exe().ok();
    let bin = exe.as_deref().and_then(Path::parent);
    let dirs = std::env::var_os("PATH")
        .iter()
        .filter(|path| !path.is_empty())
        .flat_map(std::env::split_paths)
        .filter(|dir| !dir.as_os_str().is_empty())
        .filter_map(|dir| std::path::absolute(&dir).ok())
        .collect::<Vec<_>>();
    let mut this = Check::new("recant", true, exe.clone(), INSTALL);
    this.version = Some(VERSION.into());
    let mut checks = vec![this];
    checks
        .extend(["recant-fmt", "recant-lsp", "recant-emu"].map(|name| companion(name, bin, &dirs)));
    checks.extend([stdlib(bin), z3()]);
    let mut project_checked_agent_docs = false;
    if let Some(dir) = &args.project {
        let proj = project::checks(dir);
        project_checked_agent_docs = proj.iter().any(|c| c.name == "agent_docs");
        checks.extend(proj);
    }
    if args.agent {
        checks.extend(agent::checks(
            exe.as_deref(),
            bin,
            args.project.as_deref(),
            project_checked_agent_docs,
        ));
    }
    let required = checks.len();
    checks.extend(optional(&dirs));
    let gated = if args.strict {
        &checks[..]
    } else {
        &checks[..required]
    };
    let status = gated
        .iter()
        .map(|check| check.status)
        .max()
        .unwrap_or(Status::Ok);

    let out = if args.json {
        let items: Vec<_> = checks.iter().map(Check::json).collect();
        format!(
            "{{\"status\":{},\"required\":{required},\"optional\":{},\"strict\":{},\"checks\":[{}]}}\n",
            string(status.name()),
            checks.len() - required,
            args.strict,
            items.join(","),
        )
    } else {
        human(&checks, status, required, args.strict)
    };
    stages::say(&out)?;
    Ok(if status == Status::Ok {
        Exit::Ok
    } else {
        Exit::Diagnostics
    })
}
