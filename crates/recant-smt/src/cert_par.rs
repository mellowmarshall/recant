//! Proving at once (#194): the work of many certificates, or of one
//! certificate's lemmas, on helper threads, bounded per process; and one
//! solver run per query at a time, so tests that need the same lemma at
//! once do not both run it.
//!
//! - [`each`] gives `f` of every item, in the items' order, exactly as a
//!   loop would: the caller works too, and takes helper threads only while
//!   the process holds fewer than [`helpers`]. A caller that gets none
//!   runs the loop itself, so nested calls never wait for a thread.
//! - [`one_at_a_time`] runs `f` for a query's key while no other thread
//!   of the process runs it for the same key. It keeps no answer: the
//!   cache ([`crate::cert_cache`]) is the only place an answer is kept, so
//!   a waiter reads it from there, as from any earlier run.

use std::collections::HashMap;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex, PoisonError};

/// The helper threads this process holds now.
static HELD: AtomicUsize = AtomicUsize::new(0);

/// The most helper threads a process holds at once: its available
/// parallelism (the CPU quota of its cgroup included).
pub fn helpers() -> usize {
    std::thread::available_parallelism().map_or(1, |n| n.get())
}

/// `f` of every item of `items`, in order: on this thread and on up to
/// `items.len() - 1` helper threads, while the process holds fewer than
/// [`helpers`]. The helpers charge this thread's work account
/// ([`recant_meter::carry`]).
pub fn each<T: Sync, R: Send>(items: &[T], f: impl Fn(&T) -> R + Sync) -> Vec<R> {
    let max = helpers();
    let mut got = 0;
    while got + 1 < items.len()
        && HELD
            .try_update(Ordering::SeqCst, Ordering::SeqCst, |h| {
                (h < max).then_some(h + 1)
            })
            .is_ok()
    {
        got += 1;
    }
    if got == 0 {
        return items.iter().map(f).collect();
    }
    let next = AtomicUsize::new(0);
    let out: Vec<Mutex<Option<R>>> = items.iter().map(|_| Mutex::new(None)).collect();
    let work = || {
        loop {
            let i = next.fetch_add(1, Ordering::SeqCst);
            let Some(item) = items.get(i) else { break };
            let r = f(item);
            *out[i].lock().unwrap_or_else(PoisonError::into_inner) = Some(r);
        }
    };
    let release = Release(got);
    std::thread::scope(|s| {
        for _ in 0..got {
            s.spawn(recant_meter::carry(&work));
        }
        work();
    });
    drop(release);
    out.into_iter()
        .map(|m| {
            m.into_inner()
                .unwrap_or_else(PoisonError::into_inner)
                .expect("every item is done")
        })
        .collect()
}

/// Gives back `.0` helper threads on drop, a panic included.
struct Release(usize);

impl Drop for Release {
    fn drop(&mut self) {
        HELD.fetch_sub(self.0, Ordering::SeqCst);
    }
}

/// The queries being run now, by key: a lock each.
type Running = Mutex<HashMap<String, Arc<Mutex<()>>>>;

/// [`one_at_a_time`]'s table, built once per process. It holds locks
/// only, no work or answer, so it charges no account
/// ([`recant_meter::Once`]).
static RUNNING: recant_meter::Once<Running> = recant_meter::Once::new();

/// `f`, while no other thread of this process runs `f` for `key`. A
/// thread that waited runs `f` after the other one, which then finds the
/// answer the other one kept.
pub fn one_at_a_time<R>(key: &str, f: impl FnOnce() -> R) -> R {
    let lock = {
        let mut t = RUNNING
            .get_or_init(Running::default)
            .lock()
            .unwrap_or_else(PoisonError::into_inner);
        t.entry(key.to_string()).or_default().clone()
    };
    let r = {
        let _held = lock.lock().unwrap_or_else(PoisonError::into_inner);
        f()
    };
    let mut t = RUNNING
        .get_or_init(Running::default)
        .lock()
        .unwrap_or_else(PoisonError::into_inner);
    // the last holder removes the entry, its own share dropped under the
    // table's lock: the table holds only queries run now
    drop(lock);
    if t.get(key).is_some_and(|l| Arc::strong_count(l) == 1) {
        t.remove(key);
    }
    r
}
