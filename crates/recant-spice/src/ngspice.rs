//! Run an ngspice deck in batch mode and read the values it prints.

use std::cell::{Cell, RefCell};
use std::collections::BTreeMap;
use std::io::Read as _;
use std::path::Path;
use std::process::{Command, Stdio};
use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::{Duration, Instant};

use crate::ngspice_budget::{BUDGET, Budget, Live, Peak};

static SEQ: AtomicUsize = AtomicUsize::new(0);

/// The OpenMP threads of a deck that sets none: the tools' `spinit`.
pub const SPINIT_THREADS: usize = 8;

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
    static LIVE: RefCell<Option<Arc<Live>>> = const { RefCell::new(None) };
}

/// Run `f` with every [`run`] on this thread admitted by its caller (the
/// bank co-simulation's [`crate::bank_cosim_sched`], which admits each
/// store run by its own estimate) instead of one by one: those runs reuse
/// the caller's share, so `f` may run several. Runs on threads that `f`
/// spawns fail at once: they would wait for the budget on their own while
/// this share is held ([`crate::ngspice_budget`], Nesting). While a run
/// goes, its memory in use now (`VmRSS`, bytes) is kept in `live`, sampled
/// every 20 ms ([`note_live`]), and its ngspice process is written in its
/// slot of the host's pool; 0 between runs. Returns `f`'s result and the
/// largest peak memory (`VmHWM`, bytes) of those runs (0 where `/proc` has
/// none).
pub(crate) fn admitted<R>(live: Arc<Live>, f: impl FnOnce() -> R) -> (R, u64) {
    // restores the previous state also if `f` panics
    struct Restore(bool, u64, Option<Arc<Live>>);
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
            live.rss.store(bytes, Ordering::SeqCst);
        }
    });
}

/// Write `pid` as the ngspice process of this thread's admitted run
/// ([`admitted`]; 0: none), for the other processes of the host's pool.
fn note_child(pid: u32) {
    LIVE.with(|l| {
        if let Some(live) = l.borrow().as_ref() {
            live.child(pid);
        }
    });
}

/// A copy of the pool slot's file of this thread's admitted run, for its
/// ngspice's standard input ([`crate::ngspice_pool`], A process that
/// dies); None outside a pooled run.
fn slot_stdin() -> std::io::Result<Option<std::fs::File>> {
    LIVE.with(|l| match l.borrow().as_ref() {
        Some(live) => live.stdin(),
        None => Ok(None),
    })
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
pub(crate) fn memory(pid: u32) -> Option<(u64, u64)> {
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

/// [`sized`], unless a caller on this thread gave its own estimate already
/// (an outer [`sized`], from a measurement of its runs): that one holds.
pub fn sized_by_default<R>(bytes: u64, f: impl FnOnce() -> R) -> R {
    match SIZE.with(Cell::get) {
        Some(_) => f(),
        None => sized(bytes, f),
    }
}

/// The OpenMP threads `deck` runs at: its `set num_threads=`, else
/// [`SPINIT_THREADS`].
pub fn threads(deck: &str) -> usize {
    deck.lines()
        .find_map(|l| l.trim().strip_prefix("set num_threads="))
        .and_then(|n| n.trim().parse().ok())
        .unwrap_or(SPINIT_THREADS)
}

/// The runs of [`run`] so far in this process that ended, and what is
/// wrong with them ([`crate::ngspice_budget`]'s audit): fewer admitted
/// than ended (a run that bypassed the budget), or a peak above its
/// estimate. Every run is counted as it ends, whichever way it went.
pub fn audit() -> (usize, Vec<String>) {
    BUDGET.audit()
}

/// Panic unless this process has made a run of [`run`] and every one so
/// far was admitted by its budget and stayed within its estimate
/// ([`audit`]): the end of every real-tool test.
pub fn assert_budget_kept() {
    let (made, bad) = audit();
    assert!(made > 0 && bad.is_empty(), "{made} runs: {bad:?}");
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
    note_child(child.id());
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
/// its estimate ([`RUN`], or [`sized`]) and its deck's [`threads`], and
/// its measured peak is recorded against it ([`audit`]). Fails if ngspice
/// exits with an error status, passes the limit of [`with_wall_limit`], or
/// would wait for the budget on a thread that holds a share of it.
pub fn run(ngspice: &Path, lib_dir: &Path, deck: &str) -> std::io::Result<String> {
    run_on(&BUDGET, ngspice, lib_dir, deck)
}

/// The live [`RefuseRuns`] guards: while any is live, [`run`] fails.
static REFUSE: AtomicUsize = AtomicUsize::new(0);

/// While it lives, every [`run`] in this process fails without starting
/// ngspice (issue #774: a test that may only read stores). Dropping the
/// last guard, on a panic too, lets runs start again ([`refuse_runs`]).
#[must_use = "runs are refused only while the guard lives"]
pub struct RefuseRuns(());

/// Refuse every [`run`] until the guard drops.
pub fn refuse_runs() -> RefuseRuns {
    REFUSE.fetch_add(1, Ordering::SeqCst);
    RefuseRuns(())
}

impl Drop for RefuseRuns {
    fn drop(&mut self) {
        REFUSE.fetch_sub(1, Ordering::SeqCst);
    }
}

/// Whether a [`RefuseRuns`] guard is live.
pub fn refusing() -> bool {
    REFUSE.load(Ordering::SeqCst) > 0
}

/// [`run`] on the budget `budget`.
fn run_on(budget: &Budget, ngspice: &Path, lib_dir: &Path, deck: &str) -> std::io::Result<String> {
    if refusing() {
        return Err(std::io::Error::other(
            "ngspice refused: a RefuseRuns guard is live",
        ));
    }
    let n = SEQ.fetch_add(1, Ordering::Relaxed);
    let path = std::env::temp_dir().join(format!("recant-spice-{}-{n}.cir", std::process::id()));
    std::fs::write(&path, deck)?;
    let limit = WALL.with(Cell::get);
    let go = || {
        let mut cmd = Command::new(ngspice);
        cmd.args(["-b", "-n"])
            .arg(&path)
            .env("SPICE_LIB_DIR", lib_dir)
            .stdout(Stdio::piped())
            .stderr(Stdio::piped());
        let out = slot_stdin()
            .and_then(|stdin| {
                if let Some(f) = stdin {
                    cmd.stdin(f);
                }
                cmd.spawn()
            })
            .and_then(|c| wait(c, limit));
        if let Ok((_, _, peak)) = &out {
            note_peak(*peak);
        }
        note_child(0);
        note_live(0);
        out
    };
    let by_caller = OWN.with(Cell::get);
    let out = if by_caller {
        Ok(go())
    } else {
        let bytes = SIZE.with(Cell::get).unwrap_or(RUN);
        budget.admit(bytes, threads(deck)).map(|share| {
            let (out, peak) = admitted(share.live.clone(), go);
            drop(share);
            budget.record(Peak {
                key: format!("ngspice-{n}"),
                measured: peak,
                estimate: bytes,
            });
            out
        })
    };
    // every run counts as it ends, outside the branch: one that skipped
    // admission is then a run ended and not admitted ([`audit`])
    budget.ended(by_caller);
    let _ = std::fs::remove_file(&path);
    let (status, text, _) = out.map_err(std::io::Error::other)??;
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
        let live = Arc::new(Live::default());
        let ((), peak) = admitted(live.clone(), || {
            assert!(own());
            note_live(5);
            let other = std::thread::spawn(recant_meter::carry(own));
            assert!(!other.join().expect("thread"));
        });
        assert_eq!(peak, 0, "no run, no peak");
        assert_eq!(
            live.rss.load(Ordering::SeqCst),
            5,
            "the use noted on its thread"
        );
        note_live(7);
        assert_eq!(live.rss.load(Ordering::SeqCst), 5, "nothing noted outside");
        assert!(!own());
        assert!(std::panic::catch_unwind(|| admitted(Arc::default(), || panic!("x"))).is_err());
        assert!(!own());
    }

    /// A run outside the bank waits for its budget, by the estimate its
    /// caller gives and its deck's threads, and its peak is recorded: on a
    /// budget of its own (room for one run, no `/proc/meminfo`), with a run
    /// held, a run (of `true`, standing in for ngspice) does not start;
    /// released, it runs, and the audit counts it, ended and admitted.
    #[test]
    fn a_run_waits_for_the_budget_and_is_recorded() {
        fn one_run() -> usize {
            SPINIT_THREADS
        }
        let b = Budget::new(one_run, || None);
        let done = AtomicUsize::new(0);
        let go = std::sync::Barrier::new(2);
        std::thread::scope(|s| {
            // spawned before the share is held: not inside it
            let r = s.spawn(recant_meter::carry(|| {
                go.wait();
                let deck = "* deck\n.control\nset num_threads=4\n.endc\n";
                let out = sized(3 << 20, || {
                    run_on(&b, "true".as_ref(), "lib".as_ref(), deck)
                });
                done.store(1, Ordering::SeqCst);
                out
            }));
            let held = b.admit(1, SPINIT_THREADS).expect("held");
            go.wait();
            std::thread::sleep(Duration::from_millis(300));
            assert_eq!(done.load(Ordering::SeqCst), 0, "ran past a full budget");
            drop(held);
            r.join().expect("run").expect("true runs");
        });
        assert_eq!(b.audit(), (1, vec![]));
        assert!(b.peaks().iter().any(|p| p.estimate == 3 << 20));
        // a caller's estimate holds over a default given inside it
        let size = || SIZE.with(Cell::get);
        assert_eq!(sized_by_default(5, size), Some(5));
        assert_eq!(sized(3, || sized_by_default(5, size)), Some(3));
        // a deck's threads: its own setting, else the tools' default
        assert_eq!(threads("set num_threads=4\n"), 4);
        assert_eq!(threads("* no setting\n"), SPINIT_THREADS);
        // the default estimate is at least 10% over the largest peak
        // measured (module notes)
        let measured: u64 = 191_076 * 1024;
        assert!(RUN >= measured * 11 / 10, "{RUN} {measured}");
    }

    /// The probe of #330's review: a thread spawned inside an admitted
    /// run calls [`run`]. Its run fails at once, instead of waiting for
    /// the share its parent holds (here the whole budget) forever.
    #[test]
    fn a_run_spawned_inside_a_share_fails_fast() {
        fn one_run() -> usize {
            SPINIT_THREADS
        }
        // leaked, so a run that hangs does not hang the test
        let b: &'static Budget = Box::leak(Box::new(Budget::new(one_run, || None)));
        let share = b.admit(1, SPINIT_THREADS).expect("held");
        let (sent, got) = std::sync::mpsc::channel();
        let ((), _) = admitted(share.live.clone(), || {
            std::thread::spawn(recant_meter::carry(move || {
                let deck = "* deck\n.control\nset num_threads=4\n.endc\n";
                let out = run_on(b, "true".as_ref(), "lib".as_ref(), deck);
                let _ = sent.send(out.map_err(|e| e.to_string()));
            }));
        });
        let out = got.recv_timeout(Duration::from_secs(10));
        drop(share);
        let err = out
            .expect("the spawned run waited for its parent's share")
            .unwrap_err();
        assert!(err.contains("nested ngspice run"), "{err}");
        assert_eq!(
            b.audit(),
            (
                1,
                vec!["1 runs ended, 0 admitted by the budget and 0 by their caller".to_string()]
            )
        );
    }

    fn written_pool() -> std::path::PathBuf {
        std::env::temp_dir().join(format!("recant-ngspice-written-{}", std::process::id()))
    }

    /// A run on a pooled share (as a store run, through [`admitted`])
    /// clears its ngspice process from its slot when it ends, so the slot
    /// names no process that a reused pid could stand for; the slot names
    /// this process as the holder.
    #[test]
    fn a_pooled_run_clears_its_process_from_its_slot() {
        use crate::ngspice_pool::{Entry, TempPool};
        fn one_run() -> usize {
            SPINIT_THREADS
        }
        let t = TempPool::new("ngspice-written");
        assert_eq!(t.0, written_pool());
        let b = Budget::pooled(one_run, || None, Some(written_pool));
        let share = b.admit(1, 4).expect("held");
        let deck = "* deck\n.control\nset num_threads=4\n.endc\n";
        let (out, _) = admitted(share.live.clone(), || {
            run_on(&b, "true".as_ref(), "lib".as_ref(), deck)
        });
        out.expect("true runs");
        let after = t.pool().entries().expect("entries");
        drop(share);
        let me = std::process::id();
        assert!(
            matches!(after[..], [Entry::Running { holder, child: 0, .. }] if holder == me),
            "{after:?}"
        );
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
