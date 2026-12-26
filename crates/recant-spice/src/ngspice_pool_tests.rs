use super::*;

fn seq(slot: &Option<Slot>) -> u64 {
    match slot.as_ref().map(|s| s.entry) {
        Some(Entry::Waiting { seq }) => seq,
        e => panic!("not waiting: {e:?}"),
    }
}

/// Entries read back as written.
#[test]
fn entries_read_back() {
    for e in [
        Entry::Waiting { seq: 7 },
        Entry::Running {
            bytes: 1 << 30,
            threads: 4,
            holder: 12,
            child: 99,
        },
    ] {
        assert_eq!(Entry::parse(&e.text()), Some(e));
    }
    assert_eq!(Entry::parse(""), None);
    assert_eq!(Entry::parse("waiting 7 extra"), None);
    assert_eq!(Entry::parse("running 1 2 3 4 5"), None);
}

/// A run starts only first in line and where it fits; it sees the
/// other runs' estimates and threads; a slot dropped is free again
/// (its entry left behind does not count), and so is a slot whose file
/// was closed without a drop running (a process that died). Each
/// reading after a release is [`settled`].
#[test]
fn slots_are_held_while_open() {
    let t = TempPool::new("pool-held");
    let p = t.pool();
    let mut a = None;
    assert!(
        p.start(&mut a, (100, 4), |o| *o == Others::default())
            .expect("a")
    );
    let mut b = None;
    let mut seen = Others::default();
    let fits = |o: &Others| {
        seen = *o;
        false
    };
    assert!(!p.start(&mut b, (50, 2), fits).expect("b waits"));
    assert_eq!((seen.bytes, seen.threads, seen.ahead), (100, 4, false));
    let mut c = None;
    assert!(!p.start(&mut c, (1, 1), |_| true).expect("c behind b"));
    drop(a);
    let start = |s: &mut Option<Slot>, run, fits: fn(&Others) -> bool| {
        settled(|| p.start(s, run, fits).expect("start"), |ok| *ok)
    };
    assert!(start(&mut b, (50, 2), |o| o.bytes == 0), "b");
    assert!(start(&mut c, (1, 1), |o| o.threads == 2), "c");
    let Some(Slot { file, .. }) = b.take() else {
        panic!("b holds a slot")
    };
    drop(file);
    let mut d = None;
    assert!(start(&mut d, (1, 1), |o| o.threads == 1), "d");
}

/// The oldest waiting run's process dies (its file closed by the
/// kernel): its place, left in the free slot, holds no one back, and
/// the next run starts.
#[test]
fn a_dead_waiting_run_leaves_the_line() {
    let t = TempPool::new("pool-dead-waiting");
    let p = t.pool();
    let mut oldest = None;
    assert!(!p.start(&mut oldest, (1, 1), |_| false).expect("waits"));
    let mut next = None;
    assert!(!p.start(&mut next, (1, 1), |_| true).expect("behind"));
    let Some(Slot { file, .. }) = oldest.take() else {
        panic!("a slot")
    };
    drop(file);
    let next = settled(
        || p.start(&mut next, (1, 1), |o| !o.ahead).expect("next"),
        |ok| *ok,
    );
    assert!(next, "next");
}

/// A counter lost (a writer killed between truncating and writing
/// it) gives no place twice: a new place is past every held one.
#[test]
fn a_lost_counter_gives_no_place_twice() {
    let t = TempPool::new("pool-counter");
    let p = t.pool();
    let (mut a, mut b, mut c) = (None, None, None);
    assert!(!p.start(&mut a, (1, 1), |_| false).expect("a"));
    assert!(!p.start(&mut b, (1, 1), |_| false).expect("b"));
    std::fs::write(t.0.join("lock"), "").expect("lost counter");
    assert!(!p.start(&mut c, (1, 1), |_| true).expect("c behind"));
    assert_eq!((seq(&a), seq(&b), seq(&c)), (1, 2, 3));
}

/// A copy of a slot's file (ngspice's standard input) holds the slot,
/// with its entry, after the slot itself is dropped, until it closes.
#[test]
fn a_copy_of_a_slot_holds_it() {
    let t = TempPool::new("pool-copy");
    let p = t.pool();
    let mut a = None;
    assert!(p.start(&mut a, (100, 4), |_| true).expect("a"));
    let copy = a.as_ref().expect("a slot").dup().expect("dup");
    drop(a);
    let mut seen = Others::default();
    let mut b = None;
    p.start(&mut b, (1, 1), |o| {
        seen = *o;
        false
    })
    .expect("b");
    assert_eq!((seen.bytes, seen.threads), (100, 4));
    drop(copy);
    let b = settled(
        || p.start(&mut b, (1, 1), |o| o.threads == 0).expect("b"),
        |ok| *ok,
    );
    assert!(b, "b");
}

/// Polling held slots skips missing slot files without eagerly creating
/// all 64 slot files on disk.
#[test]
fn held_does_not_create_missing_slot_files() {
    let t = TempPool::new("pool-no-create");
    let p = t.pool();
    assert!(p.entries().expect("entries").is_empty());
    assert_eq!(p.others().expect("others"), Others::default());
    assert!(!t.0.join("slot-00").exists());
    assert!(!t.0.join("slot-63").exists());
    let mut a = None;
    assert!(p.start(&mut a, (100, 4), |_| true).expect("a"));
    assert_eq!(p.others().expect("others").bytes, 100);
    assert!(t.0.join("slot-00").is_file());
    assert!(!t.0.join("slot-01").exists());
    assert!(!t.0.join("slot-63").exists());
}

/// `Pool::child` updates only slots held by this process and skips
/// missing or foreign-owned slot files without creating or corrupting them.
#[test]
fn child_verifies_holder_pid_before_rewriting() {
    let t = TempPool::new("pool-child-holder");
    let p = t.pool();
    p.child(5, 99).expect("missing slot ignored");
    assert!(!t.0.join("slot-05").exists());

    let foreign_pid = std::process::id().wrapping_add(1).max(1);
    let foreign = Entry::Running {
        bytes: 200,
        threads: 2,
        holder: foreign_pid,
        child: 42,
    };
    let slot0 = t.0.join("slot-00");
    std::fs::write(&slot0, foreign.text()).expect("write foreign");
    p.child(0, 99).expect("foreign slot skipped");
    let kept = Entry::parse(&std::fs::read_to_string(&slot0).expect("read")).expect("parse");
    assert_eq!(kept, foreign);

    let own = Entry::Running {
        bytes: 200,
        threads: 2,
        holder: std::process::id(),
        child: 42,
    };
    std::fs::write(&slot0, own.text()).expect("write own");
    p.child(0, 99).expect("own slot updated");
    let updated = Entry::parse(&std::fs::read_to_string(&slot0).expect("read")).expect("parse");
    assert_eq!(
        updated,
        Entry::Running {
            bytes: 200,
            threads: 2,
            holder: std::process::id(),
            child: 99,
        }
    );
}
