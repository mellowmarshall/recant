#![doc = "The cache of built native programs (#1981): a directory only the current user can write, binaries named by a hash of the compiler, its flags and the C text, each checked before it runs, and at most `KEEP` of them."]

use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::atomic::{AtomicU64, Ordering};

const CFLAGS: [&str; 2] = ["-O2", "-std=c99"];
const KEEP: usize = 64;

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

fn compiler() -> String {
    std::env::var("CC")
        .ok()
        .filter(|c| !c.trim().is_empty())
        .unwrap_or_else(|| "cc".into())
}

#[cfg(unix)]
mod private {
    use std::os::unix::fs::{DirBuilderExt, MetadataExt, PermissionsExt};
    use std::path::{Path, PathBuf};

    pub(super) fn uid(tmp: &Path) -> Result<u32, String> {
        let probe = super::fresh(tmp, "recant-native-probe");
        std::fs::File::create_new(&probe).map_err(|e| format!("{}: {e}", probe.display()))?;
        let uid = std::fs::symlink_metadata(&probe).map(|m| m.uid());
        let _ = std::fs::remove_file(&probe);
        uid.map_err(|e| format!("{}: {e}", probe.display()))
    }

    pub(super) fn dir() -> Result<PathBuf, String> {
        let tmp = std::env::temp_dir();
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
}

#[doc = "The private cache directory, made if it is missing."]
pub(crate) fn dir() -> Result<PathBuf, String> {
    private::dir()
}

fn prune(dir: &Path) {
    let Ok(entries) = std::fs::read_dir(dir) else {
        return;
    };
    let mut bins: Vec<(std::time::SystemTime, PathBuf)> = entries
        .filter_map(Result::ok)
        .filter(|e| e.file_name().len() == 16)
        .filter_map(|e| Some((e.metadata().ok()?.modified().ok()?, e.path())))
        .collect();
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
    let key = fnv(format!("{cc}\n{}\n{c}", CFLAGS.join(" ")).as_bytes());
    let bin = dir.join(format!("{key:016x}"));
    if !rebuild && private::trusted(&bin, &dir) {
        return Ok(bin);
    }
    let part = fresh(&dir, &format!("{key:016x}"));
    let src = part.with_extension("c");
    std::fs::write(&src, c).map_err(|e| format!("{}: {e}", src.display()))?;
    let out = Command::new(&cc)
        .args(CFLAGS)
        .arg(&src)
        .arg("-o")
        .arg(&part)
        .output()
        .map_err(|e| format!("cannot run `{cc}`: {e}"));
    let _ = std::fs::remove_file(&src);
    let out = out?;
    if !out.status.success() {
        let _ = std::fs::remove_file(&part);
        let why = String::from_utf8_lossy(&out.stderr);
        return Err(format!("`{cc}` failed: {}", why.trim_end()));
    }
    private::seal(&part)?;
    std::fs::rename(&part, &bin).map_err(|e| format!("{}: {e}", bin.display()))?;
    prune(&dir);
    Ok(bin)
}
