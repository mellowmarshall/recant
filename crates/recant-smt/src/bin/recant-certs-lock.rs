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
//! - `recant-certs-lock LOCK --check` (no solver): LOCK parses, is in its
//!   order and form, is of this checker and solver pin, its rows keep the
//!   rules, and its tests are the recorded tests (`cert_lock::RECORDED`,
//!   #564); then its reproduction from the source (#571, PLAYBOOK §4):
//!   the two budgeted Tier 2 tests `tier2_audit_reproduces_certs_lock`
//!   and `tier2_lift_sim_tops_reproduces_certs_lock`, run through
//!   `runlog` under a hang guard ([`reproduce`]).
//! - `recant-certs-lock LOCK` (the umbrella's write form): with the pinned
//!   Z3, `write LOCK`; with no Z3 it writes nothing, says so in one line,
//!   and checks LOCK as `--check` does (its exit). scripts/generate/all.sh
//!   runs both forms.
//! - `recant-certs-lock ratchet [--base REF] [--pr-body FILE]`: the
//!   ratchet (recant_smt::cert_lock_ratchet) from the lock of the base
//!   (REF, default `$PLAYBOOK_BASE`, from where the branch left it) to
//!   the lock in the working tree, judged against the PR body (FILE,
//!   default `$SHIP_QUEUE_BODYFILE`). The playbook's `tools` steps run it
//!   (playbook.json).
//!
//! A refusal prints at most 10 lines (PLAYBOOK §1.1,
//! recant_smt::cert_lock_compare::refusal) and names its full log, a file
//! under `certs-lock/` beside this binary (`target/debug/certs-lock/`).
//! Each suite run of `write` and `verify` goes through `runlog` (#568,
//! PLAYBOOK §1.1) under the hang guard [`SUITE_TIMEOUT_SECS`]: its whole
//! output is in the host's runs directory, in the log `runlog` names;
//! with no `runlog` on PATH the tool refuses and writes nothing.

use recant_smt::cert_lock::{self, PATH, WRITE, parse, render};
use recant_smt::cert_lock_compare::{differences, refusal, write_log};
use recant_smt::cert_lock_ratchet::{SECTION, drops, judge};
use recant_smt::solver::Z3;
use recant_smt::{cert_lock_record, cert_lock_rules};
use std::path::{Path, PathBuf};
use std::process::{Command, ExitCode};

const USAGE: &str = "usage: recant-certs-lock write [LOCK] | verify [LOCK] | LOCK [--check] | ratchet [--base REF] [--pr-body FILE]";

/// The recorded suites: each `recant-smt` test binary and the arguments
/// that pick its solver tests (its Tier 2 reproduction left out). The
/// test support of each makes its tests' solver handles record when
/// `RECANT_CERT_LOCK` is set (`record:DIR` or `fresh:DIR`). To add a
/// suite is to add it here, its tests to `cert_lock::RECORDED`, and its
/// bodies to a Tier 2 reproduction.
const SUITES: &[(&str, &[&str])] = &[
    ("backend_audit", &["--ignored", "--skip", "tier2_"]),
    (
        "certs",
        &["--ignored", "lift_sim_tops::", "--skip", "tier2_"],
    ),
];

/// The hang guard of one suite run of `write` or `verify`, in seconds: a
/// cold `verify` asks every query anew, 2,526 s for both suites (#556),
/// so 7,200 s is far past it; its expiry is a refusal, never a lock.
const SUITE_TIMEOUT_SECS: u32 = 7200;

/// The hang guard of the reproduction that `--check` runs, in seconds.
const REPRODUCE_TIMEOUT_SECS: u32 = 600;

/// The directory of the tool's full logs: `certs-lock/` beside its binary
/// (`target/debug/certs-lock/`), kept after the run.
fn logs() -> PathBuf {
    std::env::current_exe()
        .ok()
        .and_then(|e| Some(e.parent()?.join("certs-lock")))
        .unwrap_or_else(|| PathBuf::from("target/certs-lock"))
}

/// Print the refusal of `rows` (at most 10 lines), their full log
/// `logs()/name`, and the repair `fix`.
fn refuse(name: &str, head: &str, rows: &[String], fix: &str) {
    let log = logs().join(name);
    if let Err(e) = write_log(&log, head, rows) {
        eprintln!("recant-certs-lock: {e}");
    }
    eprintln!("recant-certs-lock: {}", refusal(head, rows, &log, fix));
}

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
    out.extend(cert_lock_rules::listed(&lock));
    Ok(out)
}

/// Run the recorded suites with `RECANT_CERT_LOCK=mode:dir`, each through
/// `runlog` under [`SUITE_TIMEOUT_SECS`]; the rows' lock, or a refusal
/// when a suite fails, `runlog` is not found, or the rows break a rule.
fn record(mode: &str) -> Result<String, String> {
    let dir = std::env::temp_dir().join(format!("recant-certs-lock-{}", std::process::id()));
    std::fs::create_dir_all(&dir).map_err(|e| format!("{}: {e}", dir.display()))?;
    let run = || -> Result<String, String> {
        for (test, args) in SUITES {
            // a long suite runs through `runlog` (PLAYBOOK §1.1): its whole
            // output goes to the host's runs directory, and `runlog` prints
            // a summary of at most 15 lines with the log's path
            let name = format!("certs-lock-{mode}-{test}");
            println!(
                "recant-certs-lock: {mode} --test {test} through runlog --name {name} (hang guard {SUITE_TIMEOUT_SECS} s)"
            );
            let status = Command::new("runlog")
                .args(["--name", &name, "--", "timeout"])
                .arg(SUITE_TIMEOUT_SECS.to_string())
                .args([
                    "cargo",
                    "test",
                    "--locked",
                    "-p",
                    "recant-smt",
                    "--test",
                    test,
                    "--",
                ])
                .args(*args)
                .env("RECANT_CERT_LOCK", format!("{mode}:{}", dir.display()))
                .status()
                .map_err(|e| match e.kind() {
                    std::io::ErrorKind::NotFound => "runlog is not on PATH: the long solver suites run through it (PLAYBOOK §1.1); nothing is written".to_string(),
                    _ => format!("runlog: {e}"),
                })?;
            if !status.success() {
                let why = match status.code() {
                    Some(124) => format!("reached its hang guard of {SUITE_TIMEOUT_SECS} s"),
                    c => format!("fails (exit {c:?})"),
                };
                return Err(format!(
                    "the suite --test {test} {why}: nothing is written; its log is the one runlog --name {name} names above"
                ));
            }
        }
        let lock = cert_lock_record::merge(&dir)?;
        let mut bad = cert_lock_rules::check(&lock);
        bad.extend(cert_lock_rules::listed(&lock));
        if bad.is_empty() {
            return Ok(render(&lock));
        }
        let head = format!("{mode}: the recorded rows break a rule; nothing is written");
        refuse(
            &format!("{mode}-rules.log"),
            &head,
            &bad,
            "fix the rule's cause, then write again",
        );
        Err(format!("{} rule(s) broken", bad.len()))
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

fn verify(lock: &Path) -> Result<bool, String> {
    let kept = std::fs::read_to_string(lock).map_err(|e| format!("{}: {e}", lock.display()))?;
    let now = record("fresh")?;
    let diff = differences(&kept, &now);
    if diff.is_empty() {
        println!(
            "recant-certs-lock: every row of {} is the solver's again",
            lock.display()
        );
        return Ok(true);
    }
    let head = format!("{}: the solver's answers now differ", lock.display());
    refuse(
        "verify.log",
        &head,
        &diff,
        &format!("write the lock again with Z3: {WRITE}"),
    );
    Ok(false)
}

fn check(lock: &Path, only: bool) -> Result<bool, String> {
    if !only {
        match Z3::from_env() {
            Ok(_) => return write(lock),
            Err(why) => println!(
                "recant-certs-lock: {} is not written: no pinned Z3 ({why}); Tier 2 reproduces it with no solver (tier2_audit_reproduces_certs_lock, tier2_lift_sim_tops_reproduces_certs_lock); write it with Z3: {WRITE}",
                lock.display()
            ),
        }
    }
    let text = std::fs::read_to_string(lock).map_err(|e| format!("{}: {e}", lock.display()))?;
    let bad = problems(&text)?;
    if !bad.is_empty() {
        let head = format!("{}: the rules of the lock", lock.display());
        refuse(
            "check.log",
            &head,
            &bad,
            &format!("write the lock again with Z3: {WRITE}"),
        );
        return Ok(false);
    }
    // `--check` proves the rows current too (#571, PLAYBOOK §4)
    if only { reproduce(lock) } else { Ok(true) }
}

/// The reproduction of the lock's rows with no solver, as `--check` runs
/// it (#571, PLAYBOOK §4): the two budgeted Tier 2 tests that record the
/// rows again from a replay and compare them with the lock
/// (`tier2_audit_reproduces_certs_lock`,
/// `tier2_lift_sim_tops_reproduces_certs_lock`), through `runlog` under
/// the hang guard [`REPRODUCE_TIMEOUT_SECS`]. So the bodies run under
/// their `recant_meter` budgets here as in Tier 2 (PLAYBOOK §15). Those
/// tests read the repository's lock ([`PATH`]), so only that file is
/// reproduced.
fn reproduce(lock: &Path) -> Result<bool, String> {
    let real = |p: &Path| std::fs::canonicalize(p).map_err(|e| format!("{}: {e}", p.display()));
    if real(lock)? != real(Path::new(PATH))? {
        return Err(format!(
            "the reproduction reads {PATH}, so only {PATH} can be checked, not {}",
            lock.display()
        ));
    }
    println!(
        "recant-certs-lock: the reproduction of {PATH} with no solver: 2 budgeted Tier 2 tests through runlog --name certs-lock-reproduce (hang guard {REPRODUCE_TIMEOUT_SECS} s)"
    );
    let script = r#"
set -euo pipefail
bins=$(cargo test --locked --no-run -p recant-smt --test backend_audit --test certs --message-format=json | python3 -c '
import json, sys
found = {}
for line in sys.stdin:
    if not line.startswith("{"):
        continue
    m = json.loads(line)
    if m.get("reason") == "compiler-artifact" and (m.get("profile") or {}).get("test") and m.get("executable"):
        found[m["target"]["name"]] = m["executable"]
print(found["backend_audit"])
print(found["certs"])
')
b1=$(printf '%s\n' "$bins" | sed -n '1p')
b2=$(printf '%s\n' "$bins" | sed -n '2p')
(cd crates/recant-smt && CARGO_MANIFEST_DIR="$PWD" "$b1" --ignored tier2_audit_reproduces_certs_lock) & p1=$!
(cd crates/recant-smt && CARGO_MANIFEST_DIR="$PWD" "$b2" --ignored tier2_lift_sim_tops_reproduces_certs_lock) & p2=$!
s=0
wait "$p1" || s=1
wait "$p2" || s=1
exit "$s"
"#;
    let status = Command::new("runlog")
        .args(["--name", "certs-lock-reproduce", "--", "timeout"])
        .arg(REPRODUCE_TIMEOUT_SECS.to_string())
        .args(["bash", "-c", script])
        .env_remove("RECANT_CERT_LOCK")
        .status()
        .map_err(|e| match e.kind() {
            std::io::ErrorKind::NotFound => {
                "runlog is not on PATH: the reproduction runs through it (PLAYBOOK §1.1)"
                    .to_string()
            }
            _ => format!("runlog: {e}"),
        })?;
    if !status.success() {
        eprintln!(
            "recant-certs-lock: {PATH} is not reproduced (exit {:?}): its rows are not what the recorded bodies record now, or a body fails on its answers; the log is the one runlog names above; write the lock again with Z3: {WRITE}",
            status.code()
        );
    }
    Ok(status.success())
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
            let rows: Vec<String> = down
                .iter()
                .map(|d| format!("{:?}: {}", d.group, d.what))
                .collect();
            let fix = format!(
                "give the PR body (--pr-body FILE or SHIP_QUEUE_BODYFILE), each drop declared under {SECTION}"
            );
            refuse(
                "ratchet.log",
                "proved rows that drop, and no PR body",
                &rows,
                &fix,
            );
            return Ok(false);
        }
    };
    let refusals = judge(&down, &text);
    if !refusals.is_empty() {
        let fix = format!(
            "declare each drop under {SECTION} in the PR body (crates/recant-smt/README.md, The certificates lock)"
        );
        refuse("ratchet.log", "the certificate ratchet", &refusals, &fix);
    } else {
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
