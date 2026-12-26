#![doc = "Agent-tooling readiness and `SKILL.md`/`llms.txt` sync checks for `recant doctor`."]

use super::{Check, Status};
use crate::{agent_docs, agent_docs_ref};
use std::path::{Path, PathBuf};

const REPO_SYNC_HINT: &str =
    "Run scripts/generate/all.sh to regenerate SKILL.md and llms.txt from live compiler tables.";
const PROJECT_DOCS_HINT: &str =
    "Run recant init --agent to scaffold AGENTS.md and SKILL.md for this project.";
const RPC_HINT: &str = "Use a current recant binary with `recant debug --rpc` and `recant fix`.";

fn is_checkout_root(dir: &Path) -> bool {
    dir.join("spec/lang/examples/scoped").is_dir() && dir.join("Cargo.toml").is_file()
}

fn find_checkout_root(start: Option<&Path>) -> Option<PathBuf> {
    let cwd = std::env::current_dir().ok();
    cwd.as_deref()
        .into_iter()
        .chain(start)
        .flat_map(Path::ancestors)
        .find(|p| is_checkout_root(p))
        .map(Path::to_path_buf)
}

fn make_check(
    name: &'static str,
    status: Status,
    path: Option<PathBuf>,
    version: Option<String>,
    hint: String,
) -> Check {
    Check {
        name,
        required: true,
        status,
        path,
        version,
        pin: None,
        hint,
    }
}

fn checkout_sync_check(root: &Path) -> Check {
    match agent_docs::check_sync(root) {
        Ok(summary) => make_check(
            "agent_docs",
            Status::Ok,
            Some(root.join("SKILL.md")),
            Some(format!(
                "in sync ({} cmds, {} codes, {} lints, {} stdlib)",
                summary.commands, summary.diagnostics, summary.lint_rules, summary.stdlib_modules,
            )),
            REPO_SYNC_HINT.into(),
        ),
        Err((true, reason)) => make_check(
            "agent_docs",
            Status::Missing,
            None,
            None,
            format!("{reason}. {REPO_SYNC_HINT}"),
        ),
        Err((false, reason)) => make_check(
            "agent_docs",
            Status::Mismatch,
            Some(root.join("SKILL.md")),
            None,
            format!("{reason}. {REPO_SYNC_HINT}"),
        ),
    }
}

fn project_docs_check(dir: &Path) -> Check {
    match agent_docs_ref::check_project_docs(dir) {
        Ok(version) => make_check(
            "agent_docs",
            Status::Ok,
            Some(dir.join("SKILL.md")),
            Some(version),
            PROJECT_DOCS_HINT.into(),
        ),
        Err((true, reason)) => make_check(
            "agent_docs",
            Status::Missing,
            None,
            None,
            format!("{reason}. {PROJECT_DOCS_HINT}"),
        ),
        Err((false, reason)) => make_check(
            "agent_docs",
            Status::Mismatch,
            Some(dir.join("SKILL.md")),
            None,
            format!("{reason}. {PROJECT_DOCS_HINT}"),
        ),
    }
}

pub(super) fn project_optional_check(dir: &Path) -> Option<Check> {
    if is_checkout_root(dir) {
        return Some(checkout_sync_check(dir));
    }
    if dir.join("AGENTS.md").exists() || dir.join("SKILL.md").exists() {
        return Some(project_docs_check(dir));
    }
    None
}

pub(super) fn checks(
    exe: Option<&Path>,
    bin: Option<&Path>,
    project: Option<&Path>,
    project_already_checked: bool,
) -> Vec<Check> {
    let mut out = Vec::new();
    if !project_already_checked {
        let docs_check = if let Some(dir) = project {
            if is_checkout_root(dir) {
                checkout_sync_check(dir)
            } else {
                project_docs_check(dir)
            }
        } else if let Ok(cwd) = std::env::current_dir()
            && is_checkout_root(&cwd)
        {
            checkout_sync_check(&cwd)
        } else if let Ok(cwd) = std::env::current_dir()
            && (cwd.join("AGENTS.md").exists() || cwd.join("SKILL.md").exists())
        {
            project_docs_check(&cwd)
        } else if let Some(root) = find_checkout_root(bin) {
            checkout_sync_check(&root)
        } else {
            make_check(
                "agent_docs",
                Status::Missing,
                None,
                None,
                format!("no SKILL.md or llms.txt found. {PROJECT_DOCS_HINT}"),
            )
        };
        out.push(docs_check);
    }
    out.push(make_check(
        "agent_rpc",
        Status::Ok,
        exe.map(Path::to_path_buf),
        Some("debug-rpc-v1, fix-v1".into()),
        RPC_HINT.into(),
    ));
    out
}
