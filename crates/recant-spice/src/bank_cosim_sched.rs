//! The scheduler of the bank co-simulation's ngspice runs (issue #326):
//! every run a call needs goes through the run store
//! ([`crate::bank_cosim_wire`]) at once, admitted by a budget of memory and
//! threads shared by the whole process, each stored as it ends.
//!
//! **The budget.** ngspice keeps every node's vector in memory, so a run's
//! peak grows with its simulated cycles and its banked rails. Measured on
//! MSIGaming (2026-11-07, `/usr/bin/time -v`), peak per simulated cycle:
//!
//! | run | cycles | peak | per cycle | estimate |
//! |---|---|---|---|---|
//! | block (both picks) | 17 | 253–254 MiB | 15.0 MiB | 17 MiB |
//! | one banked rail, open loop | 7 | 590 MiB | 84.3 MiB | 94 MiB |
//! | one banked rail, closed loop | 21 | 1777 MiB | 84.6 MiB | 94 MiB |
//! | eight banked rails, 10 MHz / 1 MHz | 7 | 782 / 777 MiB | 111.7 / 111.0 MiB | 129 MiB |
//!
//! (the eight-rail peaks at 4 threads; at 2 threads 693 / 776 MiB). Each
//! estimate is 11–16% over its measured peak. The real-tool bank tests
//! measure every run they make ([`check`]) and fail one outside its estimate.
//!
//! A run is admitted while the estimates of the runs it joins stay within
//! the budget ([`limit`]: [`MEMORY`], and what the host has available less
//! [`RESERVE`]) and their threads within the host's cores (each run holds
//! [`crate::s2lal_tran::NGSPICE_THREADS`]); a run larger than the budget
//! runs alone.
//!
//! **Speed-up** (MSIGaming, the real-tool tests on an empty store, other
//! agents' load 5–19; wall time, for information only):
//! `tests/bank_phases.rs` 906.8 s before #326 and 672.9 s with this
//! scheduler (1.35×); `tests/bank_loop.rs` 1616.9 s and 1098.0 s (1.47×);
//! together 2523.7 s and 1770.9 s (1.43×; 1863.6 s on a second run). The
//! gain is the overlap: no batch of two that waits for its slowest run,
//! both picks at once, the open and closed loop at once. The four threads
//! (was two) are about even with two when the host is full (slower for the
//! block runs: 226 s against 206 s for all eight), and 1.66× faster for
//! one run alone. Every stored run is the same, byte for byte, and so is
//! every printed number. The host's peak was 6.4 and 6.7 GB on the two
//! runs.

use crate::bank_cosim_wire as wire;
use crate::energy::Table;
use crate::lal2_chain_run::Outcome;
use crate::ngspice;
use crate::s2lal_tran::NGSPICE_THREADS;
use std::cell::RefCell;
use std::collections::BTreeSet;
use std::path::Path;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Condvar, Mutex};

const MIB: u64 = 1 << 20;

/// The most memory the co-simulation runs of one process may hold at
/// once by their estimates, bytes. It is 6 GiB so that three closed-loop
/// runs of 20 waves fit (3 × 1974 MiB estimated). Their measured peaks are
/// 3 × 1777 MiB = 5.2 GiB; the rest of MSIGaming used 2.4–2.6 GiB during the
/// #326 runs, so the host stays near the 8 GB it may use. Outside this
/// budget, the test process holds the decoded waveforms of the runs it
/// analyses: 0.9–2.25 GiB in the re-review's `bank_loop` run. The budget
/// sees that through `MemAvailable` ([`limit`]).
pub const MEMORY: u64 = 6144 * MIB;

/// The memory an admission leaves available, bytes: the budget is at most
/// `/proc/meminfo`'s `MemAvailable` less this. It covers what grows after
/// an admission without being counted in it: the test process's decoded
/// waveforms (up to 2.25 GiB, arriving as runs end) and other agents'
/// growth until the next admission. What remains is left to the kernel's
/// page cache, so that nothing swaps.
pub const RESERVE: u64 = 2048 * MIB;

/// A block run's peak per simulated cycle, bytes (measured 15.0 MiB).
pub const BLOCK_CYCLE: u64 = 17 * MIB;

/// A co-simulation run's peak per simulated cycle, bytes, before its
/// banked rails ([`RAIL_CYCLE`] each): one rail 94 MiB (measured 84.3 and
/// 84.6), eight rails 129 MiB (measured up to 111.7).
pub const COSIM_CYCLE: u64 = 89 * MIB;

/// A banked rail's share of a co-simulation run's peak per simulated
/// cycle, bytes.
pub const RAIL_CYCLE: u64 = 5 * MIB;

/// One run: its store key, its chain's checked units, the waveform
/// columns the analysis reads, its estimated peak memory, the run.
pub(crate) struct Job<'a> {
    pub(crate) key: String,
    pub(crate) names: Vec<String>,
    pub(crate) cols: Vec<String>,
    pub(crate) bytes: u64,
    pub(crate) run: Box<dyn FnOnce() -> Result<(Outcome, Table), String> + Send + 'a>,
}

/// A run made, its measured peak memory and its estimate (bytes).
#[derive(Debug, Clone, PartialEq)]
pub struct Peak {
    /// The store key.
    pub key: String,
    /// The peak, sampled from ngspice's `VmHWM`.
    pub measured: u64,
    /// The estimate it was admitted by.
    pub estimate: u64,
}

/// The process's scheduler.
static SCHED: Sched = Sched::new(host_cores, mem_available, wire::save);

/// Run `jobs` through the run store `dir` with the process's scheduler
/// ([`Sched::through`]).
pub(crate) fn through(dir: &Path, jobs: Vec<Job<'_>>) -> Result<Vec<(Outcome, Table)>, String> {
    SCHED.through(dir, jobs)
}

/// The keys of the runs a test made itself: not read from the store, not
/// waited for while another thread made them. Shared by the threads of
/// one test ([`recording`]).
#[derive(Debug, Clone, Default)]
pub struct Ledger(Arc<Mutex<Vec<String>>>);

impl Ledger {
    fn keys(&self) -> Vec<String> {
        self.0.lock().unwrap_or_else(|e| e.into_inner()).clone()
    }

    fn add(&self, key: &str) {
        self.0
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .push(key.to_string());
    }
}

thread_local! {
    static LEDGER: RefCell<Option<Ledger>> = const { RefCell::new(None) };
}

/// Run `f` with every run that a scheduler call on this thread makes
/// written into `ledger` (as it starts). A test passes its ledger to each
/// thread it spawns.
pub fn recording<R>(ledger: &Ledger, f: impl FnOnce() -> R) -> R {
    // restores the previous ledger also if `f` panics
    struct Restore(Option<Ledger>);
    impl Drop for Restore {
        fn drop(&mut self) {
            LEDGER.with(|l| *l.borrow_mut() = self.0.take());
        }
    }
    let _restore = Restore(LEDGER.with(|l| l.borrow_mut().replace(ledger.clone())));
    f()
}

/// The runs of `ledger` with their measured peaks, and what is wrong with
/// them: a run without a recorded peak, or a peak above its estimate or
/// below half of it (a measurement that failed, or an estimate far off).
/// Only the ledger's own runs count, so another test's runs still going in
/// the same process do not.
pub fn check(ledger: &Ledger) -> (Vec<Peak>, Vec<String>) {
    SCHED.check(ledger)
}

/// What the admitted runs hold: estimated bytes, threads.
#[derive(Debug, Clone, Copy, PartialEq)]
struct Held {
    bytes: u64,
    threads: usize,
}

/// What a scheduler's run threads share: the keys being made, the budget
/// held, each held run's memory in use now, the memory available when the
/// first held run was admitted, the threads waiting, the peaks of the
/// runs made. It holds no run's result, so no work escapes a test's
/// account (as [`crate::ngspice`]'s slots).
struct State {
    making: BTreeSet<String>,
    held: Held,
    live: Vec<Arc<AtomicU64>>,
    since: u64,
    waiting: usize,
    peaks: Vec<Peak>,
}

/// The [`State`] and its change.
struct Gate {
    state: Mutex<State>,
    changed: Condvar,
}

impl Gate {
    /// Wait until `ready` holds of the state, then change it by `f`.
    fn when<R>(&self, ready: impl Fn(&State) -> bool, f: impl FnOnce(&mut State) -> R) -> R {
        let mut s = self.state.lock().unwrap_or_else(|e| e.into_inner());
        while !ready(&s) {
            s.waiting += 1;
            s = self.changed.wait(s).unwrap_or_else(|e| e.into_inner());
            s.waiting -= 1;
        }
        f(&mut s)
    }

    /// Change the state by `f`, and wake every waiter.
    fn change(&self, f: impl FnOnce(&mut State)) {
        f(&mut self.state.lock().unwrap_or_else(|e| e.into_inner()));
        self.changed.notify_all();
    }
}

/// A scheduler: its shared state, and what it reads of the host (cores,
/// available memory) and how it stores a run (passed in, so a test owns
/// its budget and can slow its store).
pub(crate) struct Sched {
    gate: Gate,
    cores: fn() -> usize,
    available: fn() -> Option<u64>,
    save: fn(&Path, &[u8]) -> Result<(), String>,
}

/// The host's threads, at least one run's.
fn host_cores() -> usize {
    std::thread::available_parallelism()
        .map_or(1, |n| n.get())
        .max(NGSPICE_THREADS)
}

/// `MemAvailable` of `/proc/meminfo`, bytes (`None` where there is none).
fn mem_available() -> Option<u64> {
    let s = std::fs::read_to_string("/proc/meminfo").ok()?;
    let kb = s.lines().find_map(|l| l.strip_prefix("MemAvailable:"))?;
    Some(
        kb.trim()
            .trim_end_matches("kB")
            .trim()
            .parse::<u64>()
            .ok()?
            * 1024,
    )
}

/// The memory budget, bytes: [`MEMORY`], and at most [`RESERVE`] less
/// than both what was available when the first held run was admitted
/// (`since`) and what is available `now` plus what the held runs use now
/// (`live`, their `VmRSS`). The held runs' own growth then moves `now` and
/// `live` alike and is not counted twice; anything else that takes memory
/// meanwhile (other processes, the test's own waveforms) lowers the
/// budget at once.
pub fn limit(now: u64, since: u64, live: u64) -> u64 {
    MEMORY
        .min(since.saturating_sub(RESERVE))
        .min((now + live).saturating_sub(RESERVE))
}

/// Whether a run of estimated peak `bytes` may join `held` within the
/// memory budget `budget` on a host of `cores`: nothing held, or both
/// budgets kept.
fn fits(held: Held, bytes: u64, cores: usize, budget: u64) -> bool {
    held.threads == 0 || (held.bytes + bytes <= budget && held.threads + NGSPICE_THREADS <= cores)
}

/// A key claimed by a run thread: released when dropped, so a waiting
/// thread wakes only after [`Claim::store`] has saved (or the run failed
/// or panicked).
struct Claim<'a> {
    sched: &'a Sched,
    key: &'a str,
}

impl Claim<'_> {
    /// Save `bytes` at `path`, then release the key.
    fn store(self, path: &Path, bytes: &[u8]) -> Result<(), String> {
        (self.sched.save)(path, bytes)
    }
}

impl Drop for Claim<'_> {
    fn drop(&mut self) {
        self.sched.gate.change(|s| {
            s.making.remove(self.key);
        });
    }
}

/// An admitted run's share of the budget and its memory in use now,
/// returned when dropped.
struct Share<'a> {
    sched: &'a Sched,
    bytes: u64,
    live: Arc<AtomicU64>,
}

impl Drop for Share<'_> {
    fn drop(&mut self) {
        self.sched.gate.change(|s| {
            s.held.bytes -= self.bytes;
            s.held.threads -= NGSPICE_THREADS;
            s.live.retain(|l| !Arc::ptr_eq(l, &self.live));
        });
    }
}

impl Sched {
    /// A scheduler with nothing held, reading the host's threads and
    /// available memory by `cores` and `available`, storing by `save`.
    pub(crate) const fn new(
        cores: fn() -> usize,
        available: fn() -> Option<u64>,
        save: fn(&Path, &[u8]) -> Result<(), String>,
    ) -> Sched {
        Sched {
            gate: Gate {
                state: Mutex::new(State {
                    making: BTreeSet::new(),
                    held: Held {
                        bytes: 0,
                        threads: 0,
                    },
                    live: Vec::new(),
                    since: 0,
                    waiting: 0,
                    peaks: Vec::new(),
                }),
                changed: Condvar::new(),
            },
            cores,
            available,
            save,
        }
    }

    /// Run `jobs` through the run store `dir`, every missing run at once,
    /// admitted by the budget, each stored as it ends: a stopped test
    /// resumes from there. A run that another thread is making (same key)
    /// is waited for and read from the store, not run twice. The analysis
    /// runs on what comes back, stored or new; the first failed run fails
    /// the call, once every other run has ended.
    pub(crate) fn through(
        &self,
        dir: &Path,
        jobs: Vec<Job<'_>>,
    ) -> Result<Vec<(Outcome, Table)>, String> {
        let ledger = LEDGER.with(|l| l.borrow().clone());
        let ledger = ledger.as_ref();
        let done: Vec<Result<(Outcome, Table), String>> = std::thread::scope(|s| {
            let hs: Vec<_> = jobs
                .into_iter()
                .map(|j| s.spawn(recant_meter::carry(move || self.one(dir, j, ledger))))
                .collect();
            hs.into_iter()
                .map(|h| h.join().expect("a run thread"))
                .collect()
        });
        done.into_iter().collect()
    }

    /// Every run made, with its measured peak (0 where it could not be
    /// measured).
    fn peaks(&self) -> Vec<Peak> {
        self.gate.when(|_| true, |s| s.peaks.clone())
    }

    /// [`check`] on this scheduler.
    fn check(&self, ledger: &Ledger) -> (Vec<Peak>, Vec<String>) {
        let keys = ledger.keys();
        let mine: Vec<Peak> = self
            .peaks()
            .into_iter()
            .filter(|p| keys.contains(&p.key))
            .collect();
        let mut bad = Vec::new();
        if mine.len() != keys.len() {
            bad.push(format!(
                "{} runs made, {} peaks recorded",
                keys.len(),
                mine.len()
            ));
        }
        for p in &mine {
            if p.measured > p.estimate || 2 * p.measured < p.estimate {
                bad.push(format!(
                    "{}: peak {} bytes outside its estimate {}",
                    p.key, p.measured, p.estimate
                ));
            }
        }
        (mine, bad)
    }

    /// Job `j` through the store `dir`: the stored run, or the run made
    /// (admitted by the budget, written into `ledger` as it starts),
    /// stored and read back.
    fn one(
        &self,
        dir: &Path,
        j: Job<'_>,
        ledger: Option<&Ledger>,
    ) -> Result<(Outcome, Table), String> {
        let path = dir.join(format!("{}.bin", j.key));
        // claim the key, waiting while another thread makes it; the store
        // is read outside the lock, under the claim
        self.gate.when(
            |s| !s.making.contains(&j.key),
            |s| s.making.insert(j.key.clone()),
        );
        let claim = Claim {
            sched: self,
            key: &j.key,
        };
        // a stored run without every column this job reads is a miss
        let stored =
            wire::load(&path, &j.names).filter(|(_, t)| j.cols.iter().all(|c| t.contains_key(c)));
        if let Some(hit) = stored {
            return Ok(hit);
        }
        let (made, peak) = {
            let share = self.admit(j.bytes);
            if let Some(l) = ledger {
                l.add(&j.key);
            }
            ngspice::admitted(share.live.clone(), j.run)
        };
        let (o, tab) = made?;
        // every run made, measured or not (0): a test can tell
        let p = Peak {
            key: j.key.clone(),
            measured: peak,
            estimate: j.bytes,
        };
        self.gate.change(|s| s.peaks.push(p));
        let bytes = wire::encode(&o, &tab, &j.cols)?;
        // the whole parsed waveform goes before the stored columns are read
        drop(tab);
        claim.store(&path, &bytes)?;
        // the analysis reads what the store holds, new or stored, so a
        // drive built from it (and the deck it goes into) is the same
        wire::decode(&bytes, &j.names).ok_or_else(|| format!("{}: unreadable", path.display()))
    }

    /// The memory budget for the state `s`, available memory read now.
    fn budget(&self, s: &State) -> u64 {
        match (self.available)() {
            None => MEMORY,
            Some(now) if s.held.threads == 0 => limit(now, now, 0),
            Some(now) => limit(
                now,
                s.since,
                s.live.iter().map(|l| l.load(Ordering::SeqCst)).sum(),
            ),
        }
    }

    /// Wait until a run of estimated peak `bytes` fits, and take its share.
    fn admit(&self, bytes: u64) -> Share<'_> {
        let cores = (self.cores)();
        let live = self.gate.when(
            |s| fits(s.held, bytes, cores, self.budget(s)),
            |s| {
                if s.held.threads == 0 {
                    s.since = (self.available)().unwrap_or(MEMORY + RESERVE);
                }
                s.held.bytes += bytes;
                s.held.threads += NGSPICE_THREADS;
                let live = Arc::new(AtomicU64::new(0));
                s.live.push(live.clone());
                live
            },
        );
        Share {
            sched: self,
            bytes,
            live,
        }
    }
}

/// The estimated peak of a block run over `cycles` simulated cycles.
pub fn block_peak(cycles: usize) -> u64 {
    cycles as u64 * BLOCK_CYCLE
}

/// The estimated peak of a co-simulation run with `rails` banked rails
/// over `cycles` simulated cycles.
pub fn cosim_peak(rails: usize, cycles: usize) -> u64 {
    cycles as u64 * (COSIM_CYCLE + rails as u64 * RAIL_CYCLE)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::energy::Flow;
    use crate::lal2_chain_run::{CycleEnergy, Unit};
    use std::sync::atomic::{AtomicUsize, Ordering};
    use std::time::{Duration, Instant};

    /// Removed on drop, so a failed test leaves nothing behind.
    struct Dir(std::path::PathBuf);
    impl Drop for Dir {
        fn drop(&mut self) {
            std::fs::remove_dir_all(&self.0).ok();
        }
    }

    fn dir(name: &str) -> Dir {
        let d = Dir(std::env::temp_dir().join(format!("recant-{name}-{}", std::process::id())));
        std::fs::create_dir_all(&d.0).expect("dir");
        d
    }

    /// Room for six runs.
    fn six_runs() -> usize {
        6 * NGSPICE_THREADS
    }

    /// No `/proc/meminfo`: the budget is [`MEMORY`].
    fn no_meminfo() -> Option<u64> {
        None
    }

    /// Half of [`MEMORY`] available beyond the reserve.
    fn half_free() -> Option<u64> {
        Some(MEMORY / 2 + RESERVE)
    }

    /// A store that takes 300 ms to save.
    fn slow_save(p: &Path, b: &[u8]) -> Result<(), String> {
        std::thread::sleep(Duration::from_millis(300));
        wire::save(p, b)
    }

    fn outcome(points: usize) -> Outcome {
        Outcome {
            cycles: 1,
            clocks: Flow::default(),
            clamps: Flow::default(),
            gated: Flow::default(),
            supply: Flow::default(),
            extra: Flow::default(),
            loads: 0.0,
            start: 0.0,
            points,
            units: vec![(
                "g_".into(),
                Unit {
                    track: 0.0,
                    swing: 0.0,
                    rule: 0.0,
                    energy: 0.0,
                    by_cycle: vec![[0.0, 0.0]],
                },
            )],
            by_cycle: vec![CycleEnergy::default()],
        }
    }

    /// The runs in flight now and arrived so far, the most seen at once,
    /// and the runs made.
    #[derive(Default)]
    struct Seen {
        now: Mutex<(usize, usize)>,
        more: Condvar,
        peak: AtomicUsize,
        made: AtomicUsize,
    }

    /// The result of job `n`.
    fn result(n: usize) -> (Outcome, Table) {
        let mut tab = Table::new();
        tab.insert("time".into(), vec![0.0, n as f64]);
        tab.insert("v(x)".into(), vec![n as f64, 0.5]);
        (outcome(n), tab)
    }

    /// Job `n` under key `key` of estimated peak `bytes` running `run`.
    fn job_with<'a>(
        key: &str,
        bytes: u64,
        run: impl FnOnce() -> Result<(Outcome, Table), String> + Send + 'a,
    ) -> Job<'a> {
        Job {
            key: key.to_string(),
            names: vec!["g_".into()],
            cols: vec!["time".into(), "v(x)".into()],
            bytes,
            run: Box::new(run),
        }
    }

    /// Job `n` under key `key` of estimated peak `bytes`: it waits (up to
    /// `wait` ms) until `all` runs have started, and returns `n` in its
    /// outcome and waveform.
    fn job<'a>(
        key: &str,
        n: usize,
        bytes: u64,
        (all, wait): (usize, u64),
        seen: &'a Seen,
    ) -> Job<'a> {
        job_with(key, bytes, move || {
            seen.made.fetch_add(1, Ordering::SeqCst);
            let end = Instant::now() + Duration::from_millis(wait);
            let mut now = seen.now.lock().unwrap();
            now.0 += 1;
            now.1 += 1;
            seen.peak.fetch_max(now.0, Ordering::SeqCst);
            seen.more.notify_all();
            while now.1 < all && Instant::now() < end {
                now = seen
                    .more
                    .wait_timeout(now, Duration::from_millis(20))
                    .unwrap()
                    .0;
            }
            now.0 -= 1;
            drop(now);
            Ok(result(n))
        })
    }

    /// Every run comes back in its job's place, the missing ones all in
    /// flight at once and each stored; a job whose key another thread is
    /// making is read from the store, not run again; a second pass runs
    /// nothing.
    #[test]
    fn every_run_comes_back_in_place_all_at_once() {
        let d = dir("through");
        let sched = Sched::new(six_runs, no_meminfo, wire::save);
        let seen = Seen::default();
        let all = 6;
        let key = |n: usize| format!("run-{n}");
        let jobs = || {
            let mut j: Vec<Job> = (0..all)
                .map(|n| job(&key(n), n, MIB, (all, 5000), &seen))
                .collect();
            // the same run as job 0, wanted again
            j.push(job(&key(0), 0, MIB, (all, 5000), &seen));
            j
        };
        let check = |got: Vec<(Outcome, Table)>| {
            let want: Vec<usize> = (0..all).chain([0]).collect();
            let back: Vec<usize> = got.iter().map(|(o, _)| o.points).collect();
            assert_eq!(back, want);
            for ((_, tab), n) in got.iter().zip(&want) {
                assert_eq!(tab["v(x)"], [*n as f64, 0.5]);
            }
        };
        check(sched.through(&d.0, jobs()).expect("runs"));
        assert_eq!(seen.made.load(Ordering::SeqCst), all, "each run made once");
        assert_eq!(
            seen.peak.load(Ordering::SeqCst),
            all,
            "all in flight at once"
        );
        for n in 0..all {
            assert!(d.0.join(format!("{}.bin", key(n))).is_file(), "run {n}");
        }
        check(sched.through(&d.0, jobs()).expect("stored"));
        assert_eq!(
            seen.made.load(Ordering::SeqCst),
            all,
            "the second pass reads the store"
        );
    }

    /// Runs whose estimates do not fit the memory budget together run one
    /// at a time.
    #[test]
    fn runs_past_the_memory_budget_wait() {
        let d = dir("through-mem");
        let sched = Sched::new(six_runs, no_meminfo, wire::save);
        let seen = Seen::default();
        // each waits for a second that does not come in, until its deadline
        let jobs = (0..2)
            .map(|n| job(&format!("run-{n}"), n, MEMORY / 2 + MIB, (2, 500), &seen))
            .collect();
        assert_eq!(sched.through(&d.0, jobs).expect("runs").len(), 2);
        assert_eq!(seen.peak.load(Ordering::SeqCst), 1);
    }

    /// The budget is at most what the host has available less the
    /// reserve: with half of [`MEMORY`] free, two runs of a third of it
    /// run one at a time; without `/proc/meminfo`, together.
    #[test]
    fn the_budget_follows_available_memory() {
        let (m, r) = (MEMORY, RESERVE);
        assert_eq!(limit(m + r + 1, m + r + 1, 0), m);
        assert_eq!(limit(m / 2 + r, m + r, 0), m / 2);
        assert_eq!(limit(m + r, m / 2 + r, 0), m / 2);
        // what the held runs use now counts back in: their own use is not
        // counted twice
        assert_eq!(limit(m / 4 + r, m + r, m / 2), m / 4 + m / 2);
        assert_eq!(limit(0, 0, 0), 0);
        for (free, alone) in [(half_free as fn() -> Option<u64>, 1), (no_meminfo, 2)] {
            let d = dir(&format!("through-free-{alone}"));
            let sched = Sched::new(six_runs, free, wire::save);
            let seen = Seen::default();
            let jobs = (0..2)
                .map(|n| job(&format!("run-{n}"), n, MEMORY / 3, (2, 500), &seen))
                .collect();
            assert_eq!(sched.through(&d.0, jobs).expect("runs").len(), 2);
            assert_eq!(seen.peak.load(Ordering::SeqCst), alone);
        }
    }

    /// A thread waiting for a run another thread makes wakes only once the
    /// run is stored: it reads it, and does not make it again (the store
    /// is slowed to 300 ms).
    #[test]
    fn a_waiting_reader_finds_the_run_stored() {
        let d = dir("through-race");
        let sched = Sched::new(six_runs, no_meminfo, slow_save);
        let made = AtomicUsize::new(0);
        let (sched, made) = (&sched, &made);
        // whichever claims the key first makes it, once the other waits
        let wanted = || {
            job_with("run", MIB, move || {
                made.fetch_add(1, Ordering::SeqCst);
                let end = Instant::now() + Duration::from_secs(5);
                while sched.gate.when(|_| true, |s| s.waiting) == 0 && Instant::now() < end {
                    std::thread::sleep(Duration::from_millis(5));
                }
                Ok(result(7))
            })
        };
        let got = sched.through(&d.0, vec![wanted(), wanted()]).expect("runs");
        assert_eq!(made.load(Ordering::SeqCst), 1, "made once, then read");
        assert!(got.iter().all(|(o, _)| o.points == 7));
    }

    /// A fake host: memory available, and whether the first run is in
    /// flight, has taken its memory, and saw the second start.
    #[derive(Default)]
    struct Host {
        free: AtomicU64,
        first: AtomicUsize,
        used: AtomicUsize,
        overlap: AtomicUsize,
    }

    static GROWS: Host = Host::new();
    static TAKEN: Host = Host::new();

    impl Host {
        const fn new() -> Host {
            Host {
                free: AtomicU64::new(0),
                first: AtomicUsize::new(0),
                used: AtomicUsize::new(0),
                overlap: AtomicUsize::new(0),
            }
        }
    }

    fn grows_free() -> Option<u64> {
        Some(GROWS.free.load(Ordering::SeqCst))
    }

    fn taken_free() -> Option<u64> {
        Some(TAKEN.free.load(Ordering::SeqCst))
    }

    /// On `host` with [`MEMORY`] free beyond the reserve, a first run of
    /// half the budget takes `uses` (its `VmRSS`), and something else on
    /// the host takes `others`; then a second run of half the budget
    /// comes. Whether the second ran while the first was in flight.
    fn second_runs_alongside(
        host: &'static Host,
        free: fn() -> Option<u64>,
        uses: u64,
        others: u64,
    ) -> bool {
        host.free.store(MEMORY + RESERVE, Ordering::SeqCst);
        let d = dir(&format!("through-live-{uses}-{others}"));
        let sched = Sched::new(six_runs, free, wire::save);
        let first = job_with("first", MEMORY / 2, move || {
            host.first.store(1, Ordering::SeqCst);
            ngspice::note_live(uses);
            host.free.fetch_sub(uses + others, Ordering::SeqCst);
            host.used.store(1, Ordering::SeqCst);
            let end = Instant::now() + Duration::from_millis(500);
            while host.overlap.load(Ordering::SeqCst) == 0 && Instant::now() < end {
                std::thread::sleep(Duration::from_millis(5));
            }
            host.first.store(0, Ordering::SeqCst);
            Ok(result(1))
        });
        let second = job_with("second", MEMORY / 2, move || {
            host.overlap
                .store(host.first.load(Ordering::SeqCst), Ordering::SeqCst);
            Ok(result(2))
        });
        std::thread::scope(|s| {
            let a = s.spawn(recant_meter::carry(|| sched.through(&d.0, vec![first])));
            let end = Instant::now() + Duration::from_secs(5);
            while host.used.load(Ordering::SeqCst) == 0 && Instant::now() < end {
                std::thread::sleep(Duration::from_millis(5));
            }
            sched.through(&d.0, vec![second]).expect("second");
            a.join().expect("first").expect("first");
        });
        host.overlap.load(Ordering::SeqCst) == 1
    }

    /// A held run's own growth is not counted twice: it lowers
    /// `MemAvailable` and raises its `VmRSS` alike, so a second run that
    /// fits the budget still comes in.
    #[test]
    fn a_held_runs_growth_is_not_counted_twice() {
        assert!(second_runs_alongside(&GROWS, grows_free, MEMORY / 2, 0));
    }

    /// Memory something else takes while a run is held lowers the budget
    /// at once, before the held run reaches its estimate: the first run
    /// uses a tenth of the budget so far, another process takes three
    /// tenths, and the second run waits.
    #[test]
    fn memory_taken_elsewhere_holds_the_next_run() {
        assert!(!second_runs_alongside(
            &TAKEN,
            taken_free,
            MEMORY / 10,
            3 * MEMORY / 10
        ));
    }

    /// Two tests in one process: one checks its runs while the other's run
    /// is still going. Counting every run started against every peak
    /// recorded fails then (2 against 1); each test's own ledger passes,
    /// and a run with no recorded peak, or a peak outside its estimate, is
    /// still caught.
    #[test]
    fn each_test_checks_only_its_own_runs() {
        let d = dir("through-ledger");
        let sched = Sched::new(six_runs, no_meminfo, wire::save);
        let (started, going, done) = (
            AtomicUsize::new(0),
            AtomicUsize::new(0),
            AtomicUsize::new(0),
        );
        let (started, going, done) = (&started, &going, &done);
        let wait = |flag: &AtomicUsize| {
            let end = Instant::now() + Duration::from_secs(5);
            while flag.load(Ordering::SeqCst) == 0 && Instant::now() < end {
                std::thread::sleep(Duration::from_millis(5));
            }
        };
        let (mine, theirs) = (Ledger::default(), Ledger::default());
        std::thread::scope(|s| {
            let other = s.spawn(recant_meter::carry(|| {
                let slow = job_with("theirs", 2 * MIB, move || {
                    started.fetch_add(1, Ordering::SeqCst);
                    ngspice::note_peak(2 * MIB);
                    going.store(1, Ordering::SeqCst);
                    wait(done);
                    Ok(result(2))
                });
                recording(&theirs, || sched.through(&d.0, vec![slow]))
            }));
            wait(going);
            let quick = job_with("mine", 2 * MIB, move || {
                started.fetch_add(1, Ordering::SeqCst);
                ngspice::note_peak(2 * MIB);
                Ok(result(1))
            });
            recording(&mine, || sched.through(&d.0, vec![quick])).expect("mine");
            // the other test's run is still going
            assert_eq!(started.load(Ordering::SeqCst), 2);
            assert_eq!(sched.peaks().len(), 1, "a global count fails here");
            let (peaks, bad) = sched.check(&mine);
            assert!(bad.is_empty(), "{bad:?}");
            assert_eq!(
                peaks.iter().map(|p| p.key.as_str()).collect::<Vec<_>>(),
                ["mine"]
            );
            done.store(1, Ordering::SeqCst);
            other.join().expect("theirs").expect("theirs");
        });
        assert!(sched.check(&theirs).1.is_empty());
        // read from the store: not this test's run
        let again = Ledger::default();
        let hit = job_with("mine", 2 * MIB, || Err("ran again".into()));
        recording(&again, || sched.through(&d.0, vec![hit])).expect("stored");
        assert_eq!(sched.check(&again), (vec![], vec![]));
        // a run with no peak recorded, and peaks outside the estimate
        let lost = Ledger::default();
        lost.add("lost");
        assert_eq!(sched.check(&lost).1, ["1 runs made, 0 peaks recorded"]);
        let (low, high) = (Ledger::default(), Ledger::default());
        for (l, key, peak) in [(&low, "low", MIB / 2), (&high, "high", 3 * MIB)] {
            let j = job_with(key, 2 * MIB, move || {
                ngspice::note_peak(peak);
                Ok(result(3))
            });
            recording(l, || sched.through(&d.0, vec![j])).expect(key);
            assert_eq!(sched.check(l).1.len(), 1, "{key}");
        }
    }

    /// A failed run fails the call; the others are still stored.
    #[test]
    fn a_failed_run_fails_the_call_and_the_rest_are_stored() {
        let d = dir("through-err");
        let sched = Sched::new(six_runs, no_meminfo, wire::save);
        let seen = Seen::default();
        let bad = job_with("bad", MIB, || Err("no".into()));
        let r = sched.through(&d.0, vec![bad, job("good", 1, MIB, (1, 0), &seen)]);
        assert_eq!(r.map(|_| ()).unwrap_err(), "no");
        assert!(d.0.join("good.bin").is_file());
    }

    /// The admission rule: memory and threads both kept, or nothing held;
    /// the estimates are at least 10% over the measured peaks.
    #[test]
    fn admission_keeps_both_budgets() {
        let t = NGSPICE_THREADS;
        let held = |bytes, threads| Held { bytes, threads };
        let m = MEMORY;
        assert!(fits(held(0, 0), 2 * m, 4 * t, m));
        assert!(fits(held(m - MIB, t), MIB, 4 * t, m));
        assert!(!fits(held(m - MIB, t), 2 * MIB, 4 * t, m));
        assert!(!fits(held(MIB, t), MIB, 4 * t, MIB));
        assert!(fits(held(MIB, 3 * t), MIB, 4 * t, m));
        assert!(!fits(held(MIB, 4 * t), MIB, 4 * t, m));
        // measured peaks, KiB (module notes), with 10%
        let kib = |k: u64| k * 1024 * 11 / 10;
        assert!(block_peak(17) >= kib(260_564));
        assert!(cosim_peak(1, 7) >= kib(604_056));
        assert!(cosim_peak(1, 21) >= kib(1_820_204));
        assert!(cosim_peak(8, 7) >= kib(800_776));
        assert!(3 * cosim_peak(1, 21) <= MEMORY);
    }
}
