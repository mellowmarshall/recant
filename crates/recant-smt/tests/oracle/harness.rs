//! Thread-safe temporary paths, `llvm-as`/`llvm-dis` runner, and thread-local
//! silent `catch_unwind` wrapper for parallel `tests/oracle.rs` execution (#589).

use std::cell::Cell;
use std::collections::HashSet;
use std::panic::{AssertUnwindSafe, UnwindSafe};
use std::path::PathBuf;
#[cfg(feature = "opt-in")]
use std::process::Command;
use std::sync::atomic::{AtomicU64, AtomicUsize, Ordering};
use std::sync::{Mutex, Once};

static NEXT_ID: AtomicU64 = AtomicU64::new(0);
static HOOK_INIT: Once = Once::new();
static LOUD: AtomicUsize = AtomicUsize::new(0);

thread_local! {
    static SILENT_PANIC: Cell<bool> = const { Cell::new(false) };
    static SUPPRESSED: Cell<usize> = const { Cell::new(0) };
}

struct SilentGuard(bool);

impl Drop for SilentGuard {
    fn drop(&mut self) {
        SILENT_PANIC.set(self.0);
    }
}

fn next_name(prefix: &str, tag: &str, suffix: &str) -> PathBuf {
    let seq = NEXT_ID.fetch_add(1, Ordering::Relaxed);
    let pid = std::process::id();
    let clean: String = tag
        .chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() || c == '-' || c == '_' {
                c
            } else {
                '_'
            }
        })
        .collect();
    PathBuf::from(env!("CARGO_TARGET_TMPDIR")).join(format!("{prefix}-{clean}-{pid}-{seq}{suffix}"))
}

/// Unique `(ll, bc)` paths in `CARGO_TARGET_TMPDIR` for a single `llvm-as` invocation.
pub fn temp_pair(prefix: &str, tag: &str) -> (PathBuf, PathBuf) {
    let stem = next_name(prefix, tag, "");
    let s = stem.to_str().expect("utf8 temp stem");
    (
        PathBuf::from(format!("{s}.ll")),
        PathBuf::from(format!("{s}.bc")),
    )
}

/// Unique single file path in `CARGO_TARGET_TMPDIR`.
pub fn temp_file(prefix: &str, tag: &str, ext: &str) -> PathBuf {
    next_name(prefix, tag, &format!(".{ext}"))
}

/// Unique directory path in `CARGO_TARGET_TMPDIR`.
pub fn temp_dir(prefix: &str, tag: &str) -> PathBuf {
    next_name(prefix, tag, "")
}

/// Run `f` under `catch_unwind` while suppressing panic-hook output on the
/// calling thread only, leaving concurrent threads' panic reporting intact.
pub fn catch_quiet<F, R>(f: F) -> std::thread::Result<R>
where
    F: FnOnce() -> R + UnwindSafe,
{
    HOOK_INIT.call_once(|| {
        let prev = std::panic::take_hook();
        std::panic::set_hook(Box::new(move |info| {
            if SILENT_PANIC.get() {
                SUPPRESSED.set(SUPPRESSED.get() + 1);
            } else {
                LOUD.fetch_add(1, Ordering::Relaxed);
                prev(info);
            }
        }));
    });
    let _guard = SilentGuard(SILENT_PANIC.replace(true));
    std::panic::catch_unwind(AssertUnwindSafe(f))
}

/// rustc's `llvm-as` and `llvm-dis`, if the toolchain has them.
#[cfg(feature = "opt-in")]
pub fn tools() -> Option<(PathBuf, PathBuf)> {
    let out = Command::new("rustc")
        .args(["--print", "target-libdir"])
        .output()
        .ok()?;
    let lib = PathBuf::from(String::from_utf8(out.stdout).ok()?.trim());
    let bin = lib.with_file_name("bin");
    let (a, d) = (bin.join("llvm-as"), bin.join("llvm-dis"));
    (a.exists() && d.exists()).then_some((a, d))
}

#[cfg(feature = "opt-in")]
pub fn with_tools(f: impl FnOnce(&(PathBuf, PathBuf))) {
    match tools() {
        Some(t) => f(&t),
        None => println!(
            "skipped: no llvm-as and llvm-dis beside rustc's target-libdir (rustup component add llvm-tools)"
        ),
    }
}

/// LLVM's printing of `text` (`llvm-as`, then `llvm-dis`), or `None` when
/// LLVM rejects it. Cleans up its unique `.ll` and `.bc` files before returning.
#[cfg(feature = "opt-in")]
pub fn llvm(tools: &(PathBuf, PathBuf), text: &str, tag: &str) -> Option<String> {
    let (ll, bc) = temp_pair("oracle", tag);
    std::fs::write(&ll, text).expect("the module file");
    let ok = Command::new(&tools.0)
        .arg(&ll)
        .arg("-o")
        .arg(&bc)
        .output()
        .expect("llvm-as runs");
    std::fs::remove_file(&ll).ok();
    if !ok.status.success() {
        std::fs::remove_file(&bc).ok();
        return None;
    }
    let dis = Command::new(&tools.1)
        .arg(&bc)
        .args(["-o", "-"])
        .output()
        .expect("llvm-dis runs");
    std::fs::remove_file(&bc).ok();
    Some(String::from_utf8_lossy(&dis.stdout).into_owned())
}

#[test]
fn temp_paths_and_panic_hook_guard_are_safe_across_concurrent_threads() {
    let paths: Mutex<HashSet<PathBuf>> = Mutex::new(HashSet::new());
    std::thread::scope(|s| {
        for t in 0..8 {
            let paths = &paths;
            s.spawn(recant_meter::carry(move || {
                let mut local = Vec::with_capacity(800);
                for k in 0..100 {
                    for tag in [format!("t{t}.v1/sub-{k}"), String::from("base")] {
                        let (ll, bc) = temp_pair("oracle", &tag);
                        assert_eq!(ll.extension().and_then(|e| e.to_str()), Some("ll"));
                        assert_eq!(bc.extension().and_then(|e| e.to_str()), Some("bc"));
                        let f = temp_file("swap", &tag, "ll");
                        assert_eq!(f.extension().and_then(|e| e.to_str()), Some("ll"));
                        let d = temp_dir("swaps", &tag);
                        assert_eq!(d.parent(), ll.parent());
                        local.extend([ll, bc, f, d]);
                    }
                }
                let mut all = paths.lock().expect("paths");
                for p in local {
                    assert!(all.insert(p), "duplicate temp path generated");
                }
                assert!(!SILENT_PANIC.get());
                assert_eq!(SUPPRESSED.get(), 0);
                let outer = catch_quiet(|| {
                    assert!(SILENT_PANIC.get());
                    let inner = catch_quiet(|| panic!("nested expected panic"));
                    assert!(inner.is_err());
                    assert!(SILENT_PANIC.get());
                    panic!("outer expected panic");
                });
                assert!(outer.is_err());
                assert!(!SILENT_PANIC.get());
                assert_eq!(SUPPRESSED.get(), 2);
            }));
        }
    });
    assert_eq!(paths.into_inner().expect("paths").len(), 8 * 100 * 8);

    // While the calling thread has `SILENT_PANIC` active, another thread's
    // unguarded panic must still hit the non-silent hook branch (`LOUD`).
    let sup_before = SUPPRESSED.get();
    let loud_before = LOUD.load(Ordering::Relaxed);
    let quiet = catch_quiet(|| {
        assert!(
            std::thread::spawn(recant_meter::carry(|| panic!("loud")))
                .join()
                .is_err()
        );
        assert_eq!(LOUD.load(Ordering::Relaxed) - loud_before, 1);
        panic!("quiet");
    });
    assert!(quiet.is_err());
    assert_eq!(SUPPRESSED.get() - sup_before, 1);
    assert_eq!(LOUD.load(Ordering::Relaxed) - loud_before, 1);
}
