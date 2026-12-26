#![doc = "The cache of built native programs (#1981): a directory only the current user can write, binaries named by a hash of the compiler, its flags and the C text, each checked before it runs, and at most `KEEP` of them."]

use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::atomic::{AtomicU64, Ordering};

const CFLAGS: [&str; 2] = ["-O2", "-std=c99"];
const KEEP: usize = 64;
const STALE: std::time::Duration = std::time::Duration::from_secs(3600);

static NEXT: AtomicU64 = AtomicU64::new(0);

fn fnv(bytes: &[u8]) -> u64 {
    bytes.iter().fold(0xcbf2_9ce4_8422_2325, |h, b| {
        (h ^ u64::from(*b)).wrapping_mul(0x0100_0000_01b3)
    })
}

#[doc = "A name for a new file in `dir` that no other call of this process uses."]
pub(crate) fn fresh(dir: &Path, tag: &str) -> PathBuf {
    let n = NEXT.fetch_add(1, Ordering::Relaxed);
    dir.join(format!("{tag}.{}.{n}", std::process::id()))
}

#[doc = "A file of the cache directory that is removed when this goes out of scope, on every path."]
pub(crate) struct Scratch(pub(crate) PathBuf);

impl Drop for Scratch {
    fn drop(&mut self) {
        let _ = std::fs::remove_file(&self.0);
    }
}

fn compiler() -> Vec<String> {
    let cc = std::env::var("CC").unwrap_or_default();
    let words: Vec<String> = cc.split_whitespace().map(String::from).collect();
    if words.is_empty() {
        vec!["cc".into()]
    } else {
        words
    }
}

fn is_executable(path: &Path) -> bool {
    let Ok(meta) = std::fs::metadata(path) else {
        return false;
    };
    if !meta.is_file() {
        return false;
    }
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        meta.permissions().mode() & 0o111 != 0
    }
    #[cfg(not(unix))]
    {
        true
    }
}

fn resolve_compiler_bin(prog: &str) -> Option<PathBuf> {
    let candidate = Path::new(prog);
    if prog.contains('/') || prog.contains(std::path::MAIN_SEPARATOR) {
        return is_executable(candidate).then(|| candidate.to_path_buf());
    }
    let path_env = std::env::var_os("PATH")?;
    for dir in std::env::split_paths(&path_env) {
        let full = dir.join(prog);
        if is_executable(&full) {
            return Some(full);
        }
    }
    None
}

pub(crate) fn compiler_fingerprint() -> Option<String> {
    let words = compiler();
    let bin = resolve_compiler_bin(&words[0])?;
    let fp = crate::inc_store_hash::file_fingerprint(&bin)?;
    Some(format!(
        "{fp}|args={}|cflags={}",
        words[1..].join("\0"),
        CFLAGS.join(" ")
    ))
}

#[cfg(unix)]
mod private {
    use std::os::unix::fs::{DirBuilderExt, MetadataExt, PermissionsExt};
    use std::path::{Path, PathBuf};

    pub(super) fn uid(tmp: &Path) -> Result<u32, String> {
        let mut tries = 0;
        let probe = loop {
            let probe = super::fresh(tmp, "recant-native-probe");
            match std::fs::File::create_new(&probe) {
                Ok(_) => break super::Scratch(probe),
                Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists && tries < 16 => {
                    tries += 1;
                }
                Err(e) => return Err(format!("{}: {e}", probe.display())),
            }
        };
        std::fs::symlink_metadata(&probe.0)
            .map(|m| m.uid())
            .map_err(|e| format!("{}: {e}", probe.0.display()))
    }

    pub(super) fn dir() -> Result<PathBuf, String> {
        let tmp = std::env::temp_dir();
        let t = std::fs::metadata(&tmp).map_err(|e| format!("{}: {e}", tmp.display()))?;
        if t.permissions().mode() & 0o1002 == 0o002 {
            return Err(format!(
                "{}: a temporary directory that anyone can write needs the sticky bit",
                tmp.display()
            ));
        }
        let uid = uid(&tmp)?;
        let dir = tmp.join(format!("recant-native-{uid}"));
        match std::fs::DirBuilder::new().mode(0o700).create(&dir) {
            Ok(()) => {}
            Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => {}
            Err(e) => return Err(format!("{}: {e}", dir.display())),
        }
        let m = std::fs::symlink_metadata(&dir).map_err(|e| format!("{}: {e}", dir.display()))?;
        if !m.is_dir() || m.uid() != uid || m.permissions().mode() & 0o077 != 0 {
            return Err(format!(
                "{}: the native cache must be a directory of this user's that no one else can read or write",
                dir.display()
            ));
        }
        Ok(dir)
    }

    pub(super) fn trusted(bin: &Path, dir: &Path) -> bool {
        let (Ok(b), Ok(d)) = (
            std::fs::symlink_metadata(bin),
            std::fs::symlink_metadata(dir),
        ) else {
            return false;
        };
        b.is_file() && b.uid() == d.uid() && b.permissions().mode() & 0o022 == 0
    }

    pub(super) fn seal(bin: &Path) -> Result<(), String> {
        std::fs::set_permissions(bin, std::fs::Permissions::from_mode(0o700))
            .map_err(|e| format!("{}: {e}", bin.display()))
    }

    pub(super) fn stamp(dir: &Path) -> Option<(u64, u64, u32, u32)> {
        let m = std::fs::symlink_metadata(dir).ok()?;
        m.is_dir()
            .then(|| (m.dev(), m.ino(), m.uid(), m.permissions().mode()))
    }
}

#[cfg(not(unix))]
mod private {
    use std::path::{Path, PathBuf};

    pub(super) fn dir() -> Result<PathBuf, String> {
        let dir = std::env::temp_dir().join("recant-native");
        std::fs::create_dir_all(&dir).map_err(|e| format!("{}: {e}", dir.display()))?;
        Ok(dir)
    }

    pub(super) fn trusted(bin: &Path, _dir: &Path) -> bool {
        bin.is_file()
    }

    pub(super) fn seal(_bin: &Path) -> Result<(), String> {
        Ok(())
    }

    pub(super) fn stamp(dir: &Path) -> Option<(u64, u64, u32, u32)> {
        dir.is_dir().then_some((0, 0, 0, 0))
    }
}

#[doc = "The private cache directory, made if it is missing."]
pub(crate) fn dir() -> Result<PathBuf, String> {
    private::dir()
}

#[doc = "The identity of a cache directory (device, inode, owner and mode on unix), or `None` when it is gone."]
pub(crate) type Stamp = Option<(u64, u64, u32, u32)>;

#[doc = "The identity of the cache directory `dir` now."]
pub(crate) fn stamp(dir: &Path) -> Stamp {
    private::stamp(dir)
}

#[doc = "Whether `bin` may still run: a regular file of the owner of `dir` that no one else can write."]
pub(crate) fn trusted(bin: &Path, dir: &Path) -> bool {
    private::trusted(bin, dir)
}

fn prune(dir: &Path) {
    let Ok(entries) = std::fs::read_dir(dir) else {
        return;
    };
    let now = std::time::SystemTime::now();
    let mut bins: Vec<(std::time::SystemTime, PathBuf)> = Vec::new();
    for e in entries.filter_map(Result::ok) {
        let Some(at) = e.metadata().ok().and_then(|m| m.modified().ok()) else {
            continue;
        };
        let name = e.file_name();
        let name = name.to_string_lossy();
        if name.len() == 16 && name.bytes().all(|b| b.is_ascii_hexdigit()) {
            bins.push((at, e.path()));
        } else if now.duration_since(at).is_ok_and(|age| age > STALE) {
            let _ = std::fs::remove_file(e.path());
        }
    }
    if bins.len() <= KEEP {
        return;
    }
    bins.sort();
    for (_, old) in &bins[..bins.len() - KEEP] {
        let _ = std::fs::remove_file(old);
    }
}

#[doc = "The binary of the C text `c`: the cached one when it is there and trusted, unless `rebuild`; else a new build with `$CC` (default `cc`)."]
pub(crate) fn binary(c: &str, rebuild: bool) -> Result<PathBuf, String> {
    let dir = dir()?;
    let cc = compiler();
    let named = cc.join(" ");
    let key = fnv(format!("{named}\n{}\n{c}", CFLAGS.join(" ")).as_bytes());
    let bin = dir.join(format!("{key:016x}"));
    if !rebuild && private::trusted(&bin, &dir) {
        let _ = std::fs::File::options()
            .write(true)
            .open(&bin)
            .and_then(|f| f.set_modified(std::time::SystemTime::now()));
        return Ok(bin);
    }
    let part = Scratch(fresh(&dir, &format!("{key:016x}")));
    let src = Scratch(PathBuf::from(format!("{}.c", part.0.display())));
    std::fs::write(&src.0, c).map_err(|e| format!("{}: {e}", src.0.display()))?;
    let out = Command::new(&cc[0])
        .args(&cc[1..])
        .args(CFLAGS)
        .arg(&src.0)
        .arg("-o")
        .arg(&part.0)
        .output()
        .map_err(|e| format!("cannot run `{named}`: {e}"))?;
    if !out.status.success() {
        let why = String::from_utf8_lossy(&out.stderr);
        return Err(format!("`{named}` failed: {}", why.trim_end()));
    }
    private::seal(&part.0)?;
    std::fs::rename(&part.0, &bin).map_err(|e| format!("{}: {e}", bin.display()))?;
    prune(&dir);
    Ok(bin)
}
