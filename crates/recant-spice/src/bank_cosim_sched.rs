//! The scheduler of the bank co-simulation's ngspice runs (issue #326):
//! every run a call needs goes through the run store
//! ([`crate::bank_cosim_wire`]) at once, admitted by a budget of memory and
//! threads shared by the whole process, each stored as it ends.
//!
//! **The estimates.** A run keeps only the vectors it writes and its
//! steering reads (a `save` list, issue #330; before it ngspice kept every
//! node's vector), and its peak still grows with its simulated cycles and
//! its banked rails. Measured on MSIGaming (2026-11-08, each run's `VmHWM`
//! polled every 20 ms by [`crate::ngspice`]), peak per simulated cycle,
//! with the same runs before the save lists (#326, 2026-11-07):
//!
//! | run | cycles | peak before | peak | per cycle | estimate |
//! |---|---|---|---|---|---|
//! | block (both picks) | 17 | 253–254 MiB | 156.4–157.6 MiB | 9.27 MiB | 10.5 MiB |
//! | one banked rail, open loop | 7 | 590 MiB | 330.0–331.4 MiB | 47.35 MiB | 53 MiB |
//! | one banked rail, closed loop | 21 | 1777 MiB | 966.6–967.4 MiB | 46.07 MiB | 53 MiB |
//! | eight banked rails, 10 MHz / 1 MHz | 7 | 782 / 777 MiB | 516.9–517.2 / 513.7–514.0 MiB | 73.89 MiB | 84.5 MiB |
//!
//! Each estimate is 11–16% over its measured peak. The real-tool bank
//! tests measure every run they make
//! ([`crate::ngspice_budget::check`]) and fail one outside its estimate.
//! The save lists change no stored value: every column of all 17 runs is
//! the same, value for value, as before them. They cut the peaks by
//! 34–46%. What a run still grows by, 5–8 KiB per accepted time point, is
//! not the kept vectors (under 1 KiB per point), so most of a run's
//! memory is ngspice's own.
//!
//! A run is admitted by the process's ngspice budget
//! ([`crate::ngspice_budget`]: memory and threads, shared with every
//! other ngspice run).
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
use crate::ngspice_budget::{self as nb, BUDGET, Budget, Gate, Ledger, Peak};
use std::collections::BTreeSet;
use std::path::Path;

const MIB: u64 = 1 << 20;

/// A block run's peak per simulated cycle, bytes (measured 9.27 MiB).
pub const BLOCK_CYCLE: u64 = 21 * MIB / 2;

/// A co-simulation run's peak per simulated cycle, bytes, before its
/// banked rails ([`RAIL_CYCLE`] each): one rail 53 MiB (measured 47.35 open
/// loop, 46.07 closed loop), eight rails 84.5 MiB (measured 73.89).
pub const COSIM_CYCLE: u64 = 97 * MIB / 2;

/// A banked rail's share of a co-simulation run's peak per simulated
/// cycle, bytes.
pub const RAIL_CYCLE: u64 = 9 * MIB / 2;

/// One run: its store key, its chain's checked units, the waveform
/// columns the analysis reads, its estimated peak memory, the run (on the
/// thread that holds its share; it must not spawn threads that run
/// ngspice, [`crate::ngspice_budget`]'s Nesting).
pub(crate) struct Job<'a> {
    pub(crate) key: String,
    pub(crate) names: Vec<String>,
    pub(crate) cols: Vec<String>,
    pub(crate) bytes: u64,
    pub(crate) threads: usize,
    pub(crate) run: Box<dyn FnOnce() -> Result<(Outcome, Table), String> + Send + 'a>,
}

/// The process's scheduler.
static SCHED: Sched = Sched::new(&BUDGET, wire::save);

/// Run `jobs` through the run store `dir` with the process's scheduler
/// ([`Sched::through`]).
pub(crate) fn through(dir: &Path, jobs: Vec<Job<'_>>) -> Result<Vec<(Outcome, Table)>, String> {
    SCHED.through(dir, jobs)
}

/// Run `jobs` through the writable run store `dir`, falling back to the
/// optional read-only store `ro_dir` for cached `.bin` hits before simulating
/// (new runs are written only to `dir`).
pub(crate) fn through_with(
    dir: &Path,
    ro_dir: Option<&Path>,
    jobs: Vec<Job<'_>>,
) -> Result<Vec<(Outcome, Table)>, String> {
    SCHED.through_with(dir, ro_dir, jobs)
}

/// What a scheduler's run threads share: the keys being made and the
/// threads waiting for one.
struct Claims {
    making: BTreeSet<String>,
    waiting: usize,
}

/// A scheduler: its claims, the budget it admits runs by and how it
/// stores a run (passed in, so a test owns its budget and can slow its
/// store).
pub(crate) struct Sched<'b> {
    gate: Gate<Claims>,
    budget: &'b Budget,
    save: fn(&Path, &[u8]) -> Result<(), String>,
}

/// A key claimed by a run thread: released when dropped, so a waiting
/// thread wakes only after [`Claim::store`] has saved (or the run failed
/// or panicked).
struct Claim<'a> {
    sched: &'a Sched<'a>,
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

impl<'b> Sched<'b> {
    /// A scheduler with nothing claimed, admitting by `budget`, storing by
    /// `save`.
    pub(crate) const fn new(
        budget: &'b Budget,
        save: fn(&Path, &[u8]) -> Result<(), String>,
    ) -> Sched<'b> {
        Sched {
            gate: Gate::new(Claims {
                making: BTreeSet::new(),
                waiting: 0,
            }),
            budget,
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
        self.through_with(dir, None, jobs)
    }

    /// [`Sched::through`] with an optional read-only fallback store `ro_dir`:
    /// each job checks `dir/{key}.bin` then `ro_dir/{key}.bin` before
    /// simulating, and writes new `.bin` files only to `dir`.
    pub(crate) fn through_with(
        &self,
        dir: &Path,
        ro_dir: Option<&Path>,
        jobs: Vec<Job<'_>>,
    ) -> Result<Vec<(Outcome, Table)>, String> {
        let ledger = nb::ledger();
        let ledger = ledger.as_ref();
        let done: Vec<Result<(Outcome, Table), String>> = std::thread::scope(|s| {
            let hs: Vec<_> = jobs
                .into_iter()
                .map(|j| {
                    s.spawn(recant_meter::carry(move || {
                        self.one(dir, ro_dir, j, ledger)
                    }))
                })
                .collect();
            hs.into_iter()
                .map(|h| h.join().expect("a run thread"))
                .collect()
        });
        done.into_iter().collect()
    }

    /// Job `j` through the writable store `dir` (and optional read-only store
    /// `ro_dir`): the stored run, or the run made (admitted by the budget with
    /// `j.threads`, written into `ledger` as it starts), stored in `dir` and
    /// read back.
    fn one(
        &self,
        dir: &Path,
        ro_dir: Option<&Path>,
        j: Job<'_>,
        ledger: Option<&Ledger>,
    ) -> Result<(Outcome, Table), String> {
        let file = format!("{}.bin", j.key);
        let path = dir.join(&file);
        // claim the key, waiting while another thread makes it; the store
        // is read outside the lock, under the claim
        self.gate.when(
            |s| !s.making.contains(&j.key),
            |s, w| {
                if w {
                    s.waiting += 1;
                } else {
                    s.waiting -= 1;
                }
            },
            |s| s.making.insert(j.key.clone()),
        );
        let claim = Claim {
            sched: self,
            key: &j.key,
        };
        // a stored run without every column this job reads is a miss
        let load_hit = |p: &Path| {
            wire::load(p, &j.names).filter(|(_, t)| j.cols.iter().all(|c| t.contains_key(c)))
        };
        let stored = load_hit(&path).or_else(|| ro_dir.and_then(|ro| load_hit(&ro.join(&file))));
        if let Some(hit) = stored {
            return Ok(hit);
        }
        let (made, peak) = {
            let threads = j.threads.max(1);
            let share = self.budget.admit(j.bytes, threads)?;
            if let Some(l) = ledger {
                l.add(&j.key);
            }
            ngspice::admitted(share.live.clone(), j.run)
        };
        let (o, tab) = made?;
        // every run made, measured or not (0): a test can tell
        self.budget.record(Peak {
            key: j.key.clone(),
            measured: peak,
            estimate: j.bytes,
        });
        let bytes = wire::encode(&o, &tab, &j.cols)?;
        // the whole parsed waveform goes before the stored columns are read
        drop(tab);
        claim.store(&path, &bytes)?;
        // the analysis reads what the store holds, new or stored, so a
        // drive built from it (and the deck it goes into) is the same
        wire::decode(&bytes, &j.names).ok_or_else(|| format!("{}: unreadable", path.display()))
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
    use crate::ngspice_budget::{MEMORY, RESERVE, recording};
    use crate::s2lal_tran::NGSPICE_THREADS;
    use std::sync::Condvar;
    use std::sync::Mutex;
    use std::sync::atomic::{AtomicU64, AtomicUsize, Ordering};
    use std::time::{Duration, Instant};

    const MIB: u64 = 1 << 20;

    /// A scheduler of its own budget on a host of `cores` threads and
    /// `available` memory, storing by `save` (the budget lives as long as
    /// the test process).
    fn sched_on(
        cores: fn() -> usize,
        available: fn() -> Option<u64>,
        save: fn(&Path, &[u8]) -> Result<(), String>,
    ) -> Sched<'static> {
        Sched::new(Box::leak(Box::new(Budget::new(cores, available))), save)
    }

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

    /// Job `n` under key `key` of estimated peak `bytes` and `threads`
    /// running `run`.
    fn job_with_threads<'a>(
        key: &str,
        bytes: u64,
        threads: usize,
        run: impl FnOnce() -> Result<(Outcome, Table), String> + Send + 'a,
    ) -> Job<'a> {
        Job {
            key: key.to_string(),
            names: vec!["g_".into()],
            cols: vec!["time".into(), "v(x)".into()],
            bytes,
            threads,
            run: Box::new(run),
        }
    }

    /// Job `n` under key `key` of estimated peak `bytes` running `run`.
    fn job_with<'a>(
        key: &str,
        bytes: u64,
        run: impl FnOnce() -> Result<(Outcome, Table), String> + Send + 'a,
    ) -> Job<'a> {
        job_with_threads(key, bytes, NGSPICE_THREADS, run)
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
        let sched = sched_on(six_runs, no_meminfo, wire::save);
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
        let sched = sched_on(six_runs, no_meminfo, wire::save);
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
        for (free, alone) in [(half_free as fn() -> Option<u64>, 1), (no_meminfo, 2)] {
            let d = dir(&format!("through-free-{alone}"));
            let sched = sched_on(six_runs, free, wire::save);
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
        let sched = sched_on(six_runs, no_meminfo, slow_save);
        let made = AtomicUsize::new(0);
        let (sched, made) = (&sched, &made);
        // whichever claims the key first makes it, once the other waits
        let wanted = || {
            job_with("run", MIB, move || {
                made.fetch_add(1, Ordering::SeqCst);
                let end = Instant::now() + Duration::from_secs(5);
                while sched.gate.read(|s| s.waiting) == 0 && Instant::now() < end {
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
        let sched = sched_on(six_runs, free, wire::save);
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
        let sched = sched_on(six_runs, no_meminfo, wire::save);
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
            assert_eq!(sched.budget.peaks().len(), 1, "a global count fails here");
            let (peaks, bad) = sched.budget.check(&mine);
            assert!(bad.is_empty(), "{bad:?}");
            assert_eq!(
                peaks.iter().map(|p| p.key.as_str()).collect::<Vec<_>>(),
                ["mine"]
            );
            done.store(1, Ordering::SeqCst);
            other.join().expect("theirs").expect("theirs");
        });
        assert!(sched.budget.check(&theirs).1.is_empty());
        // read from the store: not this test's run
        let again = Ledger::default();
        let hit = job_with("mine", 2 * MIB, || Err("ran again".into()));
        recording(&again, || sched.through(&d.0, vec![hit])).expect("stored");
        assert_eq!(sched.budget.check(&again), (vec![], vec![]));
        // a run with no peak recorded, and peaks outside the estimate
        let lost = Ledger::default();
        lost.add("lost");
        assert_eq!(
            sched.budget.check(&lost).1,
            ["1 runs made, 0 peaks recorded"]
        );
        let (low, high) = (Ledger::default(), Ledger::default());
        for (l, key, peak) in [(&low, "low", MIB / 2), (&high, "high", 3 * MIB)] {
            let j = job_with(key, 2 * MIB, move || {
                ngspice::note_peak(peak);
                Ok(result(3))
            });
            recording(l, || sched.through(&d.0, vec![j])).expect(key);
            assert_eq!(sched.budget.check(l).1.len(), 1, "{key}");
        }
    }

    /// A failed run fails the call; the others are still stored.
    #[test]
    fn a_failed_run_fails_the_call_and_the_rest_are_stored() {
        let d = dir("through-err");
        let sched = sched_on(six_runs, no_meminfo, wire::save);
        let seen = Seen::default();
        let bad = job_with("bad", MIB, || Err("no".into()));
        let r = sched.through(&d.0, vec![bad, job("good", 1, MIB, (1, 0), &seen)]);
        assert_eq!(r.map(|_| ()).unwrap_err(), "no");
        assert!(d.0.join("good.bin").is_file());
    }

    /// The estimates are at least 10% over the measured peaks.
    #[test]
    fn the_estimates_cover_the_measured_peaks() {
        // measured peaks, KiB (module notes), with 10%
        let kib = |k: u64| k * 1024 * 11 / 10;
        assert!(block_peak(17) >= kib(161_376));
        assert!(cosim_peak(1, 7) >= kib(339_372));
        assert!(cosim_peak(1, 21) >= kib(990_640));
        assert!(cosim_peak(8, 7) >= kib(529_628));
        // the five runs of tests/bank_loop.rs fit the memory at once
        assert!(3 * cosim_peak(1, 21) + 2 * cosim_peak(1, 7) <= MEMORY);
    }

    /// Admission accounts for each job's own `threads` instead of hardcoding
    /// `NGSPICE_THREADS`: on a 4-thread budget, four 1-thread jobs run
    /// concurrently, while two 3-thread jobs serialize.
    #[test]
    fn admission_uses_job_threads() {
        fn four_cores() -> usize {
            4
        }
        let d = dir("through-threads");
        let sched = sched_on(four_cores, no_meminfo, wire::save);
        let seen = Seen::default();
        let make =
            |prefix: &str, n: usize, threads: usize, all: usize, wait: u64, s: &'static Seen| {
                job_with_threads(&format!("{prefix}-{n}"), MIB, threads, move || {
                    s.made.fetch_add(1, Ordering::SeqCst);
                    let end = Instant::now() + Duration::from_millis(wait);
                    let mut now = s.now.lock().unwrap();
                    now.0 += 1;
                    now.1 += 1;
                    s.peak.fetch_max(now.0, Ordering::SeqCst);
                    s.more.notify_all();
                    while now.1 < all && Instant::now() < end {
                        now = s
                            .more
                            .wait_timeout(now, Duration::from_millis(20))
                            .unwrap()
                            .0;
                    }
                    now.0 -= 1;
                    drop(now);
                    Ok(result(n))
                })
            };
        let seen1: &'static Seen = Box::leak(Box::new(seen));
        let jobs1 = (0..4).map(|n| make("one", n, 1, 4, 5000, seen1)).collect();
        assert_eq!(sched.through(&d.0, jobs1).expect("1-thread runs").len(), 4);
        assert_eq!(
            seen1.peak.load(Ordering::SeqCst),
            4,
            "four 1-thread jobs should run concurrently on a 4-thread budget"
        );

        let seen3: &'static Seen = Box::leak(Box::new(Seen::default()));
        let jobs3 = (0..2).map(|n| make("three", n, 3, 2, 400, seen3)).collect();
        assert_eq!(sched.through(&d.0, jobs3).expect("3-thread runs").len(), 2);
        assert_eq!(
            seen3.peak.load(Ordering::SeqCst),
            1,
            "two 3-thread jobs must not overlap on a 4-thread budget"
        );

        // threads == 0 clamps to 1 rather than bypassing the thread budget
        let seen0: &'static Seen = Box::leak(Box::new(Seen::default()));
        let jobs0 = (0..4).map(|n| make("zero", n, 0, 4, 5000, seen0)).collect();
        assert_eq!(sched.through(&d.0, jobs0).expect("0-thread clamp").len(), 4);
        assert_eq!(seen0.peak.load(Ordering::SeqCst), 4);
    }

    /// `through_with` checks `rw_dir/{key}.bin` then `ro_dir/{key}.bin` before
    /// simulating, writes new `.bin` files only to `rw_dir`, and never writes
    /// to `ro_dir`.
    #[test]
    fn read_only_fallback_hits_without_writing_ro_dir() {
        let rw = dir("through-ro-rw");
        let ro = dir("through-ro-ro");
        let sched = sched_on(six_runs, no_meminfo, wire::save);

        // Pre-populate ro_dir with two entries: `cached` (only in ro) and
        // `both` (also placed in rw with a different value to verify rw wins).
        let (o_cached, t_cached) = result(11);
        let b_cached = wire::encode(&o_cached, &t_cached, &["time".into(), "v(x)".into()]).unwrap();
        let ro_cached = ro.0.join("cached.bin");
        wire::save(&ro_cached, &b_cached).unwrap();

        let (o_both_ro, t_both_ro) = result(22);
        let b_both_ro =
            wire::encode(&o_both_ro, &t_both_ro, &["time".into(), "v(x)".into()]).unwrap();
        let ro_both = ro.0.join("both.bin");
        wire::save(&ro_both, &b_both_ro).unwrap();

        let (o_both_rw, t_both_rw) = result(33);
        let b_both_rw =
            wire::encode(&o_both_rw, &t_both_rw, &["time".into(), "v(x)".into()]).unwrap();
        wire::save(&rw.0.join("both.bin"), &b_both_rw).unwrap();

        let ro_before: Vec<_> = {
            let mut v: Vec<_> = std::fs::read_dir(&ro.0)
                .unwrap()
                .map(|e| {
                    let p = e.unwrap().path();
                    (
                        p.file_name().unwrap().to_os_string(),
                        std::fs::read(&p).unwrap(),
                    )
                })
                .collect();
            v.sort_by(|a, b| a.0.cmp(&b.0));
            v
        };

        let ledger = Ledger::default();
        let jobs = vec![
            job_with_threads("cached", MIB, 1, || Err("should hit ro_dir".into())),
            job_with_threads("both", MIB, 1, || Err("should hit rw_dir".into())),
            job_with_threads("fresh", MIB, 1, || Ok(result(44))),
        ];
        let got = recording(&ledger, || sched.through_with(&rw.0, Some(&ro.0), jobs))
            .expect("through_with");
        let pts: Vec<usize> = got.iter().map(|(o, _)| o.points).collect();
        assert_eq!(pts, vec![11, 33, 44]);
        // Only `fresh` was actually simulated and written to `rw_dir`.
        let (peaks, _) = sched.budget.check(&ledger);
        assert_eq!(
            peaks.iter().map(|p| p.key.as_str()).collect::<Vec<_>>(),
            vec!["fresh"]
        );
        assert!(rw.0.join("fresh.bin").is_file());
        assert!(!rw.0.join("cached.bin").exists());

        // `ro_dir` must be completely untouched (same files, same exact bytes).
        let ro_after: Vec<_> = {
            let mut v: Vec<_> = std::fs::read_dir(&ro.0)
                .unwrap()
                .map(|e| {
                    let p = e.unwrap().path();
                    (
                        p.file_name().unwrap().to_os_string(),
                        std::fs::read(&p).unwrap(),
                    )
                })
                .collect();
            v.sort_by(|a, b| a.0.cmp(&b.0));
            v
        };
        assert_eq!(ro_before, ro_after);
    }
}
