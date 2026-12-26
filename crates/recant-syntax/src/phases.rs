#![doc = "Zero-overhead scoped phase timing for lex, parse, and static check."]

use std::cell::RefCell;
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, AtomicUsize, Ordering};
use std::time::Instant;

#[doc = "Elapsed microseconds for frontend compiler phases."]
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct PhaseTimings {
    #[doc = "Lexer time in microseconds."]
    pub lex_us: u64,
    #[doc = "Concrete parser and normalization time in microseconds."]
    pub parse_us: u64,
    #[doc = "Semantic, type, reversibility, borrow, and import check time in microseconds."]
    pub check_us: u64,
}

type Slots = Arc<[AtomicU64; 3]>;

static ACTIVE: AtomicUsize = AtomicUsize::new(0);

thread_local! {
    static CURRENT: RefCell<Option<Slots>> = const { RefCell::new(None) };
}

struct Restore {
    prev: Option<Slots>,
    counted: bool,
}

impl Drop for Restore {
    fn drop(&mut self) {
        if self.counted {
            ACTIVE.fetch_sub(1, Ordering::Relaxed);
        }
        CURRENT.with(|cell| {
            *cell.borrow_mut() = self.prev.take();
        });
    }
}

#[doc = "Run `f` while recording frontend phase timings on this thread and any carried parse threads."]
pub fn measure<T>(f: impl FnOnce() -> T) -> (T, PhaseTimings) {
    let slots: Slots = Arc::new([AtomicU64::new(0), AtomicU64::new(0), AtomicU64::new(0)]);
    ACTIVE.fetch_add(1, Ordering::Relaxed);
    let prev = CURRENT.with(|cell| cell.borrow_mut().replace(Arc::clone(&slots)));
    let _restore = Restore {
        prev,
        counted: true,
    };
    let out = f();
    let timings = PhaseTimings {
        lex_us: slots[0].load(Ordering::Relaxed) / 1_000,
        parse_us: slots[1].load(Ordering::Relaxed) / 1_000,
        check_us: slots[2].load(Ordering::Relaxed) / 1_000,
    };
    (out, timings)
}

pub(crate) fn carry<R>(f: impl FnOnce() -> R + Send) -> impl FnOnce() -> R + Send {
    let slots = if ACTIVE.load(Ordering::Relaxed) == 0 {
        None
    } else {
        CURRENT.with(|cell| cell.borrow().clone())
    };
    move || {
        let _restore = slots.map(|s| {
            let prev = CURRENT.with(|cell| cell.borrow_mut().replace(s));
            Restore {
                prev,
                counted: false,
            }
        });
        f()
    }
}

pub(crate) struct PhaseGuard {
    slot: usize,
    start: Instant,
    slots: Slots,
    sub_before: u64,
}

impl Drop for PhaseGuard {
    fn drop(&mut self) {
        let elapsed = u64::try_from(self.start.elapsed().as_nanos()).unwrap_or(u64::MAX);
        let net = if self.slot == 2 {
            let sub_now = self.slots[0]
                .load(Ordering::Relaxed)
                .saturating_add(self.slots[1].load(Ordering::Relaxed));
            elapsed.saturating_sub(sub_now.saturating_sub(self.sub_before))
        } else {
            elapsed
        };
        self.slots[self.slot].fetch_add(net, Ordering::Relaxed);
    }
}

fn enter(slot: usize) -> Option<PhaseGuard> {
    if ACTIVE.load(Ordering::Relaxed) == 0 {
        return None;
    }
    let slots = CURRENT.with(|cell| cell.borrow().clone())?;
    let sub_before = if slot == 2 {
        slots[0]
            .load(Ordering::Relaxed)
            .saturating_add(slots[1].load(Ordering::Relaxed))
    } else {
        0
    };
    Some(PhaseGuard {
        slot,
        start: Instant::now(),
        slots,
        sub_before,
    })
}

pub(crate) fn lex_guard() -> Option<PhaseGuard> {
    enter(0)
}

pub(crate) fn parse_guard() -> Option<PhaseGuard> {
    enter(1)
}

pub(crate) fn check_guard() -> Option<PhaseGuard> {
    enter(2)
}
