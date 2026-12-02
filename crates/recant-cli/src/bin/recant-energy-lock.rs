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
use recant_cli::energy_programs::{all, lock, under_contract};
use recant_cli::source_budget;
use std::path::Path;
use std::process::{Command, ExitCode};

const USAGE: &str = "usage: recant-energy-lock LOCK [--check] | recant-energy-lock ratchet [--base REF] [--pr-body FILE]";

fn generate(out: &str, check_only: bool) -> Result<bool, String> {
    let root = Path::new(".");
    let programs = all(root)?;
    let budgets = energy_budget::read(energy_budget::PATH, false)?;
    let mut ok = true;
    for b in &budgets {
        if !programs.iter().any(|c| c.id == b.program) {
            return Err(format!(
                "{}:{}: no program `{}` in {PATH}",
                energy_budget::PATH,
                b.line,
                b.program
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
            eprintln!("recant-energy-lock: {out} is stale");
            ok = false;
        }
    } else {
        std::fs::write(out, text).map_err(|e| format!("{out}: {e}"))?;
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

fn ratchet(base: Option<&str>, body: Option<&str>) -> Result<bool, String> {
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
    let (has, _) = git(&["cat-file", "-e", &format!("{start}:{PATH}")])?;
    if !has {
        println!("recant-energy-lock: the base {start} has no {PATH}: nothing is locked yet");
        return Ok(true);
    }
    let (found, old) = git(&["show", &format!("{start}:{PATH}")])?;
    if !found {
        return Err(format!("git show {start}:{PATH} failed"));
    }
    let old = energy_lock::parse(&old)?;
    let new =
        energy_lock::parse(&std::fs::read_to_string(PATH).map_err(|e| format!("{PATH}: {e}"))?)?;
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

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let a: Vec<&str> = args.iter().map(String::as_str).collect();
    let r = match a.as_slice() {
        [out] if *out != "ratchet" => generate(out, false),
        [out, "--check"] => generate(out, true),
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
                true => ratchet(flag("--base"), flag("--pr-body")),
                false => Err(USAGE.to_string()),
            }
        }
        _ => Err(USAGE.to_string()),
    };
    match r {
        Ok(true) => ExitCode::SUCCESS,
        Ok(false) => ExitCode::FAILURE,
        Err(e) => {
            eprintln!("recant-energy-lock: {e}");
            ExitCode::FAILURE
        }
    }
}
