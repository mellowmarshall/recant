//! `recant-certs-lock` (#556), run from the repository root: the tool of
//! the certificates lock, `certs.lock` (recant_smt::cert_lock; crate
//! README, The certificates lock).
//!
//! - `recant-certs-lock write [LOCK]` (needs Z3): the record run. It runs
//!   the recorded suites ([`SUITES`]) with a recording solver, through
//!   the certificate cache (a miss asks the solver), and writes LOCK from
//!   their rows. It refuses to write when a suite test fails, when the
//!   rows break a rule (recant_smt::cert_lock_rules: the audit's
//!   `lift-struct`/`lift-sim` rule among them), or when a query's answer
//!   is an error (its test fails).
//! - `recant-certs-lock verify [LOCK]` (needs Z3): the record run again,
//!   every query asked of the solver anew with no cache; fails unless the
//!   rows are LOCK's, byte for byte. The one check of the recorded
//!   outputs themselves.
//! - `recant-certs-lock LOCK --check` (no solver): LOCK parses, is in
//!   its order and form, is of this checker and solver pin, and its rows
//!   keep the rules; then the reproduction (#562): the recorded suites
//!   run with a replay of LOCK that records
//!   (`solver::Z3::replay_recording`), and the lock written from that run
//!   must be LOCK, byte for byte. Every part of a row is made again from
//!   the source but the solver's outputs, which are LOCK's: a stale row, a
//!   missing row, a changed key, status, lemma, part or order fails it.
//! - `recant-certs-lock LOCK` (the umbrella's write form): with the pinned
//!   Z3, `write LOCK`; with no Z3 it writes nothing, says so, and runs the
//!   reproduction, which proves LOCK with no solver: its exit is the
//!   reproduction's (0 when LOCK is reproduced). scripts/generate/all.sh
//!   runs both forms.
//! - `recant-certs-lock ratchet [--base REF] [--pr-body FILE]`: the
//!   ratchet (recant_smt::cert_lock_ratchet) from the lock of the base
//!   (REF, default `$PLAYBOOK_BASE`, from where the branch left it) to
//!   the lock in the working tree, judged against the PR body (FILE,
//!   default `$SHIP_QUEUE_BODYFILE`). The playbook's `tools` steps run it
//!   (playbook.json).

use recant_smt::cert_lock::{self, PATH, WRITE, parse, render};
use recant_smt::cert_lock_ratchet::{SECTION, drops, judge};
use recant_smt::solver::Z3;
use recant_smt::{cert_lock_record, cert_lock_rules};
use std::path::{Path, PathBuf};
use std::process::{Command, ExitCode};

const USAGE: &str = "usage: recant-certs-lock write [LOCK] | verify [LOCK] | LOCK [--check] | ratchet [--base REF] [--pr-body FILE]";

/// The recorded suites: each `recant-smt` test binary and the arguments
/// that pick its solver tests (their Tier 2 replays left out). The test
/// support of each makes its tests' solver handles record when
/// `RECANT_CERT_LOCK` is set (`record:DIR` or `fresh:DIR`). To add a
/// suite is to add it here and give its tests a replay in Tier 2.
const SUITES: &[(&str, &[&str])] = &[
    ("backend_audit", &["--ignored", "--skip", "tier2_"]),
    (
        "certs",
        &["--ignored", "lift_sim_tops::", "--skip", "tier2_"],
    ),
];

/// The problems of the lock `text`, with no solver (module doc, `--check`).
fn problems(text: &str) -> Result<Vec<String>, String> {
    let lock = parse(text)?;
    let mut out = Vec::new();
    if text.lines().next() != Some(cert_lock::MARKER) {
        out.push(format!(
            "{PATH}: the first line is not the GENERATED marker"
        ));
    }
    if lock.solver != cert_lock::solver_line() {
        out.push(format!(
            "{PATH} is of `{}`, not `{}`: stale",
            lock.solver,
            cert_lock::solver_line()
        ));
    }
    if render(&lock) != text {
        out.push(format!("{PATH} is not in its order and form (sorted rows, one per line, as the tool writes them)"));
    }
    out.extend(cert_lock_rules::check(&lock));
    Ok(out)
}

/// Run the recorded suites with `RECANT_CERT_LOCK=mode:dir`; the rows'
/// lock, or an error when a suite fails.
fn record(mode: &str) -> Result<String, String> {
    let dir = std::env::temp_dir().join(format!("recant-certs-lock-{}", std::process::id()));
    std::fs::create_dir_all(&dir).map_err(|e| format!("{}: {e}", dir.display()))?;
    let run = || -> Result<String, String> {
        for (test, args) in SUITES {
            println!(
                "recant-certs-lock: recording --test {test} {}",
                args.join(" ")
            );
            let ok = Command::new("cargo")
                .args(["test", "--locked", "-p", "recant-smt", "--test", test, "--"])
                .args(*args)
                .env("RECANT_CERT_LOCK", format!("{mode}:{}", dir.display()))
                .status()
                .map_err(|e| format!("cargo: {e}"))?
                .success();
            if !ok {
                return Err(format!(
                    "the suite --test {test} fails (RECANT_CERT_LOCK={mode}): nothing is written"
                ));
            }
        }
        let lock = cert_lock_record::merge(&dir)?;
        let bad = cert_lock_rules::check(&lock);
        for b in &bad {
            eprintln!("recant-certs-lock: {b}");
        }
        match bad.is_empty() {
            true => Ok(render(&lock)),
            false => Err(format!("{} rule(s) broken: nothing is written", bad.len())),
        }
    };
    let out = run();
    std::fs::remove_dir_all(&dir).ok();
    out
}

fn write(out: &Path) -> Result<bool, String> {
    let text = record("record")?;
    std::fs::write(out, &text).map_err(|e| format!("{}: {e}", out.display()))?;
    let lock = parse(&text)?;
    println!(
        "recant-certs-lock: wrote {} ({} query rows, {} certificate rows, {} bytes)",
        out.display(),
        lock.queries.len(),
        lock.certs.len(),
        text.len()
    );
    Ok(true)
}

/// Print how `kept` differs from `now`; true when they are the same.
fn same(kept: &str, now: &str) -> bool {
    let diff = cert_lock_record::differences(kept, now);
    for d in &diff {
        eprintln!("recant-certs-lock: {d}");
    }
    diff.is_empty()
}

fn verify(lock: &Path) -> Result<bool, String> {
    let kept = std::fs::read_to_string(lock).map_err(|e| format!("{}: {e}", lock.display()))?;
    let now = record("fresh")?;
    if same(&kept, &now) {
        println!(
            "recant-certs-lock: every row of {} is the solver's again",
            lock.display()
        );
        return Ok(true);
    }
    Ok(false)
}

/// The reproduction with no solver (module doc): the recorded suites run
/// against the committed lock, which must be the lock they write again.
/// The suites read the lock at its path in the repository (`PATH`), so
/// `lock` is that file.
fn reproduce(lock: &Path) -> Result<bool, String> {
    let real = |p: &Path| std::fs::canonicalize(p).map_err(|e| format!("{}: {e}", p.display()));
    if real(lock)? != real(Path::new(PATH))? {
        return Err(format!(
            "the suites replay {PATH}, so only {PATH} can be reproduced, not {}",
            lock.display()
        ));
    }
    let kept = std::fs::read_to_string(lock).map_err(|e| format!("{}: {e}", lock.display()))?;
    let now = record("replay").map_err(|e| {
        format!(
            "{e}; {} is not reproduced: a query with no row, or a test that fails on the recorded answers; write it again with Z3: {WRITE}",
            lock.display()
        )
    })?;
    if same(&kept, &now) {
        println!(
            "recant-certs-lock: {} is reproduced with no solver: the suites record its every row again, byte for byte (its outputs are its own; only `verify` asks Z3)",
            lock.display()
        );
        return Ok(true);
    }
    eprintln!(
        "recant-certs-lock: {} is not what the suites record now: write it again with Z3: {WRITE}",
        lock.display()
    );
    Ok(false)
}

fn check(lock: &Path, only: bool) -> Result<bool, String> {
    if !only {
        return match Z3::from_env() {
            Ok(_) => write(lock),
            Err(why) => {
                println!(
                    "recant-certs-lock: {} is not written here: it needs the pinned Z3 ({why}; {WRITE}); the reproduction with no solver proves the committed file:",
                    lock.display()
                );
                reproduce(lock)
            }
        };
    }
    let text = std::fs::read_to_string(lock).map_err(|e| format!("{}: {e}", lock.display()))?;
    let bad = problems(&text)?;
    for b in &bad {
        eprintln!("recant-certs-lock: {b}");
    }
    // the reproduction runs even when a rule is broken, so both are told
    let same = reproduce(lock)?;
    Ok(bad.is_empty() && same)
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
        println!("recant-certs-lock: the base {start} has no {PATH}: nothing is locked yet");
        return Ok(true);
    }
    let (found, old) = git(&["show", &format!("{start}:{PATH}")])?;
    if !found {
        return Err(format!("git show {start}:{PATH} failed"));
    }
    let old = parse(&old)?;
    let new = parse(&std::fs::read_to_string(PATH).map_err(|e| format!("{PATH}: {e}"))?)?;
    let down = drops(&old, &new);
    let file = body
        .map(String::from)
        .or_else(|| set(std::env::var("SHIP_QUEUE_BODYFILE")));
    let text = match file {
        Some(f) => std::fs::read_to_string(&f).map_err(|e| format!("{f}: {e}"))?,
        None if down.is_empty() => String::new(),
        None => {
            for d in &down {
                eprintln!("recant-certs-lock: {:?}: {}", d.group, d.what);
            }
            return Err(format!(
                "{} drop(s) and no PR body (--pr-body FILE or SHIP_QUEUE_BODYFILE): a drop is declared under {SECTION}",
                down.len()
            ));
        }
    };
    let refusals = judge(&down, &text);
    for r in &refusals {
        eprintln!("recant-certs-lock: {r}");
    }
    if refusals.is_empty() {
        println!("recant-certs-lock: {} drop(s), each declared", down.len());
    }
    Ok(refusals.is_empty())
}

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let a: Vec<&str> = args.iter().map(String::as_str).collect();
    let lock = |p: Option<&&str>| PathBuf::from(p.copied().unwrap_or(PATH));
    let r = match a.as_slice() {
        ["write", rest @ ..] if rest.len() <= 1 => write(&lock(rest.first())),
        ["verify", rest @ ..] if rest.len() <= 1 => verify(&lock(rest.first())),
        ["ratchet", rest @ ..] => {
            let flag = |f: &str| {
                rest.iter()
                    .position(|x| *x == f)
                    .and_then(|i| rest.get(i + 1).copied())
            };
            match rest
                .chunks(2)
                .all(|p| matches!(p, ["--base" | "--pr-body", _]))
            {
                true => ratchet(flag("--base"), flag("--pr-body")),
                false => Err(USAGE.to_string()),
            }
        }
        [out] => check(Path::new(out), false),
        [out, "--check"] => check(Path::new(out), true),
        _ => Err(USAGE.to_string()),
    };
    match r {
        Ok(true) => ExitCode::SUCCESS,
        Ok(false) => ExitCode::FAILURE,
        Err(e) => {
            eprintln!("recant-certs-lock: {e}");
            ExitCode::FAILURE
        }
    }
}
