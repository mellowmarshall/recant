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
#[path = "bank_cosim_sched_tests.rs"]
mod tests;

#[cfg(test)]
#[path = "bank_cosim_sched_budget_tests.rs"]
mod budget_tests;
