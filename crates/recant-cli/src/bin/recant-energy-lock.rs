//! `recant-energy-lock` (#390, slice 1 of #24), run from the repository
//! root:
//!
//! - `recant-energy-lock LOCK [--check]`: write LOCK (`energy.lock`) from
//!   the programs' R-MIR (recant_cli::energy_programs), and refuse every
//!   entry point over its budget (`config/energy.budgets`,
//!   recant_cli::energy_budget, and each native program's own
//!   `#[budget(...)]` limits, recant_cli::source_budget). With `--check`,
//!   write nothing and fail if LOCK is stale. scripts/generate/all.sh runs
//!   it so.
//! - `recant-energy-lock ratchet [--base REF] [--pr-body FILE]`: the
//!   ratchet (recant_cli::energy_lock): the raises from the lock of the
//!   base (REF, default `$PLAYBOOK_BASE`, from where the branch left it)
//!   to the lock in the working tree, judged against the PR body (FILE,
//!   default `$SHIP_QUEUE_BODYFILE`). A base that is not a commit fails;
//!   a commit with no lock has nothing locked. With raises and no body it fails: the body is where a raise
//!   is declared. The playbook's `tools` steps run it (playbook.json).

use recant_cli::energy_budget::{self, check};
use recant_cli::energy_lock::{self, PATH, judge, raises};
use recant_cli::energy_programs::{all, lock, native, under_contract};
use recant_cli::source_budget;
use recant_syntax::manifest::Manifest;
use std::path::{Component, Path, PathBuf};
use std::process::{Command, ExitCode};

const USAGE: &str = "usage: recant-energy-lock [LOCK] [--check] | recant-energy-lock ratchet [--base REF] [--pr-body FILE]\nLOCK defaults to the project's [energy].lock or energy.lock when recant.toml is present.";

fn generate(out: &Path, check_only: bool, project: Option<&Manifest>) -> Result<bool, String> {
    let programs = if let Some(project) = project {
        let mut programs = Vec::new();
        for path in recant_cli::test_runner::project_sources(project)? {
            let file = Path::new(&path);
            let id = file.strip_prefix(project.root()).unwrap_or(file);
            if let Some(program) = native(&id.to_string_lossy().replace('\\', "/"), file)? {
                programs.push(program);
            }
        }
        programs
    } else {
        all(Path::new("."))?
    };
    let budget_path = project
        .and_then(|m| m.energy.budgets.as_ref().map(|p| m.root().join(p)))
        .unwrap_or_else(|| {
            project.map_or_else(
                || PathBuf::from(energy_budget::PATH),
                |m| m.root().join(energy_budget::PATH),
            )
        });
    let budget_name = budget_path
        .to_str()
        .ok_or_else(|| format!("{budget_path:?}: the path is not UTF-8"))?;
    let budgets = energy_budget::read(
        budget_name,
        project.is_some_and(|m| m.energy.budgets.is_some()),
    )?;
    let mut ok = true;
    for b in &budgets {
        if !programs.iter().any(|c| c.id == b.program) {
            return Err(format!(
                "{}:{}: no program `{}` in {}",
                budget_name,
                b.line,
                b.program,
                out.display(),
            ));
        }
    }
    for c in &programs {
        let mut bs = budgets.clone();
        bs.extend(source_budget::read(&c.id, c));
        for n in check(c, &bs)? {
            eprintln!("{}", n.human());
            ok = false;
        }
    }
    let text = energy_lock::render(&lock(&programs), &under_contract(&programs));
    if check_only {
        if std::fs::read_to_string(out).ok().as_deref() != Some(text.as_str()) {
            eprintln!("recant-energy-lock: {} is stale", out.display());
            ok = false;
        }
    } else {
        std::fs::write(out, text).map_err(|e| format!("{}: {e}", out.display()))?;
    }
    Ok(ok)
}

fn git(args: &[&str]) -> Result<(bool, String), String> {
    let o = Command::new("git")
        .args(args)
        .output()
        .map_err(|e| format!("git: {e}"))?;
    Ok((
        o.status.success(),
        String::from_utf8_lossy(&o.stdout).into_owned(),
    ))
}

fn ratchet(base: Option<&str>, body: Option<&str>, lock_path: &Path) -> Result<bool, String> {
    // the names are literal so the fleet check sees each read (#408)
    let set = |v: Result<String, std::env::VarError>| v.ok().filter(|v| !v.is_empty());
    let base = base
        .map(String::from)
        .or_else(|| set(std::env::var("PLAYBOOK_BASE")));
    let base = base.ok_or("no base: give --base REF (the playbook sets PLAYBOOK_BASE)")?;
    let (ok, start) = git(&["merge-base", "HEAD", &base])?;
    let start = if ok { start.trim().to_string() } else { base };
    // a base that cannot be read fails: only a commit with no lock has
    // nothing locked
    let (commit, _) = git(&[
        "rev-parse",
        "--verify",
        "--quiet",
        &format!("{start}^{{commit}}"),
    ])?;
    if !commit {
        return Err(format!(
            "the base {start} is not a commit here (git fetch?)"
        ));
    }
    let git_path = if lock_path.is_absolute() {
        let (ok, toplevel) = git(&["rev-parse", "--show-toplevel"])?;
        let mut normalized = PathBuf::new();
        for part in lock_path.components() {
            if part == Component::ParentDir {
                normalized.pop();
            } else {
                normalized.push(part.as_os_str());
            }
        }
        let relative = normalized.strip_prefix(toplevel.trim()).ok().filter(|_| ok);
        relative
            .and_then(Path::to_str)
            .ok_or_else(|| format!("{} must be inside the Git repository", lock_path.display()))?
            .replace('\\', "/")
    } else {
        lock_path.to_string_lossy().into_owned()
    };
    let (has, _) = git(&["cat-file", "-e", &format!("{start}:{git_path}")])?;
    if !has {
        println!("recant-energy-lock: the base {start} has no {git_path}: nothing is locked yet");
        return Ok(true);
    }
    let (found, old) = git(&["show", &format!("{start}:{git_path}")])?;
    if !found {
        return Err(format!("git show {start}:{git_path} failed"));
    }
    let old = energy_lock::parse(&old)?;
    let new = energy_lock::parse(
        &std::fs::read_to_string(lock_path).map_err(|e| format!("{}: {e}", lock_path.display()))?,
    )?;
    let up = raises(&old, &new);
    let file = body
        .map(String::from)
        .or_else(|| set(std::env::var("SHIP_QUEUE_BODYFILE")));
    let text = match file {
        Some(f) => std::fs::read_to_string(&f).map_err(|e| format!("{f}: {e}"))?,
        None if up.is_empty() => String::new(),
        None => {
            for r in &up {
                eprintln!("recant-energy-lock: {} {}: {}", r.program, r.proc, r.what);
            }
            return Err(format!(
                "{} raise(s) and no PR body (--pr-body FILE or SHIP_QUEUE_BODYFILE): a raise is declared there",
                up.len()
            ));
        }
    };
    let refusals = judge(&up, &text);
    for r in &refusals {
        eprintln!("recant-energy-lock: {r}");
    }
    if refusals.is_empty() {
        println!("recant-energy-lock: {} raise(s), each declared", up.len());
    }
    Ok(refusals.is_empty())
}

fn command(args: &[&str]) -> Result<bool, String> {
    let project = Manifest::discover(Path::new(".")).map_err(|e| e.to_string())?;
    let default_lock = project.as_ref().map(|m| {
        m.root()
            .join(m.energy.lock.as_deref().unwrap_or(Path::new(PATH)))
    });
    match args {
        ["ratchet", rest @ ..] => {
            let flag = |f: &str| {
                rest.iter()
                    .position(|x| *x == f)
                    .and_then(|i| rest.get(i + 1).copied())
            };
            let known = rest
                .chunks(2)
                .all(|p| matches!(p, ["--base" | "--pr-body", _]));
            match known {
                true => ratchet(
                    flag("--base"),
                    flag("--pr-body"),
                    default_lock.as_deref().unwrap_or(Path::new(PATH)),
                ),
                false => Err(USAGE.to_string()),
            }
        }
        [] | ["--check"] if project.is_some() => {
            let out = default_lock.as_deref().unwrap_or(Path::new(PATH));
            generate(out, !args.is_empty(), project.as_ref())
        }
        [out] if *out != "--check" => generate(Path::new(out), false, project.as_ref()),
        [out, "--check"] => generate(Path::new(out), true, project.as_ref()),
        _ => Err(USAGE.to_string()),
    }
}

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let a: Vec<&str> = args.iter().map(String::as_str).collect();
    match command(&a) {
        Ok(true) => ExitCode::SUCCESS,
        Ok(false) => ExitCode::FAILURE,
        Err(e) => {
            eprintln!("recant-energy-lock: {e}");
            ExitCode::FAILURE
        }
    }
}
