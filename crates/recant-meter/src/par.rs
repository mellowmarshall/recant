//! Bounded helper-thread parallelism (#194, #511, #904): run `f` on every item
//! of a slice, in the items' order, on the calling thread plus up to
//! [`helpers`] process-wide helper threads.
//!
//! - [`each`] returns `f` of every item in input order, exactly as a loop would:
//!   the caller works too, and takes helper threads only while the process holds
//!   fewer than [`helpers`]. A caller that gets none runs the loop itself, so
//!   nested calls never wait for a thread or deadlock. Each worker tries again
//!   for a helper before each item it takes (#218), so a call that started while
//!   every helper was held gets them as they are given back, not only at its
//!   start. Only who runs an item changes, never what it gives.
//! - Every helper thread carries the caller's work account via
//!   [`crate::carry`].

use crate as recant_meter;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Mutex, PoisonError};

/// The helper threads this process holds now.
static HELD: AtomicUsize = AtomicUsize::new(0);

/// The environment variable that sets [`helpers`] (#511): a positive
/// count. Unset, the count is the available parallelism, as before; a host
/// whose budget is below its CPU count sets it (a cold run takes one
/// solver process per helper and one for the caller).
pub const HELPERS_VAR: &str = "RECANT_CERT_HELPERS";

/// The most helper threads a process holds at once: [`HELPERS_VAR`] when
/// it is set, else the available parallelism (the CPU quota of its cgroup
/// included). A value that is not a positive count stops the process: a
/// host that set a budget never runs past it by a typing error.
pub fn helpers() -> usize {
    // read once per process: every worker asks before each item (#218)
    *MAX.get_or_init(|| {
        let cpus = std::thread::available_parallelism().map_or(1, |n| n.get());
        // the name is written out here (it is `HELPERS_VAR`), so that the repository's
        // env-read command (`scripts/fleet/env_reads.py`) finds this read
        helper_count(std::env::var("RECANT_CERT_HELPERS").ok().as_deref(), cpus)
            .unwrap_or_else(|e| panic!("{e}"))
    })
}

/// The helper count from [`HELPERS_VAR`]'s value `var` (`None`: unset), or
/// `cpus` when unset; `Err` when `var` is no positive count.
pub fn helper_count(var: Option<&str>, cpus: usize) -> Result<usize, String> {
    match var.map(|v| v.parse::<usize>()) {
        None => Ok(cpus),
        Some(Ok(n)) if n > 0 => Ok(n),
        Some(_) => Err(format!("{HELPERS_VAR} is not a positive count: {var:?}")),
    }
}

/// [`helpers`], read once per process. It holds a number only, no work or
/// answer, so it charges no account ([`recant_meter::Once`]).
static MAX: recant_meter::Once<usize> = recant_meter::Once::new();

/// `f` of every item of `items`, in order: on this thread and on up to
/// `items.len() - 1` helper threads, each taken while the process holds
/// fewer than [`helpers`] and an item is left for it, at the start or as
/// any worker takes an item. The helpers charge this thread's work account
/// ([`recant_meter::carry`]).
pub fn each<T: Sync, R: Send>(items: &[T], f: impl Fn(&T) -> R + Sync) -> Vec<R> {
    if items.len() < 2 {
        return items.iter().map(f).collect();
    }
    let work = Work {
        items,
        f: &f,
        next: AtomicUsize::new(0),
        helpers: AtomicUsize::new(0),
        out: items.iter().map(|_| Mutex::new(None)).collect(),
    };
    std::thread::scope(|s| work.run(s));
    work.out
        .into_iter()
        .map(|m| {
            m.into_inner()
                .unwrap_or_else(PoisonError::into_inner)
                .expect("every item is done")
        })
        .collect()
}

/// The shared state of one [`each`] call.
struct Work<'a, T, R, F> {
    items: &'a [T],
    f: &'a F,
    /// The next item not taken.
    next: AtomicUsize,
    /// The helper threads this call holds.
    helpers: AtomicUsize,
    out: Vec<Mutex<Option<R>>>,
}

impl<'a, T: Sync, R: Send, F: Fn(&T) -> R + Sync> Work<'a, T, R, F> {
    /// Take items until none is left; before each, take one more helper
    /// when one is free and an item is left for it.
    fn run<'s>(&'s self, s: &'s std::thread::Scope<'s, '_>) {
        loop {
            self.grow(s);
            let i = self.next.fetch_add(1, Ordering::SeqCst);
            let Some(item) = self.items.get(i) else { break };
            let r = (self.f)(item);
            *self.out[i].lock().unwrap_or_else(PoisonError::into_inner) = Some(r);
        }
    }

    /// One more helper running [`Work::run`], when the items not taken are
    /// more than this call's helpers and the process holds fewer than
    /// [`helpers`].
    fn grow<'s>(&'s self, s: &'s std::thread::Scope<'s, '_>) {
        let left = self
            .items
            .len()
            .saturating_sub(self.next.load(Ordering::SeqCst));
        let mine = self
            .helpers
            .try_update(Ordering::SeqCst, Ordering::SeqCst, |h| {
                (h + 1 < left).then_some(h + 1)
            });
        if mine.is_err() {
            return;
        }
        let max = helpers();
        let held = HELD.try_update(Ordering::SeqCst, Ordering::SeqCst, |h| {
            (h < max).then_some(h + 1)
        });
        if held.is_err() {
            self.helpers.fetch_sub(1, Ordering::SeqCst);
            return;
        }
        // made before the spawn, so a spawn that fails gives it back too
        let release = Release;
        s.spawn(recant_meter::carry(move || {
            let _release = release;
            self.run(s);
        }));
    }
}

/// Gives back one helper thread on drop, a panic included.
struct Release;

impl Drop for Release {
    fn drop(&mut self) {
        HELD.fetch_sub(1, Ordering::SeqCst);
    }
}

#[cfg(test)]
mod tests {
    use super::{HELD, each, helper_count, helpers};
    use std::sync::atomic::Ordering;
    use std::sync::{Condvar, Mutex};
    use std::time::Duration;

    /// The knob (#511): unset, the CPU count; a positive count, that
    /// count; anything else refused by name.
    #[test]
    fn the_helper_count_is_the_knob_or_the_cpus() {
        assert_eq!(helper_count(None, 20), Ok(20));
        assert_eq!(helper_count(Some("3"), 20), Ok(3));
        assert_eq!(helper_count(Some("64"), 20), Ok(64));
        for bad in ["0", "", " 3", "3 ", "-1", "three", "2.5"] {
            let e = helper_count(Some(bad), 20).expect_err(bad);
            assert!(
                e.starts_with("RECANT_CERT_HELPERS is not a positive count"),
                "{e}"
            );
        }
    }

    /// In order, nested too; and a call that starts while every helper
    /// is held takes one once they are given back (#218): items 1 and 2
    /// each wait for the other, so they meet only when two threads run
    /// them at once. One test, so no other call of this binary takes the
    /// helpers given back. The wait has a hang guard only; its expiry is
    /// a failure.
    #[test]
    fn each_gives_the_loops_results_and_takes_helpers_given_back() {
        let items: Vec<u32> = (0..64).collect();
        let got = each(&items, |i| each(&items[..8], |j| i * 100 + j));
        let want: Vec<Vec<u32>> = items
            .iter()
            .map(|i| items[..8].iter().map(|j| i * 100 + j).collect())
            .collect();
        assert_eq!(got, want);
        assert_eq!(each(&[] as &[u32], |i| *i), Vec::<u32>::new());
        assert_eq!(each(&[7u32], |i| *i), vec![7]);

        let max = helpers();
        HELD.fetch_add(max, Ordering::SeqCst);
        let met = (Mutex::new(0), Condvar::new());
        let got = each(&[0, 1, 2], |i| {
            if *i == 0 {
                HELD.fetch_sub(max, Ordering::SeqCst);
                return true;
            }
            let (n, cv) = &met;
            let mut n = n.lock().expect("lock");
            *n += 1;
            cv.notify_all();
            let (n, _) = cv
                .wait_timeout_while(n, Duration::from_secs(60), |n| *n < 2)
                .expect("lock");
            *n >= 2
        });
        assert_eq!(got, vec![true, true, true], "items 1 and 2 ran at once");
    }
}
