#![doc = "Git and URL fetching, staging, and atomic cache promotion for remote dependencies."]

use crate::pkg::{cache_path, tree_sha256, verify_cached};
use crate::pkg_dep::{GitRef, RemoteDependency, percent_decode};
use crate::pkg_lock::{LockedDependency, LockedKind, is_commit_oid};
use crate::pkg_sha256::hex;
use std::fs;
use std::io;
use std::path::{Component, Path, PathBuf};
use std::process::Command;
use std::sync::atomic::{AtomicU64, Ordering};

static STAGE_SEQ: AtomicU64 = AtomicU64::new(0);

const GIT_COMMON_ARGS: [&str; 8] = [
    "-c",
    "core.autocrlf=false",
    "-c",
    "submodule.recurse=false",
    "-c",
    "protocol.ext.allow=never",
    "-c",
    "core.symlinks=false",
];

pub(crate) fn fetch_and_cache(
    name: &str,
    spec: &RemoteDependency,
    pinned_commit: Option<&str>,
    expected_sha256: Option<&str>,
    cache_dir: &Path,
) -> Result<(LockedDependency, PathBuf), String> {
    match spec {
        RemoteDependency::Git { url, reference } => fetch_git(
            name,
            url,
            reference,
            pinned_commit,
            expected_sha256,
            cache_dir,
        ),
        RemoteDependency::Url {
            url,
            sha256,
            filename,
        } => {
            if let Some(exp) = expected_sha256
                && exp != sha256
            {
                return Err(format!(
                    "integrity check failed for dependency {name:?}: lock sha256 {exp} disagrees with manifest sha256 {sha256}"
                ));
            }
            fetch_url(name, url, sha256, filename, cache_dir)
        }
    }
}

fn fetch_git(
    name: &str,
    url: &str,
    reference: &GitRef,
    pinned_commit: Option<&str>,
    expected_sha256: Option<&str>,
    cache_dir: &Path,
) -> Result<(LockedDependency, PathBuf), String> {
    let stage = StageDir::new(cache_dir)?;
    let repo_dir = stage.path.join("repo");
    let tree_dir = stage.path.join("tree");
    let file_allow = if url.starts_with("file://") {
        "always"
    } else {
        "never"
    };
    let file_allow_arg = format!("protocol.file.allow={file_allow}");
    let repo_str = repo_dir
        .to_str()
        .ok_or_else(|| "non-UTF-8 staging path".to_string())?;
    let mut clone_args = GIT_COMMON_ARGS.to_vec();
    clone_args.extend_from_slice(&[
        "-c",
        &file_allow_arg,
        "clone",
        "--no-hardlinks",
        "--no-checkout",
        "--template=",
        "--",
        url,
        repo_str,
    ]);
    run_git(None, &clone_args, name)?;
    let checkout_target = if let Some(oid) = pinned_commit {
        oid.to_owned()
    } else {
        match reference {
            GitRef::Head => "HEAD".into(),
            GitRef::Rev(r) => r.clone(),
            GitRef::Tag(t) => format!("refs/tags/{t}"),
            GitRef::Branch(b) => format!("refs/remotes/origin/{b}"),
        }
    };
    let mut checkout_args = GIT_COMMON_ARGS.to_vec();
    checkout_args.extend_from_slice(&[
        "-c",
        "core.hooksPath=",
        "checkout",
        "--detach",
        &checkout_target,
    ]);
    run_git(Some(&repo_dir), &checkout_args, name)?;
    let mut rev_args = GIT_COMMON_ARGS.to_vec();
    rev_args.extend_from_slice(&["-c", "core.hooksPath=", "rev-parse", "--verify", "HEAD"]);
    let commit = run_git(Some(&repo_dir), &rev_args, name)?
        .trim()
        .to_ascii_lowercase();
    if !is_commit_oid(&commit) {
        return Err(format!(
            "git dependency {name:?} resolved unexpected commit OID {commit:?}"
        ));
    }
    if let Some(oid) = pinned_commit
        && commit != oid
    {
        return Err(format!(
            "integrity check failed for dependency {name:?}: expected commit {oid}, got {commit}"
        ));
    }
    fs::create_dir_all(&tree_dir).map_err(|e| format!("{}: {e}", tree_dir.display()))?;
    let mut prefix = tree_dir
        .to_str()
        .ok_or_else(|| "non-UTF-8 tree staging path".to_string())?
        .to_owned();
    if !prefix.ends_with('/') {
        prefix.push('/');
    }
    let prefix_arg = format!("--prefix={prefix}");
    let mut export_args = GIT_COMMON_ARGS.to_vec();
    export_args.extend_from_slice(&[
        "-c",
        "core.hooksPath=",
        "checkout-index",
        "-a",
        "-f",
        &prefix_arg,
    ]);
    run_git(Some(&repo_dir), &export_args, name)?;
    let sha256 = tree_sha256(&tree_dir)?;
    if let Some(exp) = expected_sha256
        && sha256 != exp
    {
        return Err(format!(
            "integrity check failed for dependency {name:?}: expected sha256 {exp}, got {sha256}"
        ));
    }
    let locked = LockedDependency {
        name: name.to_owned(),
        source: url.to_owned(),
        sha256,
        kind: LockedKind::Git {
            selector: reference.selector(),
            commit,
        },
    };
    let dest = promote_dir(&tree_dir, cache_dir, &locked)?;
    Ok((locked, dest))
}

fn fetch_url(
    name: &str,
    url: &str,
    expected_sha256: &str,
    filename: &str,
    cache_dir: &Path,
) -> Result<(LockedDependency, PathBuf), String> {
    let stage = StageDir::new(cache_dir)?;
    let bytes = if let Some(rest) = url.strip_prefix("file://") {
        let local = decode_file_url(rest, url)?;
        let meta = fs::symlink_metadata(&local)
            .map_err(|e| format!("cannot read url dependency {name:?} ({url}): {e}"))?;
        if !meta.is_file() {
            return Err(format!(
                "url dependency {name:?} ({url}) must point to a regular file"
            ));
        }
        fs::read(&local).map_err(|e| format!("cannot read url dependency {name:?} ({url}): {e}"))?
    } else {
        let dl = stage.path.join("download");
        let output = Command::new("curl")
            .args([
                "-q",
                "--fail",
                "--silent",
                "--show-error",
                "--location",
                "--proto",
                "=http,https",
                "--proto-redir",
                "=http,https",
                "--globoff",
                "--max-redirs",
                "5",
                "--connect-timeout",
                "30",
                "--max-time",
                "120",
                "--output",
            ])
            .arg(&dl)
            .arg("--")
            .arg(url)
            .output()
            .map_err(|e| format!("failed to run curl for dependency {name:?}: {e}"))?;
        if !output.status.success() {
            let stderr = String::from_utf8_lossy(&output.stderr);
            return Err(format!(
                "failed to fetch url dependency {name:?} ({url}): {}",
                stderr.trim()
            ));
        }
        fs::read(&dl).map_err(|e| format!("{}: {e}", dl.display()))?
    };
    let actual = hex(&bytes);
    if actual != expected_sha256 {
        return Err(format!(
            "integrity check failed for dependency {name:?}: expected sha256 {expected_sha256}, got {actual}"
        ));
    }
    let tree_dir = stage.path.join("entry");
    fs::create_dir_all(&tree_dir).map_err(|e| format!("{}: {e}", tree_dir.display()))?;
    let file_path = tree_dir.join(filename);
    fs::write(&file_path, &bytes).map_err(|e| format!("{}: {e}", file_path.display()))?;
    let locked = LockedDependency {
        name: name.to_owned(),
        source: url.to_owned(),
        sha256: actual,
        kind: LockedKind::Url {
            filename: filename.to_owned(),
        },
    };
    let dest = promote_dir(&tree_dir, cache_dir, &locked)?;
    Ok((locked, dest))
}

fn promote_dir(
    staged: &Path,
    cache_dir: &Path,
    locked: &LockedDependency,
) -> Result<PathBuf, String> {
    let dest = cache_path(cache_dir, locked);
    if let Some(parent) = dest.parent() {
        fs::create_dir_all(parent).map_err(|e| format!("{}: {e}", parent.display()))?;
    }
    if dest.exists() {
        return verify_cached(cache_dir, locked);
    }
    match fs::rename(staged, &dest) {
        Ok(()) => verify_cached(cache_dir, locked),
        Err(_) if dest.exists() => verify_cached(cache_dir, locked),
        Err(e) => Err(format!(
            "cannot materialize cache entry {}: {e}",
            dest.display()
        )),
    }
}

fn decode_file_url(rest: &str, full: &str) -> Result<PathBuf, String> {
    let path_part = rest.strip_prefix("localhost").unwrap_or(rest);
    if !path_part.starts_with('/') {
        return Err(format!("file URL {full:?} must use an absolute path"));
    }
    let decoded = percent_decode(path_part)?;
    let path = PathBuf::from(&decoded);
    if path.components().any(|c| matches!(c, Component::ParentDir)) {
        return Err(format!("file URL {full:?} must not contain '..'"));
    }
    Ok(path)
}

fn run_git(cwd: Option<&Path>, args: &[&str], dep_name: &str) -> Result<String, String> {
    let mut cmd = Command::new("git");
    cmd.env("GIT_TERMINAL_PROMPT", "0")
        .env("GIT_CONFIG_NOSYSTEM", "1");
    if let Some(dir) = cwd {
        cmd.current_dir(dir);
    }
    cmd.args(args);
    let output = cmd
        .output()
        .map_err(|e| format!("failed to run git for dependency {dep_name:?}: {e}"))?;
    if !output.status.success() {
        let stderr = String::from_utf8_lossy(&output.stderr);
        return Err(format!(
            "git failed for dependency {dep_name:?}: {}",
            stderr.trim()
        ));
    }
    String::from_utf8(output.stdout)
        .map_err(|_| format!("git produced non-UTF-8 output for dependency {dep_name:?}"))
}

struct StageDir {
    path: PathBuf,
}

impl StageDir {
    fn new(cache_dir: &Path) -> Result<Self, String> {
        fs::create_dir_all(cache_dir).map_err(|e| format!("{}: {e}", cache_dir.display()))?;
        let seq = STAGE_SEQ.fetch_add(1, Ordering::Relaxed);
        let path = cache_dir.join(format!(".stage-{}-{seq}", std::process::id()));
        fs::create_dir_all(&path).map_err(|e| format!("{}: {e}", path.display()))?;
        Ok(Self { path })
    }
}

impl Drop for StageDir {
    fn drop(&mut self) {
        let _ = remove_dir_force(&self.path);
    }
}

fn remove_dir_force(path: &Path) -> io::Result<()> {
    let meta = match fs::symlink_metadata(path) {
        Ok(m) => m,
        Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(()),
        Err(e) => return Err(e),
    };
    #[cfg(unix)]
    if !meta.file_type().is_symlink() {
        use std::os::unix::fs::PermissionsExt;
        let mode = if meta.is_dir() { 0o700 } else { 0o600 };
        let _ = fs::set_permissions(path, fs::Permissions::from_mode(mode));
    }
    if meta.is_dir() && !meta.file_type().is_symlink() {
        for entry in fs::read_dir(path)? {
            let _ = remove_dir_force(&entry?.path());
        }
        fs::remove_dir(path)
    } else {
        fs::remove_file(path)
    }
}
