//! Deterministic work meters (scripts/ship/tiers.md, #173). Each engine
//! counts its own work in a [`Unit`] that is the same on every host: an
//! emulator step, an interpreter step, a byte of an SMT query. The test
//! tiers are bounded by this work, not by seconds: a heavy test declares
//! its budget once, in [`budgets::BUDGETS`], and starts it with
//! [`budget!`]; it fails when it spends more, or less than half. The tier
//! check (`crates/recant-cli/tests/cli/budgets.rs`) sums the budgets of
//! each tier against [`budgets::TIER_LIMITS`].
//!
//! **Accounts.** The work is charged to the account of the thread that
//! does it. A budget installs a fresh account on its test's thread, so
//! tests that run in parallel never mix their counts. A thread spawned
//! with [`carry`] charges its parent's account; the tier check refuses a
//! thread spawn in the workspace that does not use it. A value built once
//! and shared ([`Once`]) charges its building's work to every reader, so
//! the count does not depend on which test built it first.
//!
//! **Shares.** A thread that holds a share of a host budget (an ngspice
//! run's, issue #342) is marked ([`hold_share`]), and [`carry`] carries the
//! mark to the threads it spawns: a run on such a thread must not wait for
//! the same budget, whose share its own lineage releases only after it, so
//! the budget refuses it at once ([`share_held`]).
//!
//! **Cost.** An engine counts in a local integer and charges once a run
//! (one thread-local read and one atomic add), never in its hot loop.
//!
//! **What a unit bounds.** `Emu`, `Interp`, `Egraph`, `Core` and `Route`
//! count steps; the others count the size of what an engine reads or
//! writes (bytes, instructions). Work repeated is caught in every unit;
//! an engine made slower on the same input is caught only by the step
//! units.

pub mod budgets;

use std::cell::{Cell, RefCell};
use std::marker::PhantomData;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, OnceLock};

/// A unit of deterministic work, each counted by its own engine.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Unit {
    /// A PISA-T instruction run by `recant_emu::step::run`.
    Emu,
    /// An activation step of the R-MIR interpreter (`recant_mir::interp::run`).
    Interp,
    /// A byte of SMT-LIB query text built or scanned by recant-smt (`smtlib::Script`,
    /// `lift_pieces::query`, `mul_lemmas::abstract_product_lemmas_within`).
    Query,
    /// An e-graph node added or a rule match found (recant-opt saturation).
    Egraph,
    /// A byte of Recant source read by `recant_syntax::parse::parse`.
    Parse,
    /// A PISA-T instruction emitted by `recant_backend::compile`.
    Compile,
    /// An LLVM instruction lifted by `recant_lift::lift`, after unrolling,
    /// each attempt.
    Lift,
    /// A byte compressed by the recant-workloads deflater.
    Deflate,
    /// A byte piped to or from an external tool (GNU gzip), counted by
    /// the test code that pipes it: the tool's own work is not metered.
    Extern,
    /// A cycle of the Recant-Core pipeline model (`recant_core_model`).
    Core,
    /// A placement attempt of the layout router: a depth-first search
    /// step (`recant_layout::search`), or in a negotiated reroute
    /// (`recant_layout::negotiate`) a way an access tries, a bridge place
    /// tried or a shape priced against the other nets.
    Route,
    /// A step of a test's own exhaustive runner (a statement it runs or a
    /// result it evaluates, without `recant_mir::interp`), counted and
    /// charged by the test code: recant-lift's division sweeps
    /// (`tests/divisions.rs`, #377). Kept apart from `Interp` so the sweeps do
    /// not widen the interpreter's tier limit.
    Sweep,
    /// A byte of LLVM IR text given to the lifter's reader gate
    /// (`recant_lift::gate`), each text gated.
    LiftIr,
    /// A byte of LLVM IR text given to the checker's reader gate
    /// (`recant_smt::llvm_ir::gate`), each text gated.
    SmtIr,
    /// A time step of the bank circuit model (`recant_spice::bank_sim::run`),
    /// counted locally and charged once at return.
    Bank,
    /// A byte of PWL source text built by `recant_spice::clocks::pwl`,
    /// charged once a call.
    Deck,
    /// An item of SPICE deck text scanned: a netlist line scanned by
    /// `recant_spice::s2lal_gates::Netlist::retap`, or a `(t, v)` point parsed
    /// by `recant_spice::bank_steady::pwl_points`, charged once a call.
    DeckScan,
    /// A child `recant` process started by the CLI test helper
    /// (`recant-cli/tests/cli/support.rs::ran`), charged once a run when the
    /// calling test has an account.
    Child,
}

/// Every unit, in the order of a [`Work`].
pub const UNITS: [Unit; 18] = [
    Unit::Emu,
    Unit::Interp,
    Unit::Query,
    Unit::Egraph,
    Unit::Parse,
    Unit::Compile,
    Unit::Lift,
    Unit::Deflate,
    Unit::Extern,
    Unit::Core,
    Unit::Route,
    Unit::Sweep,
    Unit::LiftIr,
    Unit::SmtIr,
    Unit::Bank,
    Unit::Deck,
    Unit::DeckScan,
    Unit::Child,
];

impl Unit {
    fn index(self) -> usize {
        self as usize
    }

    /// The unit's name (matches `Debug`).
    pub const fn name(self) -> &'static str {
        match self {
            Unit::Emu => "Emu",
            Unit::Interp => "Interp",
            Unit::Query => "Query",
            Unit::Egraph => "Egraph",
            Unit::Parse => "Parse",
            Unit::Compile => "Compile",
            Unit::Lift => "Lift",
            Unit::Deflate => "Deflate",
            Unit::Extern => "Extern",
            Unit::Core => "Core",
            Unit::Route => "Route",
            Unit::Sweep => "Sweep",
            Unit::LiftIr => "LiftIr",
            Unit::SmtIr => "SmtIr",
            Unit::Bank => "Bank",
            Unit::Deck => "Deck",
            Unit::DeckScan => "DeckScan",
            Unit::Child => "Child",
        }
    }

    fn from_name(name: &str) -> Option<Unit> {
        UNITS.iter().copied().find(|u| u.name() == name)
    }
}

/// Work spent, one count per [`Unit`].
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Work(pub [u64; UNITS.len()]);

impl Work {
    /// The count of `u`.
    pub fn get(&self, u: Unit) -> u64 {
        self.0[u.index()]
    }
}

/// The counts of one budget, shared by the threads it carries to.
type Account = Arc<[AtomicU64; UNITS.len()]>;

thread_local! {
    static ACCOUNT: RefCell<Option<Account>> = const { RefCell::new(None) };
    static SHARE: Cell<bool> = const { Cell::new(false) };
}

/// This thread marked as holding a share of a host budget, until dropped
/// (on this thread: it is not `Send`).
pub struct ShareHeld {
    prev: bool,
    _thread: PhantomData<*const ()>,
}

impl Drop for ShareHeld {
    fn drop(&mut self) {
        SHARE.with(|h| h.set(self.prev));
    }
}

/// Mark this thread as holding a share of a host budget while the guard
/// lives ([`share_held`]).
pub fn hold_share() -> ShareHeld {
    ShareHeld {
        prev: SHARE.with(|h| h.replace(true)),
        _thread: PhantomData,
    }
}

/// Whether this thread, or a thread it was carried from ([`carry`]),
/// holds a share of a host budget.
pub fn share_held() -> bool {
    SHARE.with(Cell::get)
}

fn fresh() -> Account {
    Arc::new(std::array::from_fn(|_| AtomicU64::new(0)))
}

fn read(a: &Account) -> Work {
    Work(std::array::from_fn(|i| a[i].load(Ordering::Relaxed)))
}

/// Charge `n` of `u` to this thread's account (none: nothing to charge).
pub fn charge(u: Unit, n: u64) {
    ACCOUNT.with(|a| {
        if let Some(a) = &*a.borrow() {
            a[u.index()].fetch_add(n, Ordering::Relaxed);
        }
    });
}

/// Whether this thread currently has an account (`Budget` or `measure`).
pub fn active() -> bool {
    ACCOUNT.with(|a| a.borrow().is_some())
}

/// Format each non-zero unit of `w` as `<Unit> <count>\n`.
pub fn write_work(w: &Work) -> String {
    let mut out = String::new();
    for u in UNITS {
        let n = w.get(u);
        if n > 0 {
            out += &format!("{} {n}\n", u.name());
        }
    }
    out
}

/// Parse an account written by [`write_work`]; any malformed line is an error.
pub fn read_work(text: &str) -> Result<Work, String> {
    let mut w = Work::default();
    for (idx, line) in text.lines().enumerate() {
        let (name, count) = line
            .split_once(' ')
            .ok_or_else(|| format!("line {}: expected `<unit> <count>`, got {line:?}", idx + 1))?;
        let u = Unit::from_name(name)
            .ok_or_else(|| format!("line {}: unknown unit {name:?}", idx + 1))?;
        let n: u64 = count
            .parse()
            .map_err(|e| format!("line {}: bad count {count:?}: {e}", idx + 1))?;
        let slot = &mut w.0[u.index()];
        *slot = slot
            .checked_add(n)
            .ok_or_else(|| format!("line {}: overflow for {name}", idx + 1))?;
    }
    Ok(w)
}

/// Charge all non-zero counts in `w` to this thread's account.
pub fn charge_work(w: &Work) {
    charge_all(w);
}

fn charge_all(w: &Work) {
    for u in UNITS {
        if w.get(u) > 0 {
            charge(u, w.get(u));
        }
    }
}

/// Put `next` as this thread's account; the one it replaces.
fn swap(next: Option<Account>) -> Option<Account> {
    ACCOUNT.with(|a| std::mem::replace(&mut *a.borrow_mut(), next))
}

/// Puts the replaced account back on drop, a panic included.
struct Restore(Option<Option<Account>>);

impl Drop for Restore {
    fn drop(&mut self) {
        if let Some(prev) = self.0.take() {
            swap(prev);
        }
    }
}

/// Run `f` on a fresh account: its result and the work it spent, which
/// is charged to the account it ran in as well.
pub fn measure<R>(f: impl FnOnce() -> R) -> (R, Work) {
    let acct = fresh();
    let restore = Restore(Some(swap(Some(acct.clone()))));
    let r = f();
    drop(restore);
    let w = read(&acct);
    charge_all(&w);
    (r, w)
}

/// `f`, to run on another thread: it charges the account of the thread
/// that calls `carry` (`s.spawn(carry(|| ..))`), and holds its share mark
/// ([`share_held`]). Both are taken when `carry` is called, not when the
/// thread starts.
pub fn carry<R>(f: impl FnOnce() -> R + Send) -> impl FnOnce() -> R + Send {
    let acct = ACCOUNT.with(|a| a.borrow().clone());
    let share = share_held();
    move || {
        let _restore = Restore(Some(swap(acct)));
        let _share = share.then(hold_share);
        f()
    }
}

/// A value built once and shared between threads, as a `OnceLock`; each
/// reader that did not build it is charged the work of its building.
pub struct Once<T>(OnceLock<(T, Work)>);

impl<T> Once<T> {
    /// Not built yet.
    pub const fn new() -> Self {
        Once(OnceLock::new())
    }

    /// The value, when it is built. The reader is charged its building,
    /// as a reader of [`Once::get_or_init`] that did not build it (so the
    /// builder that reads it again here is charged twice).
    pub fn get(&self) -> Option<&T> {
        let (v, w) = self.0.get()?;
        charge_all(w);
        Some(v)
    }

    /// The value, built by `f` on the first call.
    pub fn get_or_init(&self, f: impl FnOnce() -> T) -> &T {
        let mut built = false;
        let (v, w) = self.0.get_or_init(|| {
            built = true;
            measure(f)
        });
        if !built {
            charge_all(w);
        }
        v
    }
}

impl<T> Default for Once<T> {
    fn default() -> Self {
        Self::new()
    }
}

/// A running budget: its test's thread charges a fresh account, which is
/// checked against the test's entry in [`budgets::BUDGETS`] on drop.
pub struct Budget {
    name: &'static str,
    limit: Work,
    acct: Account,
    restore: Restore,
}

/// The declared budget of the test `name`.
pub fn declared(name: &str) -> Option<Work> {
    let (_, b) = budgets::BUDGETS.iter().find(|(n, _)| *n == name)?;
    let mut w = Work::default();
    for (u, n) in *b {
        w.0[u.index()] = *n;
    }
    Some(w)
}

impl Budget {
    /// Start the budget of the test `name` (its function's name).
    pub fn start(name: &'static str) -> Budget {
        let limit = declared(name)
            .unwrap_or_else(|| panic!("{name}: no budget in recant_meter::budgets::BUDGETS"));
        let acct = fresh();
        let restore = Restore(Some(swap(Some(acct.clone()))));
        Budget {
            name,
            limit,
            acct,
            restore,
        }
    }

    /// The units where `spent` is past `limit`, or under half of it.
    pub fn misses(spent: &Work, limit: &Work) -> Vec<String> {
        UNITS
            .iter()
            .filter(|u| spent.get(**u) > limit.get(**u) || spent.get(**u) < limit.get(**u) / 2)
            .map(|u| format!("{u:?}: spent {}, budget {}", spent.get(*u), limit.get(*u)))
            .collect()
    }
}

impl Drop for Budget {
    fn drop(&mut self) {
        drop(Restore(self.restore.0.take()));
        // a carried thread still running would charge after the check
        let live = Arc::strong_count(&self.acct) - 1;
        if live > 0 && !std::thread::panicking() {
            panic!("{}: {live} carried threads outlive the budget", self.name);
        }
        let spent = read(&self.acct);
        let shown: Vec<String> = UNITS
            .iter()
            .filter(|u| spent.get(**u) > 0)
            .map(|u| format!("{u:?} {}", spent.get(*u)))
            .collect();
        println!("budget: {}: spent {}", self.name, shown.join(", "));
        let misses = Budget::misses(&spent, &self.limit);
        if !misses.is_empty() && !std::thread::panicking() {
            panic!(
                "{}: work out of its budget (recant_meter::budgets::BUDGETS; past it, or under half): {misses:?}",
                self.name
            );
        }
    }
}

/// Start the budget of the enclosing test function, named by its path:
/// `let _budget = recant_meter::budget!();` as its first line.
#[macro_export]
macro_rules! budget {
    () => {{
        fn here() {}
        let path = ::std::any::type_name_of_val(&here);
        let path = path.strip_suffix("::here").expect("a function path");
        $crate::Budget::start(path.rsplit("::").next().expect("a name"))
    }};
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The work of a carried thread and of a shared value is charged to
    /// the budget's account; a thread spawned without `carry` is not.
    #[test]
    fn carried_threads_and_shared_values_are_charged() {
        static SHARED: Once<u32> = Once::new();
        let ((), first) = measure(|| {
            SHARED.get_or_init(|| {
                charge(Unit::Emu, 5);
                1
            });
        });
        let ((), again) = measure(|| {
            SHARED.get_or_init(|| 2);
        });
        assert_eq!((first.get(Unit::Emu), again.get(Unit::Emu)), (5, 5));
        let ((), w) = measure(|| {
            std::thread::scope(|s| {
                s.spawn(carry(|| charge(Unit::Query, 7)));
                s.spawn(|| charge(Unit::Query, 100)); // not carried: lost
            });
        });
        assert_eq!(w.get(Unit::Query), 7);
    }

    /// A share mark holds on its thread while its guard lives, and on the
    /// threads carried from it, a carry's own thread's included, but not
    /// on a thread spawned without `carry` or carried after the guard.
    #[test]
    fn a_share_mark_is_carried() {
        assert!(!share_held());
        let held = hold_share();
        assert!(share_held());
        std::thread::scope(|s| {
            let carried = s.spawn(carry(|| {
                let inner = s.spawn(carry(share_held));
                (share_held(), inner.join().expect("inner"))
            }));
            assert_eq!(carried.join().expect("carried"), (true, true));
            assert!(!s.spawn(share_held).join().expect("bare"));
        });
        drop(held);
        assert!(!share_held());
        std::thread::scope(|s| assert!(!s.spawn(carry(share_held)).join().expect("after")));
    }

    /// A spend past the budget, or under half of it, misses; at the
    /// budget or at half it does not.
    #[test]
    fn a_spend_out_of_its_budget_misses() {
        let w = |n| {
            let mut w = Work::default();
            w.0[0] = n;
            w
        };
        assert!(Budget::misses(&w(10), &w(10)).is_empty());
        assert!(Budget::misses(&w(5), &w(10)).is_empty());
        assert_eq!(Budget::misses(&w(11), &w(10)).len(), 1);
        assert_eq!(Budget::misses(&w(4), &w(10)).len(), 1);
        assert_eq!(Budget::misses(&w(1), &w(0)).len(), 1);
    }

    #[test]
    fn unit_names_and_work_serialization_roundtrip() {
        for u in UNITS {
            assert_eq!(format!("{u:?}"), u.name());
            assert_eq!(Unit::from_name(u.name()), Some(u));
        }
        let mut w = Work::default();
        assert_eq!(write_work(&w), "");
        assert_eq!(read_work("").expect("empty"), w);
        w.0[Unit::Parse.index()] = 881;
        w.0[Unit::LiftIr.index()] = 123_456;
        w.0[Unit::DeckScan.index()] = 42;
        let text = write_work(&w);
        assert_eq!(text, "Parse 881\nLiftIr 123456\nDeckScan 42\n");
        assert_eq!(read_work(&text).expect("roundtrip"), w);
        for bad in ["Parse", "Nope 1", "Parse abc", "Parse -1", "Parse 1\n\n"] {
            assert!(read_work(bad).is_err(), "{bad:?}");
        }
    }

    #[test]
    fn active_reports_whether_thread_has_an_account() {
        assert!(!active());
        let (inside, w) = measure(|| {
            charge(Unit::Child, 1);
            active()
        });
        assert!(inside);
        assert_eq!(w.get(Unit::Child), 1);
        assert!(!active());
    }
}
