//! Proving at once (#194): the work of many certificates, or of one
//! certificate's lemmas, on helper threads, bounded per process; and one
//! solver run per query at a time, so tests that need the same lemma at
//! once do not both run it.
//!
//! - [`each`] (from [`recant_meter::par`]) gives `f` of every item, in the
//!   items' order, bounded per process by [`helpers`] (`RECANT_CERT_HELPERS`,
//!   #511).
//! - [`one_at_a_time`] runs `f` for a query's key while no other thread
//!   of the process runs it for the same key. It keeps no answer: the
//!   cache ([`crate::cert_cache`]) is the only place an answer is kept, so
//!   a waiter reads it from there, as from any earlier run.

pub use recant_meter::par::{HELPERS_VAR, each, helper_count, helpers};
use std::collections::HashMap;
use std::sync::{Arc, Mutex, PoisonError};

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
