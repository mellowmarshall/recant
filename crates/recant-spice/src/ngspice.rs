//! Run an ngspice deck in batch mode and read the values it prints.

use std::cell::{Cell, RefCell};
use std::collections::BTreeMap;
use std::io::Read as _;
use std::path::Path;
use std::process::{Command, Stdio};
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, AtomicUsize, Ordering};
use std::time::{Duration, Instant};

use crate::ngspice_budget::{BUDGET, Peak};

static SEQ: AtomicUsize = AtomicUsize::new(0);

/// The runs [`run`] admitted itself ([`audit`]), counted as they end.
static MADE: AtomicUsize = AtomicUsize::new(0);

/// The estimated peak memory of a run outside the bank co-simulation,
/// bytes, unless its caller gives its own ([`sized`]): 216 MiB, 16% over
/// the largest peak measured on MSIGaming (issue #330, 2026-11-08, every
/// ngspice process's `VmHWM` polled every 50 ms): 186.6 MiB over 221 runs
/// of `tests/s2lal.rs`, `tests/lal2.rs` and `tests/clockgen.rs` on main and
/// on this change (s2lal 0.9–186.6 MiB, lal2 2.4–115.4 MiB, clockgen
/// 12.9–69.0 MiB).
pub const RUN: u64 = 216 << 20;

thread_local! {
    static SIZE: Cell<Option<u64>> = const { Cell::new(None) };
    static WALL: Cell<Option<Duration>> = const { Cell::new(None) };
    static OWN: Cell<bool> = const { Cell::new(false) };
    static PEAK: Cell<u64> = const { Cell::new(0) };
    static LIVE: RefCell<Option<Arc<AtomicU64>>> = const { RefCell::new(None) };
}

/// Run `f` with every [`run`] on this thread admitted by its caller (the
/// bank co-simulation's [`crate::bank_cosim_sched`], which admits each
/// store run by its own estimate) instead of one by one. While a run goes, its
/// memory in use now (`VmRSS`, bytes) is kept in `live`, sampled every
/// 20 ms ([`note_live`]); 0 between runs. Returns `f`'s result and the
/// largest peak memory (`VmHWM`, bytes) of those runs (0 where `/proc` has
/// none). Runs on threads that `f` spawns are admitted one by one.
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

/// Run `f` with every [`run`] on this thread admitted by the estimated
/// peak `bytes` instead of [`RUN`] (a caller whose runs are larger). The
/// estimate is per thread: runs on threads that `f` spawns have [`RUN`].
pub fn sized<R>(bytes: u64, f: impl FnOnce() -> R) -> R {
    // restores the previous estimate also if `f` panics
    struct Restore(Option<u64>);
    impl Drop for Restore {
        fn drop(&mut self) {
            SIZE.with(|w| w.set(self.0));
        }
    }
    let _restore = Restore(SIZE.with(|w| w.replace(Some(bytes))));
    f()
}

/// The runs [`run`] admitted itself so far in this process, and what is
/// wrong with them: fewer peaks recorded than runs (a run the budget did
/// not admit), or a peak above its estimate. Peaks are recorded before a
/// run counts, so runs still going on other threads do not fail it.
pub fn audit() -> (usize, Vec<String>) {
    let made = MADE.load(Ordering::SeqCst);
    let peaks = BUDGET.peaks();
    let mut bad = Vec::new();
    if peaks.len() < made {
        bad.push(format!(
            "{made} runs made, {} admitted and measured",
            peaks.len()
        ));
    }
    for p in peaks.iter().filter(|p| p.measured > p.estimate) {
        bad.push(format!(
            "{}: peak {} bytes over its estimate {}",
            p.key, p.measured, p.estimate
        ));
    }
    (made, bad)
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
/// output and error. Unless its caller admits it ([`admitted`]), the run
/// waits for the process's ngspice budget ([`crate::ngspice_budget`]) by
/// its estimate ([`RUN`], or [`sized`]), and its measured peak is recorded
/// against it ([`audit`]). Fails if ngspice exits with an error status, or
/// passes the limit of [`with_wall_limit`].
pub fn run(ngspice: &Path, lib_dir: &Path, deck: &str) -> std::io::Result<String> {
    let n = SEQ.fetch_add(1, Ordering::Relaxed);
    let path = std::env::temp_dir().join(format!("recant-spice-{}-{n}.cir", std::process::id()));
    std::fs::write(&path, deck)?;
    let limit = WALL.with(Cell::get);
    let go = || {
        let out = Command::new(ngspice)
            .args(["-b", "-n"])
            .arg(&path)
            .env("SPICE_LIB_DIR", lib_dir)
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .and_then(|c| wait(c, limit));
        if let Ok((_, _, peak)) = &out {
            note_peak(*peak);
        }
        note_live(0);
        out
    };
    let out = if OWN.with(Cell::get) {
        go()
    } else {
        let bytes = SIZE.with(Cell::get).unwrap_or(RUN);
        let share = BUDGET.admit(bytes);
        let (out, peak) = admitted(share.live.clone(), go);
        drop(share);
        BUDGET.record(Peak {
            key: format!("ngspice-{n}"),
            measured: peak,
            estimate: bytes,
        });
        MADE.fetch_add(1, Ordering::SeqCst);
        out
    };
    let _ = std::fs::remove_file(&path);
    let (status, text, _) = out?;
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
    use crate::s2lal_tran::NGSPICE_THREADS;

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

    /// A run admitted by its caller is not admitted again, on its thread
    /// only, until return or a panic.
    #[test]
    fn an_admitted_run_is_not_admitted_again() {
        let own = || OWN.with(Cell::get);
        assert!(!own());
        let live = Arc::new(AtomicU64::new(0));
        let ((), peak) = admitted(live.clone(), || {
            assert!(own());
            note_live(5);
            let other = std::thread::spawn(recant_meter::carry(own));
            assert!(!other.join().expect("thread"));
        });
        assert_eq!(peak, 0, "no run, no peak");
        assert_eq!(
            live.load(Ordering::SeqCst),
            5,
            "the use noted on its thread"
        );
        note_live(7);
        assert_eq!(live.load(Ordering::SeqCst), 5, "nothing noted outside");
        assert!(!own());
        assert!(std::panic::catch_unwind(|| admitted(Arc::default(), || panic!("x"))).is_err());
        assert!(!own());
    }

    /// A run outside the bank waits for the process's budget, by the
    /// estimate its caller gives, and its peak is recorded: with every
    /// thread of the budget held, a run (of `true`, standing in for
    /// ngspice) does not start; released, it runs, and the audit counts
    /// it with its estimate.
    #[test]
    fn a_run_waits_for_the_budget_and_is_recorded() {
        let cores = std::thread::available_parallelism()
            .map_or(1, |n| n.get())
            .max(NGSPICE_THREADS);
        let held: Vec<_> = (0..cores / NGSPICE_THREADS)
            .map(|_| BUDGET.admit(1))
            .collect();
        let done = AtomicUsize::new(0);
        std::thread::scope(|s| {
            let r = s.spawn(recant_meter::carry(|| {
                let out = sized(3 << 20, || run("true".as_ref(), "lib".as_ref(), "* deck\n"));
                done.store(1, Ordering::SeqCst);
                out
            }));
            std::thread::sleep(Duration::from_millis(300));
            assert_eq!(done.load(Ordering::SeqCst), 0, "ran past a full budget");
            drop(held);
            r.join().expect("run").expect("true runs");
        });
        let (made, bad) = audit();
        assert!(made >= 1 && bad.is_empty(), "{made} {bad:?}");
        assert!(BUDGET.peaks().iter().any(|p| p.estimate == 3 << 20));
        // the default estimate is at least 10% over the largest peak
        // measured (module notes)
        let measured: u64 = 191_076 * 1024;
        assert!(RUN >= measured * 11 / 10, "{RUN} {measured}");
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
