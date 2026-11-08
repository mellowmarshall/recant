//! The host's pool of ngspice runs (issue #342): every recant process
//! admits its runs against one set of slot files under the tools
//! directory ([`crate::asap7::tools_dir`]`/ngspice-pool`), so concurrent
//! test binaries and agents share one budget of threads and memory
//! ([`crate::ngspice_budget`] decides what fits).
//!
//! **Slots.** A run waiting or running holds one of [`SLOTS`] files under
//! an exclusive `flock`, and writes its entry in it: waiting, with its
//! place in line; or running, with its estimate, its threads, its
//! process and its ngspice process. A slot is held while its file is open
//! (its open file description, shared by every copy of it), and a slot
//! that can be locked is free, whatever it holds. Within a process every
//! slot is opened on its own, so the threads of one process take slots
//! from each other just as processes do.
//!
//! **A fork.** A child that a thread forks while a slot's file is open
//! holds a copy of the file, and so the slot, until its `exec` closes it
//! (`O_CLOEXEC`; #371). So a slot released can look held for that moment,
//! and so can a free slot that a reader locks to test it ([`Pool::held`]),
//! with the entry left in it. A run then waits that window plus at most
//! one [`POLL`]. A slot never looks free while it is held, so no run starts
//! where it does not fit.
//!
//! **A process that dies.** The kernel closes its files, so a waiting run
//! leaves the line at once. A running run's ngspice has a copy of the
//! slot's file as its standard input ([`Slot::dup`]; `ngspice -b` does
//! not read it), so the slot, with its estimate and threads, stays held
//! until ngspice itself exits, also when its parent is killed and it runs
//! on (until it next writes to its closed pipe). Its memory then no
//! longer counts back in ([`Others`]): its parent is not the process
//! written in the slot.
//!
//! **Stalls.** A stopped process (SIGSTOP, Ctrl-Z) keeps its slots: as
//! the oldest waiting run, it stalls every recant process on the host
//! until it is continued or killed. A large oldest run that waits for
//! room holds back every run behind it, small or not: that is the line
//! working, so the large run is not passed forever.
//!
//! **Per user.** The pool's files are made with the process's `umask`, as
//! the tools directory they live in: the pool is per user, and another
//! user's process gets an error from its first run, not a bypass.
//!
//! **The pool lock.** Every read of the slots, and every entry written,
//! happens under an exclusive `flock` on the pool's `lock` file, which
//! also holds the line's counter: a run is admitted in the same lock as
//! it sees what the others hold. A new place in line is past both the
//! counter and every place still held, so a counter lost to a writer
//! killed mid-write gives no place twice.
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
    /// A run going: its estimated peak (bytes), its threads, the process
    /// that runs it and its ngspice process (0 between ngspice
    /// processes).
    Running {
        bytes: u64,
        threads: usize,
        holder: u32,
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
                holder,
                child,
            } => format!("running {bytes} {threads} {holder} {child}\n"),
        }
    }

    fn parse(s: &str) -> Option<Entry> {
        let w: Vec<&str> = s.split_whitespace().collect();
        match w[..] {
            ["waiting", seq] => Some(Entry::Waiting {
                seq: seq.parse().ok()?,
            }),
            ["running", bytes, threads, holder, child] => Some(Entry::Running {
                bytes: bytes.parse().ok()?,
                threads: threads.parse().ok()?,
                holder: holder.parse().ok()?,
                child: child.parse().ok()?,
            }),
            _ => None,
        }
    }
}

/// What the other slots of the host hold: the running runs' estimates and
/// threads, the memory their ngspice processes use now (`VmRSS`, bytes;
/// a process counts only while its parent is the process written in its
/// slot, so neither a reused pid nor an ngspice whose parent died counts),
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

/// A slot held by this thread, released when dropped (its file closed)
/// and every copy of its file is closed ([`Slot::dup`]), and its entry.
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

/// The memory process `child` uses now (`VmRSS` with its descendants,
/// bytes), if its parent is `holder`; else 0.
fn live(child: u32, holder: u32) -> u64 {
    let ppid = std::fs::read_to_string(format!("/proc/{child}/status"))
        .ok()
        .and_then(|s| {
            s.lines()
                .find_map(|l| l.strip_prefix("PPid:"))
                .and_then(|p| p.trim().parse::<u32>().ok())
        });
    if ppid != Some(holder) {
        return 0;
    }
    crate::ngspice::memory(child).map_or(0, |m| m.1)
}

/// What the `held` slots hold, seen by a run waiting `place`-th in line.
fn tally(held: Vec<Entry>, place: u64) -> Others {
    let mut others = Others::default();
    for e in held {
        match e {
            Entry::Waiting { seq } => others.ahead |= seq < place,
            Entry::Running {
                bytes,
                threads,
                holder,
                child,
            } => {
                others.bytes += bytes;
                others.threads += threads;
                if child != 0 {
                    others.live += live(child, holder);
                }
            }
        }
    }
    others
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

    /// The entries of every held slot (a test's view of the pool).
    #[cfg(test)]
    pub(crate) fn entries(&self) -> std::io::Result<Vec<Entry>> {
        self.locked(|_| self.held(None))
    }

    /// What every held slot holds, as [`Pool::start`] counts it, with any
    /// waiting run ahead (a test's view of the pool). It takes no slot and
    /// writes nothing, so a test can take it again ([`settled`]).
    #[cfg(test)]
    pub(crate) fn others(&self) -> std::io::Result<Others> {
        self.locked(|_| self.held(None).map(|h| tally(h, u64::MAX)))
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
            let held = self.held(mine.as_ref().map(|m| m.index))?;
            if mine.is_none() {
                for e in &held {
                    if let Entry::Waiting { seq: q } = e {
                        *seq = (*seq).max(*q);
                    }
                }
                *mine = self.wait(seq)?;
            }
            let Some(slot) = mine else {
                return Ok(false);
            };
            let Entry::Waiting { seq: place } = slot.entry else {
                return Err(std::io::Error::other("a run started twice"));
            };
            let others = tally(held, place);
            if others.ahead || !fits(&others) {
                return Ok(false);
            }
            slot.entry = Entry::Running {
                bytes,
                threads,
                holder: std::process::id(),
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
            if let Some(Entry::Running {
                bytes,
                threads,
                holder,
                ..
            }) = Entry::parse(&read(&mut f)?)
            {
                let e = Entry::Running {
                    bytes,
                    threads,
                    holder,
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

    /// A copy of the slot's file, sharing its open file description and
    /// so its lock: the slot stays held while any copy is open (ngspice's
    /// standard input, so the slot outlives a holder that dies).
    pub(crate) fn dup(&self) -> std::io::Result<File> {
        self.file.try_clone()
    }
}

/// A pool directory of a test's own, removed when dropped (a test that
/// fails leaves nothing behind).
#[cfg(test)]
pub(crate) struct TempPool(pub(crate) PathBuf);

#[cfg(test)]
impl TempPool {
    /// The pool `recant-<name>-<pid>` in the temporary directory, empty.
    pub(crate) fn new(name: &str) -> TempPool {
        let dir = std::env::temp_dir().join(format!("recant-{name}-{}", std::process::id()));
        std::fs::remove_dir_all(&dir).ok();
        TempPool(dir)
    }

    /// The pool, made.
    pub(crate) fn pool(&self) -> Pool {
        Pool::open(self.0.clone()).expect("pool")
    }
}

#[cfg(test)]
impl Drop for TempPool {
    fn drop(&mut self) {
        std::fs::remove_dir_all(&self.0).ok();
    }
}

/// The readings a test takes of a pool just after a release before it
/// fails (#371). A slot released can look held for a moment: a child that
/// another thread of the test binary forks meanwhile holds a copy of the
/// slot's file, and so its lock, until its `exec` closes it (module
/// notes, A fork).
#[cfg(test)]
const READINGS: usize = 200;

/// The reading `read` takes again, 10 ms apart, until `free` holds of it,
/// at most [`READINGS`] times; the last reading. A slot that stays held (a
/// leak) gives its held reading, and the test fails on it. A slot released
/// late, within those readings (about 2 s), passes. A reading that takes a
/// slot or writes one must not be taken again: it can overwrite the entry
/// it reads, or hide it behind its own place in line.
#[cfg(test)]
pub(crate) fn settled<T>(mut read: impl FnMut() -> T, free: impl Fn(&T) -> bool) -> T {
    let mut r = read();
    for _ in 1..READINGS {
        if free(&r) {
            break;
        }
        std::thread::sleep(Duration::from_millis(10));
        r = read();
    }
    r
}

#[cfg(test)]
mod tests {
    use super::*;

    fn seq(slot: &Option<Slot>) -> u64 {
        match slot.as_ref().map(|s| s.entry) {
            Some(Entry::Waiting { seq }) => seq,
            e => panic!("not waiting: {e:?}"),
        }
    }

    /// Entries read back as written.
    #[test]
    fn entries_read_back() {
        for e in [
            Entry::Waiting { seq: 7 },
            Entry::Running {
                bytes: 1 << 30,
                threads: 4,
                holder: 12,
                child: 99,
            },
        ] {
            assert_eq!(Entry::parse(&e.text()), Some(e));
        }
        assert_eq!(Entry::parse(""), None);
    }

    /// A run starts only first in line and where it fits; it sees the
    /// other runs' estimates and threads; a slot dropped is free again
    /// (its entry left behind does not count), and so is a slot whose file
    /// was closed without a drop running (a process that died). Each
    /// reading after a release is [`settled`].
    #[test]
    fn slots_are_held_while_open() {
        let t = TempPool::new("pool-held");
        let p = t.pool();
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
        let start = |s: &mut Option<Slot>, run, fits: fn(&Others) -> bool| {
            settled(|| p.start(s, run, fits).expect("start"), |ok| *ok)
        };
        assert!(start(&mut b, (50, 2), |o| o.bytes == 0), "b");
        assert!(start(&mut c, (1, 1), |o| o.threads == 2), "c");
        // a slot's file closed by the kernel: as a dead process's
        let Some(Slot { file, .. }) = b.take() else {
            panic!("b holds a slot")
        };
        drop(file);
        let mut d = None;
        assert!(start(&mut d, (1, 1), |o| o.threads == 1), "d");
    }

    /// The oldest waiting run's process dies (its file closed by the
    /// kernel): its place, left in the free slot, holds no one back, and
    /// the next run starts.
    #[test]
    fn a_dead_waiting_run_leaves_the_line() {
        let t = TempPool::new("pool-dead-waiting");
        let p = t.pool();
        let mut oldest = None;
        assert!(!p.start(&mut oldest, (1, 1), |_| false).expect("waits"));
        let mut next = None;
        assert!(!p.start(&mut next, (1, 1), |_| true).expect("behind"));
        let Some(Slot { file, .. }) = oldest.take() else {
            panic!("a slot")
        };
        drop(file);
        let next = settled(
            || p.start(&mut next, (1, 1), |o| !o.ahead).expect("next"),
            |ok| *ok,
        );
        assert!(next, "next");
    }

    /// A counter lost (a writer killed between truncating and writing
    /// it) gives no place twice: a new place is past every held one.
    #[test]
    fn a_lost_counter_gives_no_place_twice() {
        let t = TempPool::new("pool-counter");
        let p = t.pool();
        let (mut a, mut b, mut c) = (None, None, None);
        assert!(!p.start(&mut a, (1, 1), |_| false).expect("a"));
        assert!(!p.start(&mut b, (1, 1), |_| false).expect("b"));
        std::fs::write(t.0.join("lock"), "").expect("lost counter");
        assert!(!p.start(&mut c, (1, 1), |_| true).expect("c behind"));
        assert_eq!((seq(&a), seq(&b), seq(&c)), (1, 2, 3));
    }

    /// A copy of a slot's file (ngspice's standard input) holds the slot,
    /// with its entry, after the slot itself is dropped, until it closes.
    #[test]
    fn a_copy_of_a_slot_holds_it() {
        let t = TempPool::new("pool-copy");
        let p = t.pool();
        let mut a = None;
        assert!(p.start(&mut a, (100, 4), |_| true).expect("a"));
        let copy = a.as_ref().expect("a slot").dup().expect("dup");
        drop(a);
        let mut seen = Others::default();
        let mut b = None;
        p.start(&mut b, (1, 1), |o| {
            seen = *o;
            false
        })
        .expect("b");
        assert_eq!((seen.bytes, seen.threads), (100, 4));
        drop(copy);
        let b = settled(
            || p.start(&mut b, (1, 1), |o| o.threads == 0).expect("b"),
            |ok| *ok,
        );
        assert!(b, "b");
    }
}
