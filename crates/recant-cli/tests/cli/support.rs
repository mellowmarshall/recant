//! What the binary's tests share: running `recant`, the examples with
//! their run lines, and files of their own for edited programs.

use recant_ast::runs::{Run, runs};
use recant_cli::exit::{EXITS, Exit};
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Output, Stdio};
use std::time::{Duration, Instant};

/// What a run of the binary gave.
#[derive(Debug, PartialEq, Eq)]
pub struct Ran {
    /// The exit code, read with the one table.
    pub code: Exit,
    /// Standard output.
    pub out: String,
    /// Standard error.
    pub err: String,
}

/// The exit of a process exit code; a code that is not in the table (a
/// panic's 101, a signal) fails the test.
fn exit(code: Option<i32>) -> Exit {
    EXITS
        .iter()
        .map(|(e, _)| *e)
        .find(|e| Some(*e as i32) == code)
        .unwrap_or_else(|| panic!("exit code {code:?} is not in the table"))
}

/// Run `recant` with `args`.
pub fn recant<S: AsRef<std::ffi::OsStr>>(args: &[S]) -> Ran {
    ran(Command::new(env!("CARGO_BIN_EXE_recant")).args(args), None)
}

/// Run `recant` with `args`; a run still going after `limit` is stopped
/// and fails the test, so a hang fails at the limit (#2181).
pub fn recant_within<S: AsRef<std::ffi::OsStr>>(args: &[S], limit: Duration) -> Ran {
    ran(
        Command::new(env!("CARGO_BIN_EXE_recant")).args(args),
        Some(limit),
    )
}

/// A tools directory with no Z3 in it (`RECANT_TOOLS` for the runs that
/// must not find the solver).
pub fn no_tools() -> PathBuf {
    let d = PathBuf::from(env!("CARGO_TARGET_TMPDIR")).join("no-tools");
    std::fs::create_dir_all(&d).expect("an empty directory");
    d
}

/// Run `recant` with `args` and `RECANT_TOOLS` set to `tools`.
pub fn recant_tools<S: AsRef<std::ffi::OsStr>>(args: &[S], tools: &Path) -> Ran {
    ran(
        Command::new(env!("CARGO_BIN_EXE_recant"))
            .args(args)
            .env("RECANT_TOOLS", tools),
        None,
    )
}

#[doc = "Run `recant` with `args`, `TMPDIR` set to `tmp` and `CC` to `cc` when given (the native engine's cache and compiler, #1981)."]
pub fn recant_native<S: AsRef<std::ffi::OsStr>>(args: &[S], tmp: &Path, cc: Option<&str>) -> Ran {
    let mut c = Command::new(env!("CARGO_BIN_EXE_recant"));
    c.args(args).env("TMPDIR", tmp);
    if let Some(cc) = cc {
        c.env("CC", cc);
    }
    ran(&mut c, None)
}

/// Run `recant` with `args` in the working directory `dir` (relative
/// paths in `args` are read from there).
pub fn recant_in<S: AsRef<std::ffi::OsStr>>(dir: &Path, args: &[S]) -> Ran {
    ran(
        Command::new(env!("CARGO_BIN_EXE_recant"))
            .args(args)
            .current_dir(dir),
        None,
    )
}

/// Run `recant-scorecard` with `args` in the working directory `dir`.
pub fn recant_scorecard_in<S: AsRef<std::ffi::OsStr>>(
    dir: &Path,
    args: &[S],
) -> std::process::Output {
    run_metered(
        Command::new(env!("CARGO_BIN_EXE_recant-scorecard"))
            .args(args)
            .current_dir(dir),
        None,
    )
}

/// Run `c`, stopped after `limit` when there is one; when the calling test
/// has a budget account, charges one `Child` and forwards the child's own
/// work via `RECANT_METER_OUT`.
pub(crate) fn run_metered(c: &mut Command, limit: Option<Duration>) -> Output {
    let metered = recant_meter::active();
    let meter = metered.then(|| Temp::new("meter.txt"));
    if let Some(m) = &meter {
        recant_meter::charge(recant_meter::Unit::Child, 1);
        c.env("RECANT_METER_OUT", m.path());
    }
    let o = match limit {
        None => c.output().expect("the binary runs"),
        Some(limit) => {
            let child = c
                .stdin(Stdio::null())
                .stdout(Stdio::piped())
                .stderr(Stdio::piped())
                .spawn()
                .expect("the binary runs");
            wait_bounded(child, limit).unwrap_or_else(|e| panic!("after {limit:?}: {e}"))
        }
    };
    if let Some(m) = &meter {
        let raw = std::fs::read_to_string(m.path())
            .unwrap_or_else(|e| panic!("reading RECANT_METER_OUT {:?}: {e}", m.path()));
        let w = recant_meter::read_work(&raw)
            .unwrap_or_else(|e| panic!("parsing RECANT_METER_OUT {:?}: {e}", m.path()));
        recant_meter::charge_work(&w);
    }
    o
}

/// What the command gave; when the calling test has a budget account,
/// charges one `Child` and forwards the child's own work via
/// `RECANT_METER_OUT`.
fn ran(c: &mut Command, limit: Option<Duration>) -> Ran {
    let o = run_metered(c, limit);
    let text = |b: Vec<u8>| String::from_utf8(b).expect("UTF-8");
    Ran {
        code: exit(o.status.code()),
        out: text(o.stdout),
        err: text(o.stderr),
    }
}

/// The output of `child` (with piped standard output and error), read
/// while it runs; a child still running after `limit` is stopped and
/// gives an error.
pub fn wait_bounded(mut child: Child, limit: Duration) -> Result<Output, String> {
    use std::io::Read;

    let stdout_pipe = child.stdout.take().expect("piped stdout");
    let stderr_pipe = child.stderr.take().expect("piped stderr");
    let out_reader = std::thread::spawn(recant_meter::carry(move || {
        let mut buf = Vec::new();
        let mut pipe = stdout_pipe;
        let _ = pipe.read_to_end(&mut buf);
        buf
    }));
    let err_reader = std::thread::spawn(recant_meter::carry(move || {
        let mut buf = Vec::new();
        let mut pipe = stderr_pipe;
        let _ = pipe.read_to_end(&mut buf);
        buf
    }));
    let deadline = Instant::now() + limit;
    loop {
        match child.try_wait() {
            Ok(Some(status)) => {
                let stdout = out_reader.join().unwrap_or_default();
                let stderr = err_reader.join().unwrap_or_default();
                return Ok(Output {
                    status,
                    stdout,
                    stderr,
                });
            }
            Ok(None) if Instant::now() < deadline => {
                std::thread::sleep(Duration::from_millis(10));
            }
            Ok(None) => {
                let _ = child.kill();
                let _ = child.wait();
                let _ = out_reader.join();
                let _ = err_reader.join();
                return Err("timed out waiting for child process".into());
            }
            Err(e) => {
                let _ = child.kill();
                let _ = child.wait();
                let _ = out_reader.join();
                let _ = err_reader.join();
                return Err(format!("wait failed: {e}"));
            }
        }
    }
}

/// spec/lang/examples.
pub fn examples_dir() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../spec/lang/examples")
}

/// An example of spec/lang/examples.
pub struct Example {
    /// Its path.
    pub path: PathBuf,
    /// Its file name.
    pub file: String,
    /// Its source.
    pub src: String,
    /// Its run lines (`recant_ast::runs`).
    pub runs: Vec<Run>,
}

/// Every example, sorted by file name.
pub fn examples() -> Vec<Example> {
    let mut out: Vec<Example> = std::fs::read_dir(examples_dir())
        .expect("spec/lang/examples exists")
        .map(|e| e.expect("entry").path())
        .filter(|p| p.extension().is_some_and(|x| x == "rc"))
        .map(|path| {
            let file = path
                .file_name()
                .map(|f| f.to_string_lossy().into_owned())
                .unwrap_or_default();
            let src = std::fs::read_to_string(&path).expect("readable");
            let runs = runs(&src).unwrap_or_else(|e| panic!("{file}: {e}"));
            Example {
                path,
                file,
                src,
                runs,
            }
        })
        .collect();
    out.sort_by(|a, b| a.file.cmp(&b.file));
    assert!(!out.is_empty(), "the examples are there");
    out
}

/// The source of example `name`.
pub fn example(name: &str) -> String {
    std::fs::read_to_string(examples_dir().join(name)).expect("example is readable")
}

/// A file of this test's own in the test target's temporary directory, removed when
/// dropped: the process id, a per-process counter and `tag` make its name unique.
pub struct Temp(pub PathBuf);

impl Temp {
    /// A new name, unique in the process (tests run in parallel and may
    /// use the same tag: a shared path let one test remove another's file,
    /// #299); nothing is written.
    pub fn new(tag: &str) -> Temp {
        static NEXT: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
        let n = NEXT.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        let name = format!("recant-cli-{}-{n}-{tag}", std::process::id());
        Temp(PathBuf::from(env!("CARGO_TARGET_TMPDIR")).join(name))
    }

    /// A file holding `src`.
    pub fn with(tag: &str, src: &str) -> Temp {
        let t = Temp::new(tag);
        std::fs::write(&t.0, src).expect("temporary file");
        t
    }

    /// Its path.
    pub fn path(&self) -> &Path {
        &self.0
    }
}

impl Drop for Temp {
    fn drop(&mut self) {
        let _ = std::fs::remove_file(&self.0);
    }
}

/// The variables and the declared data memory of the program in `file`
/// (#2012: a run line may leave out the memory's trailing words), or none
/// when it does not check.
pub fn declared(file: &Path, src: &str) -> Option<(Vec<String>, usize)> {
    let c = recant_syntax::contracts::parse_file(file, src).ok()?;
    let (m, _) = recant_mir::lower::lower_contracted(&c).ok()?;
    let memory = m.declared_memory(&c.arrays);
    Some((m.vars, memory))
}

/// A store as `--store` takes it.
pub fn csv(ws: &[u32]) -> String {
    let ws: Vec<String> = ws.iter().map(u32::to_string).collect();
    ws.join(",")
}

/// Two `Temp`s with one tag get two paths (#299).
#[test]
fn temps_with_one_tag_do_not_share_a_path() {
    let (a, b) = (Temp::with("same.ll", "a"), Temp::with("same.ll", "b"));
    assert_ne!(a.path(), b.path());
    assert_eq!(std::fs::read_to_string(a.path()).expect("a"), "a");
    drop(b);
    assert_eq!(std::fs::read_to_string(a.path()).expect("a stays"), "a");
}

/// The label of every figure at the stage-2 set `name`: CALIBRATED with
/// the gate closed at 10 MHz, UNCALIBRATED with it open at 1 MHz (#23).
pub fn want_label(name: &str) -> String {
    match name {
        "stage2-10MHz" => format!("CALIBRATED ({name}, sim inputs; gate closed)"),
        _ => format!("UNCALIBRATED ({name}, sim inputs; gate open)"),
    }
}

#[cfg(feature = "opt-in")]
pub(crate) fn go_cache() -> PathBuf {
    let cache = PathBuf::from(env!("CARGO_TARGET_TMPDIR")).join("go-cache");
    std::fs::create_dir_all(&cache).expect("shared Go cache directory");
    cache
}

pub(crate) fn shared_native_tmp() -> PathBuf {
    let dir = PathBuf::from(env!("CARGO_TARGET_TMPDIR")).join("recant-native-shared");
    #[cfg(unix)]
    {
        use std::os::unix::fs::{DirBuilderExt, PermissionsExt};
        if let Some(parent) = dir.parent() {
            std::fs::create_dir_all(parent).expect("shared native tmpdir parent");
        }
        let mut builder = std::fs::DirBuilder::new();
        builder.mode(0o700);
        match builder.create(&dir) {
            Ok(()) => {}
            Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => {
                std::fs::set_permissions(&dir, std::fs::Permissions::from_mode(0o700))
                    .expect("shared native tmpdir permissions");
            }
            Err(e) => panic!("shared native tmpdir: {e}"),
        }
    }
    #[cfg(not(unix))]
    std::fs::create_dir_all(&dir).expect("shared native tmpdir");
    dir
}

pub(crate) struct TempDir(PathBuf);

impl TempDir {
    fn create_in(base: &Path, tag: &str) -> Self {
        static NEXT: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
        let pid = std::process::id();
        loop {
            let n = NEXT.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
            let dir = base.join(format!("recant-cli-dir-{pid}-{n}-{tag}"));
            match std::fs::create_dir(&dir) {
                Ok(()) => return Self(dir),
                Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => continue,
                Err(e) => panic!("create {}: {e}", dir.display()),
            }
        }
    }

    pub(crate) fn new(tag: &str) -> Self {
        Self::create_in(Path::new(env!("CARGO_TARGET_TMPDIR")), tag)
    }

    #[cfg(unix)]
    pub(crate) fn in_system_tmp(tag: &str) -> Self {
        Self::create_in(&std::env::temp_dir(), tag)
    }

    pub(crate) fn path(&self) -> &Path {
        &self.0
    }

    pub(crate) fn write(&self, rel: &str, text: &str) -> PathBuf {
        let path = self.0.join(rel);
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent).expect("create parent directory");
        }
        std::fs::write(&path, text).expect("write temporary file");
        path
    }
}

fn make_writable(path: &Path) {
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let Ok(meta) = std::fs::symlink_metadata(path) else {
            return;
        };
        if meta.file_type().is_symlink() {
            return;
        }
        let dir = meta.is_dir();
        let mode = if dir { 0o700 } else { 0o600 };
        let _ = std::fs::set_permissions(path, std::fs::Permissions::from_mode(mode));
        if dir && let Ok(entries) = std::fs::read_dir(path) {
            for entry in entries.flatten() {
                make_writable(&entry.path());
            }
        }
    }
    #[cfg(not(unix))]
    let _ = path;
}

impl Drop for TempDir {
    fn drop(&mut self) {
        make_writable(&self.0);
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

#[test]
fn temp_dir_cleans_up_readonly_entries_on_drop() {
    let dir = TempDir::new("readonly-drop");
    let nested = dir.write("sub/file.txt", "data");
    let root = dir.path().to_path_buf();
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(&nested, std::fs::Permissions::from_mode(0o444))
            .expect("readonly file");
        std::fs::set_permissions(
            nested.parent().expect("parent"),
            std::fs::Permissions::from_mode(0o555),
        )
        .expect("readonly dir");
    }
    #[cfg(not(unix))]
    let _ = nested;
    drop(dir);
    assert!(!root.exists(), "TempDir drop removed {}", root.display());
}
