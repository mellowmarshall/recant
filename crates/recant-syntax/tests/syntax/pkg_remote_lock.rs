#![doc = "Integration tests for remote git/URL dependencies, deterministic `recant.lock`, offline cache reuse, and tamper refusal."]

use crate::check_harness::TempDir;
use recant_ast::diag::Code;
use recant_syntax::contracts;
use recant_syntax::manifest::Manifest;
use recant_syntax::pkg::{LockMode, default_cache_dir, file_sha256, resolve_all};
use recant_syntax::pkg_dep::{GitRef, RemoteDependency};
use recant_syntax::pkg_lock::{LOCK_FILE, Lockfile};
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;

const PKG_HEADER: &str = "[package]\nname = \"app\"\nversion = \"0.1.0\"\nedition = \"2027\"\n";

fn run_git(dir: &Path, args: &[&str]) -> String {
    let out = Command::new("git")
        .current_dir(dir)
        .env("GIT_TERMINAL_PROMPT", "0")
        .env("GIT_AUTHOR_NAME", "Recant Test")
        .env("GIT_AUTHOR_EMAIL", "test@recant.invalid")
        .env("GIT_COMMITTER_NAME", "Recant Test")
        .env("GIT_COMMITTER_EMAIL", "test@recant.invalid")
        .env("GIT_AUTHOR_DATE", "1700000000 +0000")
        .env("GIT_COMMITTER_DATE", "1700000000 +0000")
        .args(args)
        .output()
        .expect("git runs");
    assert!(
        out.status.success(),
        "git {args:?} failed:\n{}\n{}",
        String::from_utf8_lossy(&out.stdout),
        String::from_utf8_lossy(&out.stderr)
    );
    String::from_utf8(out.stdout)
        .expect("utf-8")
        .trim()
        .to_owned()
}

fn file_url(path: &Path) -> String {
    let abs = fs::canonicalize(path).unwrap_or_else(|_| path.to_path_buf());
    format!("file://{}", abs.display())
}

struct BareFixture {
    bare_dir: PathBuf,
    work_dir: PathBuf,
    url: String,
    v1_oid: String,
    v2_oid: String,
    alt_oid: String,
}

static SHARED_REPO: recant_meter::Once<BareFixture> = recant_meter::Once::new();

fn shared_bare_repo() -> &'static BareFixture {
    SHARED_REPO.get_or_init(|| {
        let root =
            std::env::temp_dir().join(format!("recant-syntax-shared-bare-{}", std::process::id()));
        let _ = fs::remove_dir_all(&root);
        fs::create_dir_all(&root).unwrap();
        create_bare_repo(&root, "shared")
    })
}

fn copy_dir(src: &Path, dst: &Path) {
    fs::create_dir_all(dst).unwrap();
    for entry in fs::read_dir(src).unwrap() {
        let entry = entry.unwrap();
        let target = dst.join(entry.file_name());
        if entry.file_type().unwrap().is_dir() {
            copy_dir(&entry.path(), &target);
        } else {
            fs::copy(entry.path(), target).unwrap();
        }
    }
}

fn create_bare_repo(root: &Path, name: &str) -> BareFixture {
    let bare_dir = root.join(format!("{name}.git"));
    let work_dir = root.join(format!("{name}-work"));
    fs::create_dir_all(&bare_dir).unwrap();
    fs::create_dir_all(&work_dir).unwrap();
    run_git(&bare_dir, &["init", "--bare", "--initial-branch=main"]);
    run_git(&work_dir, &["init", "--initial-branch=main"]);
    run_git(
        &work_dir,
        &["remote", "add", "origin", bare_dir.to_str().unwrap()],
    );

    fs::create_dir_all(work_dir.join("src")).unwrap();
    fs::write(
        work_dir.join("src/lib.rc"),
        "edition \"2027\"\nconst VER: u32 = 1\nfn bump(x: &mut u32) { x += VER }\n",
    )
    .unwrap();
    run_git(&work_dir, &["add", "."]);
    run_git(&work_dir, &["commit", "-m", "v1"]);
    let v1_oid = run_git(&work_dir, &["rev-parse", "HEAD"]);
    run_git(&work_dir, &["tag", "v1.0.0"]);

    run_git(&work_dir, &["checkout", "-b", "alt"]);
    fs::write(
        work_dir.join("src/lib.rc"),
        "edition \"2027\"\nconst VER: u32 = 77\nfn bump(x: &mut u32) { x += VER }\n",
    )
    .unwrap();
    run_git(&work_dir, &["add", "."]);
    run_git(&work_dir, &["commit", "-m", "alt-branch"]);
    let alt_oid = run_git(&work_dir, &["rev-parse", "HEAD"]);

    run_git(&work_dir, &["checkout", "main"]);
    fs::write(
        work_dir.join("src/lib.rc"),
        "edition \"2027\"\nconst VER: u32 = 2\nfn bump(x: &mut u32) { x += VER }\n",
    )
    .unwrap();
    run_git(&work_dir, &["add", "."]);
    run_git(&work_dir, &["commit", "-m", "v2"]);
    let v2_oid = run_git(&work_dir, &["rev-parse", "HEAD"]);

    run_git(&work_dir, &["push", "origin", "main", "alt"]);
    run_git(&work_dir, &["push", "origin", "--tags"]);
    let url = file_url(&bare_dir);
    BareFixture {
        bare_dir,
        work_dir,
        url,
        v1_oid,
        v2_oid,
        alt_oid,
    }
}

#[test]
fn manifest_parses_git_and_url_dependencies_and_rejects_invalid_tables() {
    let dir = TempDir::new("manifest-remote-parse");
    let sha_upper = "0123456789ABCDEF0123456789ABCDEF0123456789ABCDEF0123456789ABCDEF";
    let sha_lower = sha_upper.to_ascii_lowercase();
    dir.write(
        "recant.toml",
        &format!(
            "{PKG_HEADER}[dependencies]\n\
             loc = {{ path = \"vendor/loc\" }}\n\
             g_head = {{ git = \"file:///example/repo.git\" }}\n\
             g_rev = {{ git = \"https://example.com/r.git\", rev = \"deadbeef\" }}\n\
             g_tag = {{ git = \"https://example.com/r.git\", tag = \"v1.0.0\" }}\n\
             g_branch = {{ git = \"ssh://git@example.com/r.git\", branch = \"main\" }}\n\
             u_mod = {{ url = \"file:///example/helper.rc\", sha256 = \"{sha_upper}\" }}\n"
        ),
    );
    let m = Manifest::discover(&dir.path).unwrap().unwrap();
    assert_eq!(m.dependency_count(), 6);
    assert!(m.has_dependency("loc"));
    assert!(m.has_dependency("g_tag"));
    assert!(m.has_dependency("u_mod"));
    assert_eq!(
        m.remote_dependencies["g_head"],
        RemoteDependency::Git {
            url: "file:///example/repo.git".into(),
            reference: GitRef::Head,
        }
    );
    assert_eq!(
        m.remote_dependencies["g_rev"],
        RemoteDependency::Git {
            url: "https://example.com/r.git".into(),
            reference: GitRef::Rev("deadbeef".into()),
        }
    );
    assert_eq!(
        m.remote_dependencies["g_tag"],
        RemoteDependency::Git {
            url: "https://example.com/r.git".into(),
            reference: GitRef::Tag("v1.0.0".into()),
        }
    );
    assert_eq!(
        m.remote_dependencies["g_branch"],
        RemoteDependency::Git {
            url: "ssh://git@example.com/r.git".into(),
            reference: GitRef::Branch("main".into()),
        }
    );
    assert_eq!(
        m.remote_dependencies["u_mod"],
        RemoteDependency::Url {
            url: "file:///example/helper.rc".into(),
            sha256: sha_lower,
            filename: "helper.rc".into(),
        }
    );

    let bad_dir = TempDir::new("manifest-remote-invalid");
    for (line_text, detail) in [
        ("a = {}", "requires 'path', 'git', or 'url'"),
        (
            "a = { path = \"x\", git = \"file:///r\" }",
            "cannot combine",
        ),
        (
            "a = { git = \"file:///r\", url = \"file:///x.rc\", sha256 = \"0123456789abcdef0123456789abcdef0123456789abcdef0123456789abcdef\" }",
            "cannot combine",
        ),
        (
            "a = { git = \"file:///r\", rev = \"abc\", tag = \"v1\" }",
            "at most one",
        ),
        (
            "a = { git = \"--upload-pack=sh\" }",
            "must not start with '-'",
        ),
        (
            "a = { git = \"ftp://example.com/r.git\" }",
            "must start with",
        ),
        (
            "a = { git = \"file:///r\", rev = \"-bad\" }",
            "invalid git rev",
        ),
        (
            "a = { git = \"file:///r\", branch = \"a..b\" }",
            "invalid git branch",
        ),
        (
            "a = { git = \"file:///r\", unknown = \"x\" }",
            "unknown key",
        ),
        ("a = { url = \"file:///x.rc\" }", "requires 'sha256'"),
        (
            "a = { url = \"file:///x.rc\", sha256 = \"short\" }",
            "64 hexadecimal",
        ),
        (
            "a = { url = \"file:///x.rc\", sha256 = \"zzzzzzzzzzzzzzzzzzzzzzzzzzzzzzzzzzzzzzzzzzzzzzzzzzzzzzzzzzzzzzzz\" }",
            "64 hexadecimal",
        ),
        (
            "a = { path = \"x\", path = \"y\" }",
            "duplicate dependency key",
        ),
    ] {
        bad_dir.write(
            "recant.toml",
            &format!("{PKG_HEADER}[dependencies]\n{line_text}\n"),
        );
        let err = Manifest::discover(&bad_dir.path).unwrap_err();
        assert_eq!(err.line, Some(6), "{line_text}: {err}");
        assert!(err.message.contains(detail), "{line_text}: {err}");
    }
}

#[test]
fn git_and_url_dependencies_lock_deterministically_and_reuse_cache_offline() {
    let shared = shared_bare_repo();
    let up = TempDir::new("remote-upstream");
    let bare_copy = up.path.join("lib.git");
    copy_dir(&shared.bare_dir, &bare_copy);
    let bare_url = file_url(&bare_copy);
    let url_file = up.write("extra_mod.rc", "edition \"2027\"\nconst EXTRA: u32 = 99\n");
    let url_sha = file_sha256(&url_file).unwrap();
    let mod_url = file_url(&url_file);

    let proj = TempDir::new("remote-project");
    proj.write(
        "recant.toml",
        &format!(
            "{PKG_HEADER}[dependencies]\n\
             g_head = {{ git = \"{0}\" }}\n\
             g_tag = {{ git = \"{0}\", tag = \"v1.0.0\" }}\n\
             g_rev = {{ git = \"{0}\", rev = \"{1}\" }}\n\
             g_branch = {{ git = \"{0}\", branch = \"alt\" }}\n\
             u_mod = {{ url = \"{mod_url}\", sha256 = \"{url_sha}\" }}\n",
            bare_url, shared.v1_oid
        ),
    );
    let main_src = "edition \"2027\"\n\
        import \"g_head/lib.rc\" as head_pkg\n\
        import \"g_tag/lib.rc\" as tag_pkg\n\
        import \"g_rev/lib.rc\" as rev_pkg\n\
        import \"g_branch/lib.rc\" as br_pkg\n\
        import \"u_mod/extra_mod.rc\" as url_pkg\n\
        const SUM: u32 = head_pkg::VER + tag_pkg::VER + rev_pkg::VER + br_pkg::VER + url_pkg::EXTRA\n\
        const assert SUM == 180\n\
        x: u32\n\
        fn main() { x += SUM }\n";
    let main_rc = proj.write("src/main.rc", main_src);

    let parsed = contracts::parse_file(&main_rc, main_src).expect("initial remote resolve");
    assert_eq!(parsed.program.vars[0].text, "x");

    let lock_path = proj.path.join(LOCK_FILE);
    assert!(lock_path.is_file(), "recant.lock must be created");
    let first_lock = fs::read_to_string(&lock_path).unwrap();
    let parsed_lock = Lockfile::parse(&lock_path, &first_lock).unwrap();
    assert_eq!(parsed_lock.dependencies.len(), 5);
    let keys: Vec<&str> = parsed_lock
        .dependencies
        .keys()
        .map(String::as_str)
        .collect();
    assert_eq!(keys, ["g_branch", "g_head", "g_rev", "g_tag", "u_mod"]);
    assert!(first_lock.contains(&shared.v1_oid));
    assert!(first_lock.contains(&shared.v2_oid));
    assert!(first_lock.contains(&shared.alt_oid));
    assert!(first_lock.contains(&url_sha));

    let manifest = Manifest::discover(&proj.path).unwrap().unwrap();
    let cache_dir = default_cache_dir(manifest.root());
    resolve_all(&manifest, &cache_dir, LockMode::Refresh).expect("deterministic refresh");
    let second_lock = fs::read_to_string(&lock_path).unwrap();
    assert_eq!(
        first_lock, second_lock,
        "recant.lock must be byte-deterministic"
    );

    fs::remove_dir_all(&bare_copy).unwrap();
    fs::remove_file(&url_file).unwrap();

    let offline_paths = resolve_all(&manifest, &cache_dir, LockMode::Offline)
        .expect("offline cache verification must succeed without upstream");
    assert_eq!(offline_paths.len(), 5);
    contracts::parse_file(&main_rc, main_src)
        .expect("parse_file must succeed offline once locked and cached");
}

#[test]
fn tampered_cache_lockfile_and_url_digests_are_refused() {
    let repo = shared_bare_repo();
    let up = TempDir::new("tamper-upstream");
    let url_file = up.write("single.rc", "edition \"2027\"\nconst K: u32 = 5\n");
    let url_sha = file_sha256(&url_file).unwrap();
    let mod_url = file_url(&url_file);

    let proj = TempDir::new("tamper-project");
    proj.write(
        "recant.toml",
        &format!(
            "{PKG_HEADER}[dependencies]\n\
             g = {{ git = \"{}\", tag = \"v1.0.0\" }}\n\
             u = {{ url = \"{mod_url}\", sha256 = \"{url_sha}\" }}\n",
            repo.url
        ),
    );
    let main_src = "edition \"2027\"\nimport \"g/lib.rc\" as g\nimport \"u/single.rc\" as u\n\
                    x: u32\nfn main() { x += g::VER + u::K }\n";
    let main_rc = proj.write("src/main.rc", main_src);

    contracts::parse_file(&main_rc, main_src).expect("clean lock and cache");
    let manifest = Manifest::discover(&proj.path).unwrap().unwrap();
    let cache_dir = default_cache_dir(manifest.root());
    let paths = resolve_all(&manifest, &cache_dir, LockMode::Offline).unwrap();

    let cached_git_file = paths["g"].join("src/lib.rc");
    let orig_git = fs::read_to_string(&cached_git_file).unwrap();
    fs::write(
        &cached_git_file,
        orig_git.replace("VER: u32 = 1", "VER: u32 = 9"),
    )
    .unwrap();
    let err_off = resolve_all(&manifest, &cache_dir, LockMode::Offline).unwrap_err();
    assert!(err_off.contains("integrity check failed"), "{err_off}");
    let err_ens = resolve_all(&manifest, &cache_dir, LockMode::Ensure).unwrap_err();
    assert!(err_ens.contains("integrity check failed"), "{err_ens}");
    let parse_err = contracts::parse_file(&main_rc, main_src).unwrap_err();
    assert!(
        parse_err
            .iter()
            .any(|d| d.code == Code::Import && d.message.contains("integrity check failed")),
        "{parse_err:?}"
    );
    fs::write(&cached_git_file, &orig_git).unwrap();
    resolve_all(&manifest, &cache_dir, LockMode::Offline).expect("restored git cache");

    let injected = paths["g"].join("injected.rc");
    fs::write(&injected, "edition \"2027\"\n").unwrap();
    let err_extra = resolve_all(&manifest, &cache_dir, LockMode::Offline).unwrap_err();
    assert!(err_extra.contains("integrity check failed"), "{err_extra}");
    fs::remove_file(&injected).unwrap();

    let cached_url_file = paths["u"].join("single.rc");
    let orig_url = fs::read_to_string(&cached_url_file).unwrap();
    fs::write(
        &cached_url_file,
        orig_url.replace("K: u32 = 5", "K: u32 = 6"),
    )
    .unwrap();
    let err_url = resolve_all(&manifest, &cache_dir, LockMode::Offline).unwrap_err();
    assert!(err_url.contains("integrity check failed"), "{err_url}");
    fs::write(&cached_url_file, &orig_url).unwrap();

    let lock_path = proj.path.join(LOCK_FILE);
    let orig_lock = fs::read_to_string(&lock_path).unwrap();
    let flipped = if let Some(rest) = url_sha.strip_prefix('0') {
        format!("1{rest}")
    } else {
        format!("0{}", &url_sha[1..])
    };
    fs::write(&lock_path, orig_lock.replace(&url_sha, &flipped)).unwrap();
    let err_lock = resolve_all(&manifest, &cache_dir, LockMode::Ensure).unwrap_err();
    assert!(err_lock.contains("sha256 mismatch"), "{err_lock}");
    fs::write(&lock_path, &orig_lock).unwrap();

    let wrong_proj = TempDir::new("wrong-url-sha");
    wrong_proj.write(
        "recant.toml",
        &format!(
            "{PKG_HEADER}[dependencies]\nu = {{ url = \"{mod_url}\", sha256 = \"{flipped}\" }}\n"
        ),
    );
    let wrong_m = Manifest::discover(&wrong_proj.path).unwrap().unwrap();
    let wrong_err = resolve_all(
        &wrong_m,
        &default_cache_dir(wrong_m.root()),
        LockMode::Ensure,
    )
    .unwrap_err();
    assert!(wrong_err.contains("integrity check failed"), "{wrong_err}");
}

#[test]
fn cold_cache_rehydrates_exact_pinned_commit_from_recant_lock() {
    let shared = shared_bare_repo();
    let up = TempDir::new("cold-cache-upstream");
    let bare_copy = up.path.join("cold.git");
    let work_copy = up.path.join("cold-work");
    copy_dir(&shared.bare_dir, &bare_copy);
    copy_dir(&shared.work_dir, &work_copy);
    run_git(
        &work_copy,
        &["remote", "set-url", "origin", bare_copy.to_str().unwrap()],
    );
    let bare_url = file_url(&bare_copy);
    let proj = TempDir::new("cold-cache-project");
    proj.write(
        "recant.toml",
        &format!("{PKG_HEADER}[dependencies]\ng = {{ git = \"{bare_url}\" }}\n"),
    );
    let main_src = "edition \"2027\"\nimport \"g/lib.rc\" as g\nconst assert g::VER == 2\nx: u32\nfn main() { x += g::VER }\n";
    let main_rc = proj.write("src/main.rc", main_src);

    contracts::parse_file(&main_rc, main_src).expect("initial lock at v2");

    fs::write(
        work_copy.join("src/lib.rc"),
        "edition \"2027\"\nconst VER: u32 = 999\nfn bump(x: &mut u32) { x += VER }\n",
    )
    .unwrap();
    run_git(&work_copy, &["add", "."]);
    run_git(&work_copy, &["commit", "-m", "v3"]);
    run_git(&work_copy, &["push", "origin", "main"]);

    let cache_dir = default_cache_dir(&proj.path);
    fs::remove_dir_all(&cache_dir).unwrap();

    contracts::parse_file(&main_rc, main_src)
        .expect("cold cache must re-fetch exact locked v2 commit, not new v3 HEAD");
}

#[test]
fn identical_url_content_under_different_filenames_and_unescaped_lock_quotes() {
    let up = TempDir::new("url-same-hash-upstream");
    let shared_src = "edition \"2027\"\nconst SHARED: u32 = 42\n";
    let alpha = up.write("alpha.rc", shared_src);
    let beta = up.write("beta.rc", shared_src);
    let sha = file_sha256(&alpha).unwrap();
    assert_eq!(sha, file_sha256(&beta).unwrap());

    let proj = TempDir::new("url-same-hash-project");
    proj.write(
        "recant.toml",
        &format!(
            "{PKG_HEADER}[dependencies]\n\
             u_alpha = {{ url = \"{}\", sha256 = \"{sha}\" }}\n\
             u_beta = {{ url = \"{}\", sha256 = \"{sha}\" }}\n",
            file_url(&alpha),
            file_url(&beta),
        ),
    );
    let main_src = "edition \"2027\"\n\
        import \"u_alpha/alpha.rc\" as a\n\
        import \"u_beta/beta.rc\" as b\n\
        const assert a::SHARED + b::SHARED == 84\n\
        x: u32\n\
        fn main() { x += a::SHARED + b::SHARED }\n";
    let main_rc = proj.write("src/main.rc", main_src);

    contracts::parse_file(&main_rc, main_src).expect("distinct filenames with same sha256 resolve");
    let manifest = Manifest::discover(&proj.path).unwrap().unwrap();
    let cache_dir = default_cache_dir(manifest.root());
    fs::remove_file(&alpha).unwrap();
    fs::remove_file(&beta).unwrap();
    let paths = resolve_all(&manifest, &cache_dir, LockMode::Offline)
        .expect("both URL deps verify offline without cache collision");
    assert_ne!(paths["u_alpha"], paths["u_beta"]);
    contracts::parse_file(&main_rc, main_src).expect("offline parse with both URL deps");

    let bad_lock_path = proj.path.join(LOCK_FILE);
    for bad in [
        format!(
            "version = 1\n\n[[dependency]]\nname = \"u\"\nkind = \"url\"\nsource = \"file:///a\"b\"\nfilename = \"a.rc\"\nsha256 = \"{sha}\"\n"
        ),
        format!(
            "version = 1\n\n[[dependency]]\nname = \"u\" \"extra\"\nkind = \"url\"\nsource = \"file:///a.rc\"\nfilename = \"a.rc\"\nsha256 = \"{sha}\"\n"
        ),
        format!(
            "version = 1\n\n[[dependency]]\nname = \"u\"\nkind = \"url\"\nsource = \"file:///a\x01b.rc\"\nfilename = \"a.rc\"\nsha256 = \"{sha}\"\n"
        ),
    ] {
        let err = Lockfile::parse(&bad_lock_path, &bad).unwrap_err();
        assert!(
            err.contains("unescaped quote or control character"),
            "{err}"
        );
    }
}
