//! Two processes admit ngspice runs at once through the host's pool
//! (issue #342): together they never hold more of the host's threads
//! than it has, and the one that comes second is not starved by the
//! first. The runs are of a stand-in for ngspice (a shell script that
//! logs its start and end and sleeps), in a tools directory of the test's
//! own, so the host's pool is not touched.
//!
//! A process killed while its run goes leaves its ngspice running: the
//! run's slot, with its threads, stays held until that process exits.
//!
//! The parent tests run this binary again on the child tests, with
//! `RECANT_TOOLS` set to their directory; the child tests do nothing
//! outside one (no `pool-children` file in the tools directory).

use recant_spice::asap7;
use recant_spice::ngspice;
use std::path::{Path, PathBuf};
use std::process::{Child, Command};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

/// Each run's sleep, seconds.
const RUN_S: &str = "0.2";

/// The orphaned run's sleep, seconds.
const ORPHAN_S: &str = "1.5";

/// A tools directory of a test's own: the stand-in for ngspice (logging
/// its start and end to `log`, sleeping `sleep` seconds in between) and
/// the children's marker; removed when dropped.
struct Tools(PathBuf);

impl Tools {
    fn new(name: &str, sleep: &str) -> Tools {
        let dir = std::env::temp_dir().join(format!("recant-pool-{name}-{}", std::process::id()));
        std::fs::remove_dir_all(&dir).ok();
        std::fs::create_dir_all(&dir).expect("dir");
        let t = Tools(dir);
        let fake = t.0.join("fake-ngspice");
        std::fs::write(
            &fake,
            format!(
                "#!/bin/sh\necho \"$PPID start $(date +%s%N)\" >> {log}\nsleep {sleep}\n\
                 echo \"$PPID end $(date +%s%N)\" >> {log}\n",
                log = t.log().display()
            ),
        )
        .expect("fake");
        std::fs::set_permissions(&fake, std::os::unix::fs::PermissionsExt::from_mode(0o755))
            .expect("chmod");
        std::fs::write(t.0.join("pool-children"), "").expect("marker");
        t
    }

    fn log(&self) -> PathBuf {
        self.0.join("log")
    }

    /// Wait (at most a minute) until the log has an event that `want`
    /// holds of.
    fn until(&self, want: impl Fn(&Event) -> bool) {
        let start = Instant::now();
        while !events(&self.log()).iter().any(&want) && start.elapsed() < Duration::from_secs(60) {
            std::thread::sleep(Duration::from_millis(10));
        }
    }

    /// The held slots of the pool whose entry is a running run.
    fn running(&self) -> usize {
        (0..64)
            .filter(|i| {
                let path = self.0.join(format!("ngspice-pool/slot-{i:02}"));
                let Ok(f) = std::fs::OpenOptions::new()
                    .read(true)
                    .write(true)
                    .open(&path)
                else {
                    return false;
                };
                f.try_lock().is_err()
                    && std::fs::read_to_string(&path).is_ok_and(|e| e.starts_with("running"))
            })
            .count()
    }
}

impl Drop for Tools {
    fn drop(&mut self) {
        std::fs::remove_dir_all(&self.0).ok();
    }
}

/// The busy child's threads and the runs of each, one after another.
const BUSY: (usize, usize) = (4, 3);

/// The late child's runs, one after another.
const LATE: usize = 2;

/// Threads per run: half the host's, so two runs fill it.
fn threads() -> usize {
    (std::thread::available_parallelism().map_or(2, |n| n.get()) / 2).max(1)
}

/// The child's tools directory, if this process is a child.
fn child_dir() -> Option<PathBuf> {
    let dir = asap7::tools_dir();
    dir.join("pool-children").exists().then_some(dir)
}

/// `runs` runs of the stand-in, one after another, then the audit.
fn runs(dir: &Path, runs: usize) {
    let deck = format!(
        "* stand-in\n.control\nset num_threads={}\n.endc\n",
        threads()
    );
    for _ in 0..runs {
        ngspice::run(&dir.join("fake-ngspice"), dir, &deck).expect("a run");
    }
}

/// The busy child: [`BUSY`] threads, each making its runs back to back.
#[test]
fn pool_child_busy() {
    let Some(dir) = child_dir() else { return };
    std::thread::scope(|s| {
        for _ in 0..BUSY.0 {
            s.spawn(recant_meter::carry(|| runs(&dir, BUSY.1)));
        }
    });
    ngspice::assert_budget_kept();
}

/// The late child: [`LATE`] runs, one after another.
#[test]
fn pool_child_late() {
    let Some(dir) = child_dir() else { return };
    runs(&dir, LATE);
    ngspice::assert_budget_kept();
}

/// The orphan child: one run, killed by the parent while it goes.
#[test]
fn pool_child_orphan() {
    let Some(dir) = child_dir() else { return };
    runs(&dir, 1);
}

/// A process killed (SIGKILL) while its run goes: the stand-in runs on,
/// and the run's slot stays held, as running, until the stand-in exits;
/// then it is free.
#[test]
fn a_killed_process_run_holds_its_slot_until_ngspice_exits() {
    let t = Tools::new("orphan", ORPHAN_S);
    let mut c = child(&t.0, "pool_child_orphan");
    t.until(|e| e.1);
    c.kill().expect("kill");
    c.wait().expect("reaped");
    let held = t.running();
    let checked = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .expect("time")
        .as_nanos();
    t.until(|e| !e.1);
    // the stand-in exits after its last line; a child that another test
    // forks meanwhile can hold the slot's lock until its `exec` (#371).
    // At most 1000 readings, 10 ms apart: a count, not a time.
    for _ in 0..1000 {
        if t.running() == 0 {
            break;
        }
        std::thread::sleep(Duration::from_millis(10));
    }
    let ev = events(&t.log());
    let end = ev.iter().find(|e| !e.1).expect("the stand-in ended").2;
    assert!(checked < end, "the stand-in ended before the check: {ev:?}");
    assert_eq!(held, 1, "the killed process's run left its slot");
    assert_eq!(t.running(), 0, "the slot outlived the stand-in");
}

/// One run's start or end: its process, whether it starts, when (ns).
type Event = (u32, bool, u128);

fn events(log: &Path) -> Vec<Event> {
    let text = std::fs::read_to_string(log).unwrap_or_default();
    let mut ev: Vec<Event> = text
        .lines()
        .filter_map(|l| {
            let w: Vec<&str> = l.split_whitespace().collect();
            Some((
                w.first()?.parse().ok()?,
                *w.get(1)? == "start",
                w.get(2)?.parse().ok()?,
            ))
        })
        .collect();
    ev.sort_by_key(|e| (e.2, e.1));
    ev
}

fn child(dir: &Path, name: &str) -> Child {
    Command::new(std::env::current_exe().expect("this test binary"))
        .args(["--exact", &format!("ngspice_pool::{name}"), "--nocapture"])
        .env("RECANT_TOOLS", dir)
        .spawn()
        .expect("a child test")
}

/// Two processes at once: at most two runs (each of half the host's
/// threads) go at a time across both, every run is made, and the late
/// process's first run starts while the busy one still has runs to make:
/// it is in line before the busy process's later runs.
#[test]
fn two_processes_share_one_pool() {
    let t = Tools::new("two", RUN_S);
    let (dir, log) = (&t.0, t.log());
    let mut busy = child(dir, "pool_child_busy");
    // the late process comes once the busy one runs
    let start = Instant::now();
    while events(&log).is_empty() && start.elapsed() < Duration::from_secs(60) {
        std::thread::sleep(Duration::from_millis(10));
    }
    let mut late = child(dir, "pool_child_late");
    assert!(
        busy.wait().expect("busy").success(),
        "the busy child failed"
    );
    assert!(
        late.wait().expect("late").success(),
        "the late child failed"
    );
    let (busy, late) = (busy.id(), late.id());
    let ev = events(&log);
    let (mut now, mut most) = (0usize, 0usize);
    for e in &ev {
        if e.1 {
            now += 1;
            most = most.max(now);
        } else {
            now -= 1;
        }
    }
    let starts = |p| ev.iter().filter(|e| e.0 == p && e.1).count();
    assert_eq!(
        (starts(busy), starts(late)),
        (BUSY.0 * BUSY.1, LATE),
        "{ev:?}"
    );
    let host = std::thread::available_parallelism().map_or(2, |n| n.get());
    assert!(
        most * threads() <= host,
        "{most} runs of {} threads at once on {host}",
        threads()
    );
    let first_late = ev
        .iter()
        .find(|e| e.0 == late && e.1)
        .expect("a late run")
        .2;
    let last_busy = ev
        .iter()
        .rfind(|e| e.0 == busy && e.1)
        .expect("a busy run")
        .2;
    assert!(
        first_late < last_busy,
        "the late process waited for every busy run: {ev:?}"
    );
}
