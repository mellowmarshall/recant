//! Run an ngspice deck in batch mode and read the values it prints.

use std::cell::{Cell, RefCell};
use std::collections::BTreeMap;
use std::io::Read as _;
use std::path::Path;
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicU64, AtomicUsize, Ordering};
use std::sync::{Arc, Condvar, Mutex};
use std::time::{Duration, Instant};

static SEQ: AtomicUsize = AtomicUsize::new(0);

/// The most ngspice processes that run at the same time in one process,
/// however many tests or sweep workers call [`run`] at once (outside a
/// caller's own budget, [`admitted`]). This is a resource limit of the simulator, not a
/// serialization of the test runner. The threads inside each process are
/// set by the deck: the S2LAL transient decks set
/// [`crate::s2lal_tran::NGSPICE_THREADS`]; the other decks use the tools'
/// `spinit` default.
pub const MAX_PARALLEL: usize = 2;

/// A counting semaphore: [`Limit::acquire`] waits while `max` holders are
/// active; the returned guard releases its slot when dropped.
pub(crate) struct Limit {
    max: usize,
    active: Mutex<usize>,
    free: Condvar,
}

/// A held slot of a [`Limit`].
pub(crate) struct Slot<'a>(&'a Limit);

impl Limit {
    /// A limit of `max` concurrent holders (at least 1).
    pub(crate) const fn new(max: usize) -> Limit {
        Limit {
            max: if max == 0 { 1 } else { max },
            active: Mutex::new(0),
            free: Condvar::new(),
        }
    }

    /// Take a free slot now, or `None` if all are held.
    #[cfg(test)]
    fn try_acquire(&self) -> Option<Slot<'_>> {
        let mut active = self.active.lock().unwrap_or_else(|e| e.into_inner());
        if *active >= self.max {
            return None;
        }
        *active += 1;
        Some(Slot(self))
    }

    /// Wait for a free slot and take it.
    pub(crate) fn acquire(&self) -> Slot<'_> {
        let mut active = self.active.lock().unwrap_or_else(|e| e.into_inner());
        while *active >= self.max {
            active = self.free.wait(active).unwrap_or_else(|e| e.into_inner());
        }
        *active += 1;
        Slot(self)
    }
}

impl Drop for Slot<'_> {
    fn drop(&mut self) {
        let mut active = self.0.active.lock().unwrap_or_else(|e| e.into_inner());
        *active -= 1;
        self.0.free.notify_one();
    }
}

static NGSPICE: Limit = Limit::new(MAX_PARALLEL);

thread_local! {
    static WALL: Cell<Option<Duration>> = const { Cell::new(None) };
    static OWN: Cell<bool> = const { Cell::new(false) };
    static PEAK: Cell<u64> = const { Cell::new(0) };
    static LIVE: RefCell<Option<Arc<AtomicU64>>> = const { RefCell::new(None) };
}

/// Run `f` with every [`run`] on this thread admitted by the caller's own
/// budget instead of the shared [`MAX_PARALLEL`] slots: for runs sized
/// together from their measured memory and threads (the bank
/// co-simulation's [`crate::bank_cosim_sched`]). While a run goes, its
/// memory in use now (`VmRSS`, bytes) is kept in `live`, sampled every
/// 20 ms ([`note_live`]); 0 between runs. Returns `f`'s result and the
/// largest peak memory (`VmHWM`, bytes) of those runs (0 where `/proc` has
/// none). Runs on threads that `f` spawns take the shared slots.
pub(crate) fn admitted<R>(live: Arc<AtomicU64>, f: impl FnOnce() -> R) -> (R, u64) {
    // restores the previous state also if `f` panics
    struct Restore(bool, u64, Option<Arc<AtomicU64>>);
    impl Drop for Restore {
        fn drop(&mut self) {
            OWN.with(|p| p.set(self.0));
            PEAK.with(|p| p.set(self.1));
            LIVE.with(|l| *l.borrow_mut() = self.2.take());
        }
    }
    let _restore = Restore(
        OWN.with(|p| p.replace(true)),
        PEAK.with(|p| p.replace(0)),
        LIVE.with(|l| l.borrow_mut().replace(live)),
    );
    let r = f();
    (r, PEAK.with(Cell::get))
}

/// Keep `bytes` as the memory in use now of this thread's admitted run
/// ([`admitted`]); nothing outside one.
pub(crate) fn note_live(bytes: u64) {
    LIVE.with(|l| {
        if let Some(live) = l.borrow().as_ref() {
            live.store(bytes, Ordering::SeqCst);
        }
    });
}

/// Keep `bytes` as a peak memory of this thread's admitted run, if above
/// the one kept ([`admitted`] returns it).
pub(crate) fn note_peak(bytes: u64) {
    PEAK.with(|p| p.set(p.get().max(bytes)));
}

/// A `kB` field of a `/proc/<pid>/status` text, bytes.
fn status_kb(s: &str, field: &str) -> Option<u64> {
    let kb = s.lines().find_map(|l| l.strip_prefix(field))?;
    Some(
        kb.trim()
            .trim_end_matches("kB")
            .trim()
            .parse::<u64>()
            .ok()?
            * 1024,
    )
}

/// The memory of process `pid` and its descendants, bytes: the sums of
/// their peaks (`VmHWM`) and of their use now (`VmRSS`). A tool wrapper
/// that forks instead of exec'ing counts with the simulator it starts.
fn memory(pid: u32) -> Option<(u64, u64)> {
    let s = std::fs::read_to_string(format!("/proc/{pid}/status")).ok()?;
    let own = (status_kb(&s, "VmHWM:")?, status_kb(&s, "VmRSS:")?);
    let kids = std::fs::read_dir(format!("/proc/{pid}/task"))
        .into_iter()
        .flatten()
        .flatten()
        .filter_map(|t| std::fs::read_to_string(t.path().join("children")).ok())
        .flat_map(|c| {
            c.split_whitespace()
                .filter_map(|k| k.parse::<u32>().ok())
                .collect::<Vec<_>>()
        })
        .filter_map(memory)
        .fold((0, 0), |a, k| (a.0 + k.0, a.1 + k.1));
    let peak = own.0 + kids.0;
    Some((peak, own.1 + kids.1))
}

/// A shared slot for a [`run`] on this thread, or none if its caller
/// admits it ([`admitted`]).
fn slot() -> Option<Slot<'static>> {
    (!OWN.with(Cell::get)).then(|| NGSPICE.acquire())
}

/// The marker of the error [`run`] returns when a run passes the limit of
/// [`with_wall_limit`].
pub const TIMED_OUT: &str = "ngspice passed its wall-time limit";

/// Run `f` with every [`run`] on this thread stopped (and failing with
/// [`TIMED_OUT`]) after `limit` of wall time. ngspice can stall without an
/// error on a deck that usually takes seconds (seen on stepwise power-clock
/// decks, issue #105); outside this scope runs have no limit. The limit is
/// per thread: runs on threads that `f` spawns have none.
pub fn with_wall_limit<R>(limit: Duration, f: impl FnOnce() -> R) -> R {
    // restores the previous limit also if `f` panics
    struct Restore(Option<Duration>);
    impl Drop for Restore {
        fn drop(&mut self) {
            WALL.with(|w| w.set(self.0));
        }
    }
    let _restore = Restore(WALL.with(|w| w.replace(Some(limit))));
    f()
}

/// Wait for `child` (its pipes read on their own threads), killing it after
/// `limit`: its exit status (`None` if killed), output and peak memory
/// (bytes, the last `VmHWM` read before it exits).
fn wait(
    mut child: std::process::Child,
    limit: Option<Duration>,
) -> std::io::Result<(Option<std::process::ExitStatus>, String, u64)> {
    let pipe = |r: Option<Box<dyn std::io::Read + Send>>| {
        std::thread::spawn(recant_meter::carry(move || {
            let mut b = Vec::new();
            if let Some(mut r) = r {
                let _ = r.read_to_end(&mut b);
            }
            b
        }))
    };
    let out = pipe(child.stdout.take().map(|p| Box::new(p) as _));
    let err = pipe(child.stderr.take().map(|p| Box::new(p) as _));
    let start = Instant::now();
    let mut peak = 0;
    let status = loop {
        // read before the exit check: an exited child has no VmHWM
        if let Some((hwm, rss)) = memory(child.id()) {
            peak = peak.max(hwm);
            note_live(rss);
        }
        match child.try_wait() {
            Ok(Some(s)) => break Some(s),
            Ok(None) => {}
            Err(e) => {
                let _ = child.kill();
                let _ = child.wait();
                return Err(e);
            }
        }
        if limit.is_some_and(|l| start.elapsed() > l) {
            let _ = child.kill();
            let _ = child.wait();
            break None;
        }
        std::thread::sleep(Duration::from_millis(20));
    };
    let mut text = String::from_utf8_lossy(&out.join().unwrap_or_default()).into_owned();
    text.push_str(&String::from_utf8_lossy(&err.join().unwrap_or_default()));
    Ok((status, text, peak))
}

/// Run `deck` with `ngspice -b -n` (no initialization files from the host or
/// the home directory; `lib_dir` is `SPICE_LIB_DIR`) and return its standard
/// output and error. Fails if ngspice exits with an error status, or passes
/// the limit of [`with_wall_limit`].
pub fn run(ngspice: &Path, lib_dir: &Path, deck: &str) -> std::io::Result<String> {
    let path = std::env::temp_dir().join(format!(
        "recant-spice-{}-{}.cir",
        std::process::id(),
        SEQ.fetch_add(1, Ordering::Relaxed)
    ));
    std::fs::write(&path, deck)?;
    let slot = slot();
    let limit = WALL.with(Cell::get);
    let out = Command::new(ngspice)
        .args(["-b", "-n"])
        .arg(&path)
        .env("SPICE_LIB_DIR", lib_dir)
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .and_then(|c| match (limit, slot.is_none()) {
            // without a limit or a caller that measures, no polling
            (None, false) => c.wait_with_output().map(|o| {
                let mut text = String::from_utf8_lossy(&o.stdout).into_owned();
                text.push_str(&String::from_utf8_lossy(&o.stderr));
                (Some(o.status), text, 0)
            }),
            _ => wait(c, limit),
        });
    drop(slot);
    let _ = std::fs::remove_file(&path);
    let (status, text, peak) = out?;
    note_peak(peak);
    note_live(0);
    match status {
        None => {
            return Err(std::io::Error::other(format!(
                "{TIMED_OUT} ({limit:?}):\n{text}"
            )));
        }
        Some(s) if !s.success() => {
            return Err(std::io::Error::other(format!(
                "ngspice exited with {s}:\n{text}"
            )));
        }
        Some(_) => {}
    }
    Ok(text)
}

/// The `name = value` results in ngspice output: `.meas` lines
/// (`tphl = 1.49e-11 targ= ... trig= ...`) and `print` lines (`p0 = 2.9e-10`).
/// Names are lower-cased; the first value of a name wins.
pub fn values(output: &str) -> BTreeMap<String, f64> {
    let mut out = BTreeMap::new();
    for line in output.lines() {
        let Some((name, rest)) = line.split_once('=') else {
            continue;
        };
        let name = name.trim();
        if name.is_empty() || !name.chars().all(|c| c.is_ascii_alphanumeric() || c == '_') {
            continue;
        }
        if let Some(v) = rest
            .split_whitespace()
            .next()
            .and_then(|v| v.parse::<f64>().ok())
        {
            out.entry(name.to_ascii_lowercase()).or_insert(v);
        }
    }
    out
}

/// The columns of the tables that `print` writes for vectors with more than
/// one point (a `.dc` sweep): each table starts with a header line
/// `Index   v-sweep   name ...` and has one row per point, `index value ...`.
/// ngspice splits wide prints into several tables, each repeating the sweep
/// column; this merges them by column name (lower-cased). Fails if a column
/// has a gap in its indices or two different values at one index.
pub fn table(output: &str) -> Result<BTreeMap<String, Vec<f64>>, String> {
    let mut cols: BTreeMap<String, BTreeMap<usize, f64>> = BTreeMap::new();
    let mut header: Vec<String> = Vec::new();
    for line in output.lines() {
        let words: Vec<&str> = line.split_whitespace().collect();
        if words.first() == Some(&"Index") {
            header = words[1..].iter().map(|w| w.to_ascii_lowercase()).collect();
            continue;
        }
        let Some(index) = words.first().and_then(|w| w.parse::<usize>().ok()) else {
            continue;
        };
        if header.is_empty() || words.len() != header.len() + 1 {
            continue;
        }
        let Ok(row) = words[1..]
            .iter()
            .map(|w| w.parse::<f64>())
            .collect::<Result<Vec<f64>, _>>()
        else {
            continue;
        };
        for (name, v) in header.iter().zip(row) {
            let col = cols.entry(name.clone()).or_default();
            if let Some(old) = col.insert(index, v)
                && old != v
            {
                return Err(format!("{name}[{index}] is both {old} and {v}"));
            }
        }
    }
    cols.into_iter()
        .map(|(name, col)| {
            if col.keys().copied().ne(0..col.len()) {
                return Err(format!("{name}: rows are not 0..{}", col.len()));
            }
            Ok((name, col.into_values().collect()))
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Eight threads contend for a limit of 2: the number of holders seen at
    /// once never passes 2, and every thread gets its turn.
    #[test]
    fn limit_admits_at_most_max_holders() {
        use std::sync::atomic::AtomicUsize;
        static LIMIT: Limit = Limit::new(2);
        static NOW: AtomicUsize = AtomicUsize::new(0);
        static PEAK: AtomicUsize = AtomicUsize::new(0);
        static DONE: AtomicUsize = AtomicUsize::new(0);
        let threads: Vec<_> = (0..8)
            .map(|_| {
                std::thread::spawn(recant_meter::carry(|| {
                    for _ in 0..50 {
                        let _slot = LIMIT.acquire();
                        let n = NOW.fetch_add(1, Ordering::SeqCst) + 1;
                        PEAK.fetch_max(n, Ordering::SeqCst);
                        std::thread::yield_now();
                        NOW.fetch_sub(1, Ordering::SeqCst);
                    }
                    DONE.fetch_add(1, Ordering::SeqCst);
                }))
            })
            .collect();
        for t in threads {
            t.join().expect("thread");
        }
        assert_eq!(DONE.load(Ordering::SeqCst), 8);
        assert!(
            PEAK.load(Ordering::SeqCst) <= 2,
            "peak {}",
            PEAK.load(Ordering::SeqCst)
        );
        assert!(PEAK.load(Ordering::SeqCst) >= 1);
    }

    /// A process past its limit is killed and reported as such; one within
    /// it returns its status and output.
    #[test]
    fn wait_kills_after_the_limit() {
        let start = Instant::now();
        let c = Command::new("sleep")
            .arg("5")
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .expect("sleep");
        let (status, _, _) = wait(c, Some(Duration::from_millis(100))).expect("wait");
        assert!(status.is_none() && start.elapsed() < Duration::from_secs(4));
        let c = Command::new("echo")
            .arg("hi")
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .expect("echo");
        let (status, text, _) = wait(c, Some(Duration::from_secs(5))).expect("wait");
        assert!(status.is_some_and(|s| s.success()) && text == "hi\n");
        assert_eq!(
            with_wall_limit(Duration::from_secs(1), || WALL.with(Cell::get)),
            Some(Duration::from_secs(1))
        );
        assert_eq!(WALL.with(Cell::get), None);
        let p =
            std::panic::catch_unwind(|| with_wall_limit(Duration::from_secs(1), || panic!("x")));
        assert!(p.is_err() && WALL.with(Cell::get).is_none());
    }

    /// Deterministic: with every slot held, no further slot is free; one
    /// release frees exactly one; the runner's limit is MAX_PARALLEL.
    #[test]
    fn full_limit_refuses_until_a_release() {
        let l = Limit::new(2);
        let (a, b) = (l.acquire(), l.try_acquire().expect("second slot"));
        assert!(l.try_acquire().is_none());
        drop(a);
        let c = l.try_acquire().expect("freed slot");
        assert!(l.try_acquire().is_none());
        drop((b, c));
        assert_eq!(NGSPICE.max, MAX_PARALLEL);
    }

    /// A run admitted by its caller takes no shared slot, on its thread
    /// only, until return or a panic.
    #[test]
    fn an_admitted_run_takes_no_shared_slot() {
        assert!(slot().is_some());
        let live = Arc::new(AtomicU64::new(0));
        let ((), peak) = admitted(live.clone(), || {
            assert!(slot().is_none());
            note_live(5);
            let other = std::thread::spawn(recant_meter::carry(|| slot().is_some()));
            assert!(other.join().expect("thread"));
        });
        assert_eq!(peak, 0, "no run, no peak");
        assert_eq!(
            live.load(Ordering::SeqCst),
            5,
            "the use noted on its thread"
        );
        note_live(7);
        assert_eq!(live.load(Ordering::SeqCst), 5, "nothing noted outside");
        assert!(slot().is_some());
        assert!(std::panic::catch_unwind(|| admitted(Arc::default(), || panic!("x"))).is_err());
        assert!(slot().is_some());
    }

    /// The peak memory of a waited child is the sum of its own high-water
    /// mark and its descendants': a process of 64 MiB that forks another
    /// of 64 MiB reports at least 128 MiB.
    #[test]
    fn wait_reads_the_childs_peak_memory() {
        let kid = "b = b'x' * (64 << 20); import time; time.sleep(0.4)";
        let py = format!(
            "b = b'x' * (64 << 20); import subprocess; subprocess.run(['python3', '-c', \"{kid}\"])"
        );
        let c = Command::new("python3")
            .args(["-c", &py])
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .expect("python3");
        let (status, _, peak) = wait(c, None).expect("wait");
        assert!(status.is_some_and(|s| s.success()));
        assert!((128 << 20..1 << 30).contains(&peak), "peak {peak}");
    }

    /// A limit of 0 is treated as 1, so it can never deadlock.
    #[test]
    fn zero_limit_still_admits_one() {
        let l = Limit::new(0);
        let s = l.acquire();
        drop(s);
        let _again = l.acquire();
    }

    #[test]
    fn table_merges_split_prints() {
        // a real output (see the file's head): 18 vectors and the sweep in six tables
        let t = table(include_str!("../tests/data/tgate_rvt_ss_0v40.txt")).expect("table");
        assert_eq!(t.len(), 19);
        assert_eq!(
            t["v-sweep"],
            [0.0, 0.05, 0.1, 0.15, 0.2, 0.25, 0.3, 0.35, 0.4]
        );
        assert_eq!(t["g_t1"][4], 5.036199e-06);
        assert_eq!(t["f_t3p2"][0], 3.295811e-01);
        let clash = "Index v-sweep x\n0 0 1\nIndex v-sweep y\n0 1 2\n";
        assert_eq!(table(clash).unwrap_err(), "v-sweep[0] is both 0 and 1");
        let gap = "Index v-sweep x\n0 0 1\n2 0.2 3\n";
        assert_eq!(table(gap).unwrap_err(), "v-sweep: rows are not 0..2");
    }
}
