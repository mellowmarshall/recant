//! The budget of the process's ngspice runs (issues #326, #330): every
//! run is admitted while the estimated peaks of the runs it joins stay
//! within a memory budget and their threads within the host's cores. Its
//! measured peak is recorded against its estimate.
//!
//! Two kinds of caller share the one budget ([`BUDGET`]):
//! - the bank co-simulation's scheduler ([`crate::bank_cosim_sched`])
//!   admits each store run itself, by its own estimate;
//! - every other run ([`crate::ngspice::run`]) is admitted one by one, by
//!   the estimate its caller gives ([`crate::ngspice::sized`]).
//!
//! **The memory budget** ([`limit`]) is [`MEMORY`] of estimates, and at
//! most [`RESERVE`] less than what the host has available
//! (`/proc/meminfo`'s `MemAvailable`). A run larger than the budget runs
//! alone. Each run holds as many of the host's threads as its deck runs:
//! [`crate::s2lal_tran::NGSPICE_THREADS`] for the transient decks, the
//! tools' `spinit` default of 8 for the others
//! ([`crate::ngspice::threads`]). They are counted as they run, not run at
//! 4: ngspice's OpenMP threads meet at every Newton iteration, so cores
//! promised and not there slow every run far more than their share (#330),
//! and those decks' text, and so their outputs, stay as they were.
//!
//! **Nesting.** A share is released only when its run ends, so a run must
//! never wait for the budget while its own caller holds a share:
//! - on the holder's thread, a nested [`crate::ngspice::run`] reuses the
//!   holder's share ([`crate::ngspice::admitted`]);
//! - a nested admission on that thread fails at once ([`Budget::admit`]);
//! - a run on a thread spawned inside a share is admitted on its own and
//!   can wait for that share forever: the threads carry no lineage to tell.
//!   A store run ([`crate::bank_cosim_sched::Job`]) must not spawn threads
//!   that run ngspice.

use std::cell::{Cell, RefCell};
use std::sync::atomic::{AtomicU64, AtomicUsize, Ordering};
use std::sync::{Arc, Condvar, Mutex};

const MIB: u64 = 1 << 20;

/// The most memory the ngspice runs of one process may hold at once by
/// their estimates, bytes. It is 6 GiB, so that three closed-loop runs of
/// 20 waves fit as they did before their save lists (#326, 3 × 1974 MiB
/// estimated). With the save lists (#330) all five runs of
/// `tests/bank_loop.rs` take 4081 MiB by their estimates, so on MSIGaming
/// the threads bind first. Outside this budget, the test process holds the decoded
/// waveforms of the runs it analyses (0.9–2.25 GiB in #326's `bank_loop`
/// run); the budget sees that through `MemAvailable` ([`limit`]).
pub const MEMORY: u64 = 6144 * MIB;

/// The memory an admission leaves available, bytes: the budget is at most
/// `/proc/meminfo`'s `MemAvailable` less this. It covers what grows after
/// an admission without being counted in it: the test process's decoded
/// waveforms (up to 2.25 GiB, arriving as runs end) and other agents'
/// growth until the next admission. What remains is left to the kernel's
/// page cache, so that nothing swaps.
pub const RESERVE: u64 = 2048 * MIB;

/// A run made, its measured peak memory and its estimate (bytes).
#[derive(Debug, Clone, PartialEq)]
pub struct Peak {
    /// The run's key: the bank's store key, or `ngspice-<n>` for a run of
    /// [`crate::ngspice::run`].
    pub key: String,
    /// The peak, sampled from ngspice's `VmHWM`.
    pub measured: u64,
    /// The estimate it was admitted by.
    pub estimate: u64,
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

    pub(crate) fn add(&self, key: &str) {
        self.0
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .push(key.to_string());
    }
}

thread_local! {
    static LEDGER: RefCell<Option<Ledger>> = const { RefCell::new(None) };
    static HOLDS: Cell<usize> = const { Cell::new(0) };
}

/// Run `f` with every store run that a scheduler call on this thread
/// makes written into `ledger` (as it starts). A test passes its ledger
/// to each thread it spawns.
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

/// This thread's ledger ([`recording`]), if any.
pub(crate) fn ledger() -> Option<Ledger> {
    LEDGER.with(|l| l.borrow().clone())
}

/// The runs of `ledger` with their measured peaks, and what is wrong with
/// them: a run without a recorded peak, or a peak above its estimate or
/// below half of it (a measurement that failed, or an estimate far off).
/// Only the ledger's own runs count, so another test's runs still going in
/// the same process do not.
pub fn check(ledger: &Ledger) -> (Vec<Peak>, Vec<String>) {
    BUDGET.check(ledger)
}

/// What the admitted runs hold: estimated bytes, threads.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) struct Held {
    pub(crate) bytes: u64,
    pub(crate) threads: usize,
}

/// A state shared by threads, and its change.
pub(crate) struct Gate<S> {
    pub(crate) state: Mutex<S>,
    changed: Condvar,
}

impl<S> Gate<S> {
    /// A gate on `state`.
    pub(crate) const fn new(state: S) -> Gate<S> {
        Gate {
            state: Mutex::new(state),
            changed: Condvar::new(),
        }
    }

    /// Wait until `ready` holds of the state, then change it by `f`;
    /// `wait` is called with the state as a thread starts and stops
    /// waiting (`true`, `false`).
    pub(crate) fn when<R>(
        &self,
        ready: impl Fn(&S) -> bool,
        wait: impl Fn(&mut S, bool),
        f: impl FnOnce(&mut S) -> R,
    ) -> R {
        let mut s = self.state.lock().unwrap_or_else(|e| e.into_inner());
        while !ready(&s) {
            wait(&mut s, true);
            s = self.changed.wait(s).unwrap_or_else(|e| e.into_inner());
            wait(&mut s, false);
        }
        f(&mut s)
    }

    /// Change the state by `f`, and wake every waiter.
    pub(crate) fn change(&self, f: impl FnOnce(&mut S)) {
        f(&mut self.state.lock().unwrap_or_else(|e| e.into_inner()));
        self.changed.notify_all();
    }

    /// Read the state by `f`.
    pub(crate) fn read<R>(&self, f: impl FnOnce(&S) -> R) -> R {
        f(&self.state.lock().unwrap_or_else(|e| e.into_inner()))
    }
}

/// What the admitted runs share: the budget held, each held run's memory
/// in use now, the memory available when the first held run was
/// admitted, the peaks of the runs made. It holds no run's result, so no
/// work escapes a test's account.
pub(crate) struct State {
    held: Held,
    live: Vec<Arc<AtomicU64>>,
    since: u64,
    peaks: Vec<Peak>,
}

/// A budget: its shared state, what it reads of the host (cores,
/// available memory; passed in, so a test owns its budget), and the runs
/// of [`crate::ngspice::run`] that ended and that a caller admitted
/// ([`Budget::audit`]).
pub(crate) struct Budget {
    gate: Gate<State>,
    cores: fn() -> usize,
    available: fn() -> Option<u64>,
    ended: AtomicUsize,
    by_caller: AtomicUsize,
}

/// The process's budget.
pub(crate) static BUDGET: Budget = Budget::new(host_cores, mem_available);

/// The host's threads.
fn host_cores() -> usize {
    std::thread::available_parallelism().map_or(1, |n| n.get())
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

/// Whether a run of estimated peak `bytes` and `threads` may join `held`
/// within the memory budget `budget` on a host of `cores`: nothing held,
/// or both budgets kept.
fn fits(held: Held, (bytes, threads): (u64, usize), cores: usize, budget: u64) -> bool {
    held.threads == 0 || (held.bytes + bytes <= budget && held.threads + threads <= cores)
}

/// An admitted run's share of the budget and its memory in use now (kept
/// by [`crate::ngspice`]'s poller), returned when dropped.
pub(crate) struct Share<'a> {
    budget: &'a Budget,
    bytes: u64,
    threads: usize,
    pub(crate) live: Arc<AtomicU64>,
}

impl Drop for Share<'_> {
    fn drop(&mut self) {
        HOLDS.with(|h| h.set(h.get() - 1));
        self.budget.gate.change(|s| {
            s.held.bytes -= self.bytes;
            s.held.threads -= self.threads;
            s.live.retain(|l| !Arc::ptr_eq(l, &self.live));
        });
    }
}

impl Budget {
    /// A budget with nothing held, reading the host's threads and
    /// available memory by `cores` and `available`.
    pub(crate) const fn new(cores: fn() -> usize, available: fn() -> Option<u64>) -> Budget {
        Budget {
            gate: Gate::new(State {
                held: Held {
                    bytes: 0,
                    threads: 0,
                },
                live: Vec::new(),
                since: 0,
                peaks: Vec::new(),
            }),
            cores,
            available,
            ended: AtomicUsize::new(0),
            by_caller: AtomicUsize::new(0),
        }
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

    /// Wait until a run of estimated peak `bytes` and `threads` fits, and
    /// take its share. Fails at once on a thread that holds a share
    /// already: it could wait for its own share, which it releases only
    /// after this run (module notes).
    pub(crate) fn admit(&self, bytes: u64, threads: usize) -> Result<Share<'_>, String> {
        if HOLDS.with(Cell::get) > 0 {
            return Err(
                "a nested ngspice run: this thread already holds a share of the \
                        ngspice budget, which it cannot release while it waits; run it \
                        through the holder's own share (ngspice::admitted)"
                    .into(),
            );
        }
        let cores = (self.cores)();
        let live = self.gate.when(
            |s| fits(s.held, (bytes, threads), cores, self.budget(s)),
            |_, _| {},
            |s| {
                if s.held.threads == 0 {
                    s.since = (self.available)().unwrap_or(MEMORY + RESERVE);
                }
                s.held.bytes += bytes;
                s.held.threads += threads;
                let live = Arc::new(AtomicU64::new(0));
                s.live.push(live.clone());
                live
            },
        );
        HOLDS.with(|h| h.set(h.get() + 1));
        Ok(Share {
            budget: self,
            bytes,
            threads,
            live,
        })
    }

    /// Count a run of [`crate::ngspice::run`] that ended, and whether its
    /// caller admitted it (`by_caller`). Every run counts, whichever way
    /// it went, after its peak (if it admitted itself) is recorded.
    pub(crate) fn ended(&self, by_caller: bool) {
        if by_caller {
            self.by_caller.fetch_add(1, Ordering::SeqCst);
        }
        self.ended.fetch_add(1, Ordering::SeqCst);
    }

    /// The runs of [`crate::ngspice::run`] that ended, and what is wrong
    /// with them: fewer of them admitted (a peak recorded as `ngspice-<n>`,
    /// or admitted by a caller) than ended, so a run that bypassed the
    /// budget; or a peak above its estimate. A run is admitted before it
    /// ends, and its end is read first, so runs going on other threads do
    /// not fail it.
    pub(crate) fn audit(&self) -> (usize, Vec<String>) {
        let ended = self.ended.load(Ordering::SeqCst);
        let by_caller = self.by_caller.load(Ordering::SeqCst);
        let peaks = self.peaks();
        let own = peaks
            .iter()
            .filter(|p| p.key.starts_with("ngspice-"))
            .count();
        let mut bad = Vec::new();
        if own + by_caller < ended {
            bad.push(format!(
                "{ended} runs ended, {own} admitted by the budget and {by_caller} by their caller"
            ));
        }
        for p in peaks.iter().filter(|p| p.measured > p.estimate) {
            bad.push(format!(
                "{}: peak {} bytes over its estimate {}",
                p.key, p.measured, p.estimate
            ));
        }
        (ended, bad)
    }

    /// Record the peak of a run made.
    pub(crate) fn record(&self, p: Peak) {
        self.gate.change(|s| s.peaks.push(p));
    }

    /// Every run made, with its measured peak (0 where it could not be
    /// measured).
    pub(crate) fn peaks(&self) -> Vec<Peak> {
        self.gate.read(|s| s.peaks.clone())
    }

    /// [`check`] on this budget.
    pub(crate) fn check(&self, ledger: &Ledger) -> (Vec<Peak>, Vec<String>) {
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
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The budget is at most what the host has available less the
    /// reserve; what the held runs use now counts back in.
    #[test]
    fn the_budget_follows_available_memory() {
        let (m, r) = (MEMORY, RESERVE);
        assert_eq!(limit(m + r + 1, m + r + 1, 0), m);
        assert_eq!(limit(m / 2 + r, m + r, 0), m / 2);
        assert_eq!(limit(m + r, m / 2 + r, 0), m / 2);
        // their own use is not counted twice
        assert_eq!(limit(m / 4 + r, m + r, m / 2), m / 4 + m / 2);
        assert_eq!(limit(0, 0, 0), 0);
    }

    /// The admission rule: memory and threads both kept, or nothing held;
    /// a run counts its own threads.
    #[test]
    fn admission_keeps_both_budgets() {
        let t = 4;
        let held = |bytes, threads| Held { bytes, threads };
        let m = MEMORY;
        assert!(fits(held(0, 0), (2 * m, t), 4 * t, m));
        assert!(fits(held(m - MIB, t), (MIB, t), 4 * t, m));
        assert!(!fits(held(m - MIB, t), (2 * MIB, t), 4 * t, m));
        assert!(!fits(held(MIB, t), (MIB, t), 4 * t, MIB));
        assert!(fits(held(MIB, 3 * t), (MIB, t), 4 * t, m));
        assert!(!fits(held(MIB, 4 * t), (MIB, t), 4 * t, m));
        assert!(!fits(held(MIB, 3 * t), (MIB, 2 * t), 4 * t, m));
    }

    /// A nested admission on a thread that holds a share fails at once,
    /// with the reason, even where it would fit (so a full budget cannot
    /// hang it on its own share); another thread is admitted meanwhile,
    /// and the same thread once its share is released.
    #[test]
    fn a_nested_admission_fails_fast() {
        fn two_runs() -> usize {
            8
        }
        let b = Budget::new(two_runs, || None);
        let outer = b.admit(MIB, 4).expect("first");
        let err = b.admit(MIB, 4).map(|_| ()).unwrap_err();
        assert!(err.contains("nested ngspice run"), "{err}");
        std::thread::scope(|s| {
            let other = s.spawn(recant_meter::carry(|| b.admit(MIB, 4).map(|_| ())));
            other.join().expect("thread").expect("another thread");
        });
        drop(outer);
        drop(b.admit(MIB, 4).expect("released"));
    }
}
