use super::*;
use crate::energy::Flow;
use crate::lal2_chain_run::{CycleEnergy, Unit};
use crate::ngspice_budget::recording;
use crate::s2lal_tran::NGSPICE_THREADS;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Condvar, Mutex};
use std::time::{Duration, Instant};

/// A scheduler of its own budget on a host of `cores` threads and
/// `available` memory, storing by `save` (the budget lives as long as
/// the test process).
pub(super) fn sched_on(
    cores: fn() -> usize,
    available: fn() -> Option<u64>,
    save: fn(&Path, &[u8]) -> Result<(), String>,
) -> Sched<'static> {
    Sched::new(Box::leak(Box::new(Budget::new(cores, available))), save)
}

/// Removed on drop, so a failed test leaves nothing behind.
pub(super) struct Dir(pub(super) std::path::PathBuf);
impl Drop for Dir {
    fn drop(&mut self) {
        std::fs::remove_dir_all(&self.0).ok();
    }
}

pub(super) fn dir(name: &str) -> Dir {
    let d = Dir(std::env::temp_dir().join(format!("recant-{name}-{}", std::process::id())));
    std::fs::create_dir_all(&d.0).expect("dir");
    d
}

/// Room for six runs.
pub(super) fn six_runs() -> usize {
    6 * NGSPICE_THREADS
}

/// No `/proc/meminfo`: the budget is [`crate::ngspice_budget::MEMORY`].
pub(super) fn no_meminfo() -> Option<u64> {
    None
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
pub(super) struct Seen {
    pub(super) now: Mutex<(usize, usize)>,
    pub(super) more: Condvar,
    pub(super) peak: AtomicUsize,
    pub(super) made: AtomicUsize,
}

/// The result of job `n`.
pub(super) fn result(n: usize) -> (Outcome, Table) {
    let mut tab = Table::new();
    tab.insert("time".into(), vec![0.0, n as f64]);
    tab.insert("v(x)".into(), vec![n as f64, 0.5]);
    (outcome(n), tab)
}

/// Job `n` under key `key` of estimated peak `bytes` and `threads`
/// running `run`.
pub(super) fn job_with_threads<'a>(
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
pub(super) fn job_with<'a>(
    key: &str,
    bytes: u64,
    run: impl FnOnce() -> Result<(Outcome, Table), String> + Send + 'a,
) -> Job<'a> {
    job_with_threads(key, bytes, NGSPICE_THREADS, run)
}

/// Job `n` under key `key` of estimated peak `bytes`: it waits (up to
/// `wait` ms) until `all` runs have started, and returns `n` in its
/// outcome and waveform.
pub(super) fn job<'a>(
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

/// A thread waiting for a run another thread makes wakes only once the
/// run is stored: it reads it, and does not make it again (the store
/// is slowed to 300 ms).
#[test]
fn a_waiting_reader_finds_the_run_stored() {
    let d = dir("through-race");
    let sched = sched_on(six_runs, no_meminfo, slow_save);
    let made = AtomicUsize::new(0);
    let (sched, made) = (&sched, &made);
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

/// `through_with` checks `rw_dir/{key}.bin` then `ro_dir/{key}.bin` before
/// simulating, writes new `.bin` files only to `rw_dir`, and never writes
/// to `ro_dir`.
#[test]
fn read_only_fallback_hits_without_writing_ro_dir() {
    let rw = dir("through-ro-rw");
    let ro = dir("through-ro-ro");
    let sched = sched_on(six_runs, no_meminfo, wire::save);

    let (o_cached, t_cached) = result(11);
    let b_cached = wire::encode(&o_cached, &t_cached, &["time".into(), "v(x)".into()]).unwrap();
    let ro_cached = ro.0.join("cached.bin");
    wire::save(&ro_cached, &b_cached).unwrap();

    let (o_both_ro, t_both_ro) = result(22);
    let b_both_ro = wire::encode(&o_both_ro, &t_both_ro, &["time".into(), "v(x)".into()]).unwrap();
    let ro_both = ro.0.join("both.bin");
    wire::save(&ro_both, &b_both_ro).unwrap();

    let (o_both_rw, t_both_rw) = result(33);
    let b_both_rw = wire::encode(&o_both_rw, &t_both_rw, &["time".into(), "v(x)".into()]).unwrap();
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
    let got =
        recording(&ledger, || sched.through_with(&rw.0, Some(&ro.0), jobs)).expect("through_with");
    let pts: Vec<usize> = got.iter().map(|(o, _)| o.points).collect();
    assert_eq!(pts, vec![11, 33, 44]);
    let (peaks, _) = sched.budget.check(&ledger);
    assert_eq!(
        peaks.iter().map(|p| p.key.as_str()).collect::<Vec<_>>(),
        vec!["fresh"]
    );
    assert!(rw.0.join("fresh.bin").is_file());
    assert!(!rw.0.join("cached.bin").exists());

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
