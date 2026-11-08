//! The host's pool of ngspice runs (issue #342): every recant process
//! admits its runs against one set of slot files under the tools
//! directory ([`crate::asap7::tools_dir`]`/ngspice-pool`), so concurrent
//! test binaries and agents share one budget of threads and memory
//! ([`crate::ngspice_budget`] decides what fits).
//!
//! **Slots.** A run waiting or running holds one of [`SLOTS`] files under
//! an exclusive `flock`, and writes its entry in it: waiting, with its
//! place in line; or running, with its estimate, its threads and its
//! ngspice process. A slot is held while its file is open, so the kernel
//! releases it when the holder closes it or dies: a process that crashes
//! leaks nothing. A slot that can be locked is free, whatever it holds.
//! Within a process every slot is opened on its own, so the threads of
//! one process take slots from each other just as processes do.
//!
//! **The pool lock.** Every read of the slots, and every entry written,
//! happens under an exclusive `flock` on the pool's `lock` file, which
//! also holds the line's counter: a run is admitted in the same lock as
//! it sees what the others hold.
//!
//! **The line.** Only the oldest waiting run of the host may start, so a
//! large run is not passed forever by small ones, and the threads of a
//! process that has just released a run (and wakes at once) do not pass
//! another process's (which looks again every [`POLL`]).

use std::fs::{File, OpenOptions, TryLockError};
use std::io::{Read as _, Seek as _, SeekFrom, Write as _};
use std::path::{Path, PathBuf};
use std::time::Duration;

/// The slots: more than the runs a host holds at once (one per thread at
/// most) and their waiting callers.
pub const SLOTS: usize = 64;

/// How often a waiting run looks at the pool again: another process's
/// release wakes no thread of this one.
pub const POLL: Duration = Duration::from_millis(100);

/// A slot's entry.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) enum Entry {
    /// A run waiting, `seq`-th in the host's line.
    Waiting { seq: u64 },
    /// A run going: its estimated peak (bytes), its threads and its
    /// ngspice process (0 between ngspice processes).
    Running {
        bytes: u64,
        threads: usize,
        child: u32,
    },
}

impl Entry {
    fn text(self) -> String {
        match self {
            Entry::Waiting { seq } => format!("waiting {seq}\n"),
            Entry::Running {
                bytes,
                threads,
                child,
            } => format!("running {bytes} {threads} {child}\n"),
        }
    }

    fn parse(s: &str) -> Option<Entry> {
        let w: Vec<&str> = s.split_whitespace().collect();
        match w[..] {
            ["waiting", seq] => Some(Entry::Waiting {
                seq: seq.parse().ok()?,
            }),
            ["running", bytes, threads, child] => Some(Entry::Running {
                bytes: bytes.parse().ok()?,
                threads: threads.parse().ok()?,
                child: child.parse().ok()?,
            }),
            _ => None,
        }
    }
}

/// What the other slots of the host hold: the running runs' estimates and
/// threads, the memory their ngspice processes use now (`VmRSS`, bytes),
/// and whether a run waiting longer than this one is in line.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub(crate) struct Others {
    pub(crate) bytes: u64,
    pub(crate) threads: usize,
    pub(crate) live: u64,
    pub(crate) ahead: bool,
}

/// A pool: its directory.
#[derive(Debug, Clone)]
pub(crate) struct Pool {
    dir: PathBuf,
}

/// A slot held by this thread, released when dropped (its file closed),
/// and its entry.
pub(crate) struct Slot {
    file: File,
    index: usize,
    entry: Entry,
}

fn open(path: &Path) -> std::io::Result<File> {
    OpenOptions::new()
        .read(true)
        .write(true)
        .create(true)
        .truncate(false)
        .open(path)
}

fn rewrite(file: &mut File, text: &str) -> std::io::Result<()> {
    file.set_len(0)?;
    file.seek(SeekFrom::Start(0))?;
    file.write_all(text.as_bytes())
}

fn read(file: &mut File) -> std::io::Result<String> {
    let mut s = String::new();
    file.seek(SeekFrom::Start(0))?;
    file.read_to_string(&mut s)?;
    Ok(s)
}

impl Pool {
    /// The pool in `dir`, made if missing (its parent must exist).
    pub(crate) fn open(dir: PathBuf) -> std::io::Result<Pool> {
        match std::fs::create_dir(&dir) {
            Err(e) if e.kind() != std::io::ErrorKind::AlreadyExists => Err(std::io::Error::other(
                format!("the ngspice pool {}: {e}", dir.display()),
            )),
            _ => Ok(Pool { dir }),
        }
    }

    fn slot_path(&self, index: usize) -> PathBuf {
        self.dir.join(format!("slot-{index:02}"))
    }

    /// Run `f` under the pool lock, with the line's counter.
    fn locked<R>(&self, f: impl FnOnce(&mut u64) -> std::io::Result<R>) -> std::io::Result<R> {
        let mut lock = open(&self.dir.join("lock"))?;
        lock.lock()?;
        let mut seq = read(&mut lock)?.trim().parse().unwrap_or(0);
        let before = seq;
        let r = f(&mut seq)?;
        if seq != before {
            rewrite(&mut lock, &format!("{seq}\n"))?;
        }
        Ok(r)
    }

    /// The entries of the slots other processes or threads hold, but
    /// `mine`.
    fn held(&self, mine: Option<usize>) -> std::io::Result<Vec<Entry>> {
        let mut out = Vec::new();
        for i in (0..SLOTS).filter(|i| Some(*i) != mine) {
            let mut f = open(&self.slot_path(i))?;
            match f.try_lock() {
                Ok(()) => {}
                Err(TryLockError::WouldBlock) => out.extend(Entry::parse(&read(&mut f)?)),
                Err(TryLockError::Error(e)) => return Err(e),
            }
        }
        Ok(out)
    }

    /// Take a free slot as the last in line, if there is one.
    fn wait(&self, seq: &mut u64) -> std::io::Result<Option<Slot>> {
        for index in 0..SLOTS {
            let mut file = open(&self.slot_path(index))?;
            match file.try_lock() {
                Ok(()) => {
                    *seq += 1;
                    let entry = Entry::Waiting { seq: *seq };
                    rewrite(&mut file, &entry.text())?;
                    return Ok(Some(Slot { file, index, entry }));
                }
                Err(TryLockError::WouldBlock) => {}
                Err(TryLockError::Error(e)) => return Err(e),
            }
        }
        Ok(None)
    }

    /// Start a run of estimated peak `bytes` and `threads` in `mine` (a
    /// slot taken in line first, if it has none) if `fits` holds of what
    /// the other slots hold, all in one pool lock. Whether it started.
    pub(crate) fn start(
        &self,
        mine: &mut Option<Slot>,
        (bytes, threads): (u64, usize),
        fits: impl FnOnce(&Others) -> bool,
    ) -> std::io::Result<bool> {
        self.locked(|seq| {
            if mine.is_none() {
                *mine = self.wait(seq)?;
            }
            let Some(slot) = mine else {
                return Ok(false);
            };
            let Entry::Waiting { seq: place } = slot.entry else {
                return Err(std::io::Error::other("a run started twice"));
            };
            let mut others = Others::default();
            for e in self.held(Some(slot.index))? {
                match e {
                    Entry::Waiting { seq } => others.ahead |= seq < place,
                    Entry::Running {
                        bytes,
                        threads,
                        child,
                    } => {
                        others.bytes += bytes;
                        others.threads += threads;
                        if child != 0 {
                            others.live += crate::ngspice::memory(child).map_or(0, |m| m.1);
                        }
                    }
                }
            }
            if others.ahead || !fits(&others) {
                return Ok(false);
            }
            slot.entry = Entry::Running {
                bytes,
                threads,
                child: 0,
            };
            rewrite(&mut slot.file, &slot.entry.text())?;
            Ok(true)
        })
    }

    /// Write `child` as the ngspice process of the run in slot `index`
    /// (0: none), so other processes see the memory it uses now.
    pub(crate) fn child(&self, index: usize, child: u32) -> std::io::Result<()> {
        self.locked(|_| {
            let mut f = open(&self.slot_path(index))?;
            if let Some(Entry::Running { bytes, threads, .. }) = Entry::parse(&read(&mut f)?) {
                let e = Entry::Running {
                    bytes,
                    threads,
                    child,
                };
                rewrite(&mut f, &e.text())?;
            }
            Ok(())
        })
    }
}

impl Slot {
    /// The slot's index.
    pub(crate) fn index(&self) -> usize {
        self.index
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn pool(name: &str) -> (Pool, PathBuf) {
        let dir = std::env::temp_dir().join(format!("recant-pool-{name}-{}", std::process::id()));
        std::fs::remove_dir_all(&dir).ok();
        (Pool::open(dir.clone()).expect("pool"), dir)
    }

    /// Entries read back as written.
    #[test]
    fn entries_read_back() {
        for e in [
            Entry::Waiting { seq: 7 },
            Entry::Running {
                bytes: 1 << 30,
                threads: 4,
                child: 99,
            },
        ] {
            assert_eq!(Entry::parse(&e.text()), Some(e));
        }
        assert_eq!(Entry::parse(""), None);
    }

    /// A run starts only first in line and where it fits; it sees the
    /// other runs' estimates and threads; a slot dropped is free again at
    /// once (its entry left behind does not count), and so is a slot
    /// whose file was closed without a drop running (a process that died).
    #[test]
    fn slots_are_held_while_open() {
        let (p, dir) = pool("held");
        let mut a = None;
        assert!(
            p.start(&mut a, (100, 4), |o| *o == Others::default())
                .expect("a")
        );
        let mut b = None;
        let mut seen = Others::default();
        let fits = |o: &Others| {
            seen = *o;
            false
        };
        assert!(!p.start(&mut b, (50, 2), fits).expect("b waits"));
        assert_eq!((seen.bytes, seen.threads, seen.ahead), (100, 4, false));
        // a later run is behind b in line, even where it fits
        let mut c = None;
        assert!(!p.start(&mut c, (1, 1), |_| true).expect("c behind b"));
        drop(a);
        assert!(p.start(&mut b, (50, 2), |o| o.bytes == 0).expect("b"));
        assert!(p.start(&mut c, (1, 1), |o| o.threads == 2).expect("c"));
        // a slot's file closed by the kernel: as a dead process's
        let Some(Slot { file, .. }) = b.take() else {
            panic!("b holds a slot")
        };
        drop(file);
        let mut d = None;
        assert!(p.start(&mut d, (1, 1), |o| o.threads == 1).expect("d"));
        std::fs::remove_dir_all(dir).ok();
    }
}
