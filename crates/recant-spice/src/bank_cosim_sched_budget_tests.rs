use super::*;

use super::tests::{
    Seen, dir, job, job_with, job_with_threads, no_meminfo, result, sched_on, six_runs,
};
use crate::ngspice_budget::{MEMORY, RESERVE, recording};
use std::sync::atomic::{AtomicU64, AtomicUsize, Ordering};
use std::time::{Duration, Instant};

/// Half of [`MEMORY`] available beyond the reserve.
fn half_free() -> Option<u64> {
    Some(MEMORY / 2 + RESERVE)
}

/// Runs whose estimates do not fit the memory budget together run one
/// at a time.
#[test]
fn runs_past_the_memory_budget_wait() {
    let d = dir("through-mem");
    let sched = sched_on(six_runs, no_meminfo, wire::save);
    let seen = Seen::default();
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
    let again = Ledger::default();
    let hit = job_with("mine", 2 * MIB, || Err("ran again".into()));
    recording(&again, || sched.through(&d.0, vec![hit])).expect("stored");
    assert_eq!(sched.budget.check(&again), (vec![], vec![]));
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

/// The estimates are at least 10% over the measured peaks.
#[test]
fn the_estimates_cover_the_measured_peaks() {
    let kib = |k: u64| k * 1024 * 11 / 10;
    assert!(block_peak(17) >= kib(161_376));
    assert!(cosim_peak(1, 7) >= kib(339_372));
    assert!(cosim_peak(1, 21) >= kib(990_640));
    assert!(cosim_peak(8, 7) >= kib(529_628));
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
    let make = |prefix: &str, n: usize, threads: usize, all: usize, wait: u64, s: &'static Seen| {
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

    let seen0: &'static Seen = Box::leak(Box::new(Seen::default()));
    let jobs0 = (0..4).map(|n| make("zero", n, 0, 4, 5000, seen0)).collect();
    assert_eq!(sched.through(&d.0, jobs0).expect("0-thread clamp").len(), 4);
    assert_eq!(seen0.peak.load(Ordering::SeqCst), 4);
}
