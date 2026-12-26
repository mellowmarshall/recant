#![doc = "End-to-end CLI tests for remote git/URL dependencies, deterministic `recant.lock`, offline reuse, doctor checks, and tamper refusal."]

use crate::support::{Ran, Temp, recant_in};
use recant_cli::exit::Exit;
use recant_syntax::pkg::{LockMode, default_cache_dir, file_sha256, resolve_all};
use recant_syntax::pkg_lock::LOCK_FILE;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;

struct Workspace(Temp);

impl Workspace {
    fn new(tag: &str) -> Self {
        let dir = Temp::new(tag);
        fs::create_dir_all(dir.path()).unwrap();
        Self(dir)
    }

    fn path(&self) -> &Path {
        self.0.path()
    }

    fn write(&self, rel: &str, text: &str) -> PathBuf {
        let p = self.path().join(rel);
        if let Some(parent) = p.parent() {
            fs::create_dir_all(parent).unwrap();
        }
        fs::write(&p, text).unwrap();
        p
    }

    fn recant(&self, args: &[&str]) -> Ran {
        recant_in(self.path(), args)
    }
}

impl Drop for Workspace {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(self.path());
    }
}

fn run_git(dir: &Path, args: &[&str]) {
    let out = Command::new("git")
        .current_dir(dir)
        .env("GIT_TERMINAL_PROMPT", "0")
        .env("GIT_AUTHOR_NAME", "Recant CLI Test")
        .env("GIT_AUTHOR_EMAIL", "test@recant.invalid")
        .env("GIT_COMMITTER_NAME", "Recant CLI Test")
        .env("GIT_COMMITTER_EMAIL", "test@recant.invalid")
        .env("GIT_AUTHOR_DATE", "1700000000 +0000")
        .env("GIT_COMMITTER_DATE", "1700000000 +0000")
        .args(args)
        .output()
        .expect("git runs");
    assert!(
        out.status.success(),
        "git {args:?}: {}\n{}",
        String::from_utf8_lossy(&out.stdout),
        String::from_utf8_lossy(&out.stderr)
    );
}

fn file_url(path: &Path) -> String {
    let abs = fs::canonicalize(path).unwrap_or_else(|_| path.to_path_buf());
    format!("file://{}", abs.display())
}

#[test]
fn cli_resolves_locks_runs_offline_and_refuses_tampered_remote_dependencies() {
    let upstream = Workspace::new("cli-pkg-upstream");
    let bare = upstream.path().join("arith.git");
    let work = upstream.path().join("arith-work");
    fs::create_dir_all(&bare).unwrap();
    fs::create_dir_all(&work).unwrap();
    run_git(&bare, &["init", "--bare", "--initial-branch=main"]);
    run_git(&work, &["init", "--initial-branch=main"]);
    run_git(&work, &["remote", "add", "origin", bare.to_str().unwrap()]);
    fs::create_dir_all(work.join("src")).unwrap();
    fs::write(
        work.join("src/ops.rc"),
        "edition \"2027\"\nconst STEP: u32 = 11\nfn add_step(v: &mut u32) { v += STEP }\n",
    )
    .unwrap();
    run_git(&work, &["add", "."]);
    run_git(&work, &["commit", "-m", "v1"]);
    run_git(&work, &["tag", "v1"]);
    run_git(&work, &["push", "origin", "main", "--tags"]);

    let url_mod = upstream.write("bias.rc", "edition \"2027\"\nconst BIAS: u32 = 31\n");
    let url_sha = file_sha256(&url_mod).unwrap();

    let proj = Workspace::new("cli-pkg-project");
    proj.write(
        "recant.toml",
        &format!(
            "[package]\nname = \"demo\"\nversion = \"0.1.0\"\nedition = \"2027\"\n\
             [dependencies]\n\
             arith = {{ git = \"{}\", tag = \"v1\" }}\n\
             bias = {{ url = \"{}\", sha256 = \"{url_sha}\" }}\n",
            file_url(&bare),
            file_url(&url_mod),
        ),
    );
    proj.write(
        "src/main.rc",
        "edition \"2027\"\n\
         import \"arith/ops.rc\" as arith\n\
         import \"bias/bias.rc\" as bias\n\
         x: u32\n\
         fn main() {\n\
           cant arith::add_step(&mut x)\n\
           x += bias::BIAS\n\
         }\n",
    );

    let check = proj.recant(&["check", "src/main.rc"]);
    assert_eq!(check.code, Exit::Ok, "{check:?}");
    let lock_path = proj.path().join(LOCK_FILE);
    assert!(lock_path.is_file(), "recant.lock must exist after check");

    let fwd = proj.recant(&["run", "src/main.rc", "--store", "10"]);
    assert_eq!(
        (fwd.code, fwd.out.as_str()),
        (Exit::Ok, "[52]\n"),
        "{fwd:?}"
    );
    let bwd = proj.recant(&["run", "src/main.rc", "--backward", "--store", "52"]);
    assert_eq!(
        (bwd.code, bwd.out.as_str()),
        (Exit::Ok, "[10]\n"),
        "{bwd:?}"
    );

    let bg_c = proj.recant(&[
        "bindgen",
        "src/main.rc",
        "--lang",
        "c",
        "--target",
        "aarch64",
        "--name",
        "demo",
    ]);
    assert_eq!(bg_c.code, Exit::Ok, "{bg_c:?}");
    assert!(bg_c.out.contains("demo_ABI_TARGET_ID = 1"), "{bg_c:?}");

    let doc_ok = proj.recant(&["doctor", "--project", ".", "--json"]);
    assert!(
        doc_ok
            .out
            .contains("\"name\":\"dependencies\",\"required\":true,\"status\":\"ok\"")
            && doc_ok.out.contains("\"version\":\"2 dependencies\""),
        "{doc_ok:?}"
    );

    fs::remove_dir_all(&bare).unwrap();
    fs::remove_dir_all(&work).unwrap();
    fs::remove_file(&url_mod).unwrap();

    let off_check = proj.recant(&["check", "src/main.rc"]);
    assert_eq!(off_check.code, Exit::Ok, "offline check: {off_check:?}");
    let off_run = proj.recant(&["run", "src/main.rc", "--store", "5"]);
    assert_eq!(
        (off_run.code, off_run.out.as_str()),
        (Exit::Ok, "[47]\n"),
        "offline run: {off_run:?}"
    );
    let off_bg = proj.recant(&[
        "bindgen",
        "src/main.rc",
        "--lang",
        "rust",
        "--target",
        "aarch64",
        "--name",
        "demo",
    ]);
    assert_eq!(off_bg.code, Exit::Ok, "offline bindgen: {off_bg:?}");
    assert!(off_bg.out.contains("ABI_TARGET: &str = \"aarch64\""));
    let off_doc = proj.recant(&["doctor", "--project", ".", "--json"]);
    assert!(
        off_doc
            .out
            .contains("\"name\":\"dependencies\",\"required\":true,\"status\":\"ok\"")
            && off_doc.out.contains("\"version\":\"2 dependencies\""),
        "offline doctor: {off_doc:?}"
    );

    let manifest = recant_syntax::manifest::Manifest::discover(proj.path())
        .unwrap()
        .unwrap();
    let paths = resolve_all(
        &manifest,
        &default_cache_dir(manifest.root()),
        LockMode::Offline,
    )
    .expect("offline paths");
    let cached_ops = paths["arith"].join("src/ops.rc");
    let orig = fs::read_to_string(&cached_ops).unwrap();
    fs::write(
        &cached_ops,
        orig.replace("STEP: u32 = 11", "STEP: u32 = 99"),
    )
    .unwrap();

    let bad_check = proj.recant(&["check", "src/main.rc"]);
    assert_eq!(bad_check.code, Exit::Diagnostics, "{bad_check:?}");
    assert!(
        bad_check.err.contains("integrity check failed"),
        "{bad_check:?}"
    );
    let bad_run = proj.recant(&["run", "src/main.rc", "--store", "5"]);
    assert_eq!(bad_run.code, Exit::Diagnostics, "{bad_run:?}");
    let bad_doc = proj.recant(&["doctor", "--project", ".", "--json"]);
    assert_eq!(bad_doc.code, Exit::Diagnostics, "{bad_doc:?}");
    assert!(
        bad_doc
            .out
            .contains("\"name\":\"dependencies\",\"required\":true,\"status\":\"mismatch\"")
            && bad_doc.out.contains("integrity check failed"),
        "{bad_doc:?}"
    );

    fs::write(&cached_ops, &orig).unwrap();
    let orig_lock = fs::read_to_string(&lock_path).unwrap();
    fs::write(
        &lock_path,
        "version = 1\n\n[[dependency]]\nname = \"arith\"\nkind = \"url\"\nsource = \"file:///example/a.rc\"\nfilename = \"a.rc\"\n",
    )
    .unwrap();
    let malformed_check = proj.recant(&["check", "src/main.rc"]);
    assert_eq!(
        malformed_check.code,
        Exit::Diagnostics,
        "malformed lockfile must fail check without stale store hit: {malformed_check:?}"
    );
    let malformed_doc = proj.recant(&["doctor", "--project", ".", "--json"]);
    assert_eq!(malformed_doc.code, Exit::Diagnostics, "{malformed_doc:?}");
    assert!(
        malformed_doc
            .out
            .contains("\"name\":\"dependencies\",\"required\":true,\"status\":\"mismatch\"")
            && malformed_doc.out.contains("missing \\\"sha256\\\""),
        "malformed lockfile must report mismatch, not missing: {malformed_doc:?}"
    );

    fs::remove_file(&lock_path).unwrap();
    let missing_doc = proj.recant(&["doctor", "--project", ".", "--json"]);
    assert_eq!(missing_doc.code, Exit::Diagnostics, "{missing_doc:?}");
    assert!(
        missing_doc
            .out
            .contains("\"name\":\"dependencies\",\"required\":true,\"status\":\"missing\"")
            && missing_doc.out.contains("recant.lock is missing"),
        "absent lockfile must report missing: {missing_doc:?}"
    );
    fs::write(&lock_path, &orig_lock).unwrap();
}
