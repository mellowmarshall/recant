//! The record run of the certificates lock ([`crate::cert_lock`]): a
//! solver handle with a [`Recorder`] (`solver::Z3::recording`) writes a
//! row for every query it asks (`crate::cert_cache::Cache::output`) and
//! for every certificate it decides (`crate::cert::prove_first`, through
//! [`Frame`] and [`row`]) to a file of its own in the record directory;
//! [`merge`] makes the lock of every file there. Only the lock tool
//! (`recant-certs-lock`) and the suites' test support make a recorder.

use crate::cert::{Certificate, Outcome};
use crate::cert_lock::{CertRow, Lock, Ref, Status, cert_hash, cut, escape, hash, solver_line};
use crate::lift_pieces::{self, Refine};
use crate::solver::Z3;
use std::cell::RefCell;
use std::collections::BTreeMap;
use std::io::Write;
use std::path::Path;
use std::sync::Mutex;
use std::sync::atomic::{AtomicUsize, Ordering};

/// Where one suite test's rows go, and whether its queries are asked of
/// the solver again with no cache (the verify run).
#[derive(Debug)]
pub struct Recorder {
    test: String,
    target: String,
    fresh: bool,
    file: Mutex<std::fs::File>,
}

/// A count of the recorders this process has made, for their files' names.
static FILES: AtomicUsize = AtomicUsize::new(0);

thread_local! {
    /// The queries each open [`Frame`] of this thread has read, innermost last.
    static FRAMES: RefCell<Vec<Vec<Ref>>> = const { RefCell::new(Vec::new()) };
}

impl Recorder {
    /// A recorder of the suite test `test`, which reads IR of `target`,
    /// writing to a new file in `dir`; `fresh`: every query is asked of
    /// the solver again, with no cache.
    pub fn new(dir: &Path, test: &str, target: &str, fresh: bool) -> Result<Recorder, String> {
        let n = FILES.fetch_add(1, Ordering::Relaxed);
        let path = dir.join(format!("{}-{n}.rows", std::process::id()));
        let file = std::fs::File::create(&path).map_err(|e| format!("{}: {e}", path.display()))?;
        Ok(Recorder {
            test: test.to_string(),
            target: target.to_string(),
            fresh,
            file: Mutex::new(file),
        })
    }

    /// Are the queries asked of the solver again, with no cache?
    pub(crate) fn fresh(&self) -> bool {
        self.fresh
    }

    fn line(&self, line: String) {
        let mut f = self.file.lock().unwrap_or_else(|e| e.into_inner());
        // a row that cannot be written fails the record run at its merge
        if f.write_all(line.as_bytes()).is_err() {
            panic!("the record file of {} cannot be written", self.test);
        }
    }

    /// `query`, asked at `rlimit`, printed `output`.
    pub(crate) fn asked(&self, query: &str, rlimit: u64, output: &str) {
        let h = hash(query);
        FRAMES.with(|f| {
            if let Some(top) = f.borrow_mut().last_mut() {
                top.push((h.clone(), rlimit));
            }
        });
        self.line(format!("Q\t{h}\t{rlimit}\t{}\n", escape(&cut(output))));
    }
}

/// The queries one certificate's own decision reads, on this thread
/// (its lemmas and parts open frames of their own).
pub(crate) struct Frame {
    open: bool,
}

impl Frame {
    /// A frame, when `z3` records.
    pub(crate) fn open(z3: &Z3) -> Frame {
        let open = z3.recorder().is_some();
        if open {
            FRAMES.with(|f| f.borrow_mut().push(Vec::new()));
        }
        Frame { open }
    }

    /// The queries read since it opened.
    pub(crate) fn close(mut self) -> Vec<Ref> {
        self.open = false;
        FRAMES.with(|f| f.borrow_mut().pop()).unwrap_or_default()
    }
}

impl Drop for Frame {
    fn drop(&mut self) {
        if self.open {
            FRAMES.with(|f| f.borrow_mut().pop());
        }
    }
}

/// The rows `cert`'s verdict was split into (`crate::lift_pieces::by_halves`):
/// its fallback by steps when its own verdict is not proved, or its
/// halves and their coverage when it is undecided.
fn parts(cert: &Certificate, own: &Outcome, rlimit: u64) -> Vec<(char, Ref)> {
    match cert.refine.as_deref() {
        Some(Refine::Steps(fb)) if *own != Outcome::Proved => vec![('s', (cert_hash(fb), rlimit))],
        _ if matches!(own, Outcome::Unknown(_)) => lift_pieces::split(cert)
            .unwrap_or_default()
            .iter()
            .map(|p| {
                (
                    if p.refine.is_some() { 'r' } else { 'c' },
                    (cert_hash(p), rlimit),
                )
            })
            .collect(),
        _ => Vec::new(),
    }
}

/// Record `cert`, decided at `rlimit` with the verdict `last`, its own
/// decision `own` having read `asked`.
pub(crate) fn row(
    z3: &Z3,
    cert: &Certificate,
    rlimit: u64,
    asked: Vec<Ref>,
    own: &Outcome,
    last: &Outcome,
) {
    let Some(rec) = z3.recorder() else {
        return;
    };
    let lemmas: Vec<Ref> = cert.lemmas.iter().map(|l| (cert_hash(l), rlimit)).collect();
    let row = CertRow {
        test: rec.test.clone(),
        claim: format!("{:?}", cert.claim),
        target: rec.target.clone(),
        name: cert.name.replace(['\t', '\n'], " "),
        ordinal: 0,
        key: (cert_hash(cert), rlimit),
        status: Status::of(last),
        asked,
        lemmas,
        parts: parts(cert, own, rlimit),
    };
    let one = crate::cert_lock::render(&Lock {
        certs: vec![row],
        ..Lock::default()
    });
    rec.line(
        one.lines()
            .filter(|l| l.starts_with("C\t"))
            .map(|l| format!("{l}\n"))
            .collect(),
    );
}

/// The lock of every record file in `dir`: each query once (an error
/// when one has two outputs), each certificate row once, numbered within
/// its (test, claim, target, name) by its hash and rlimit (an error when
/// one certificate of one test has two rows).
pub fn merge(dir: &Path) -> Result<Lock, String> {
    let mut lock = Lock {
        solver: solver_line(),
        ..Lock::default()
    };
    let mut rows: BTreeMap<(String, String, String, String, Ref), CertRow> = BTreeMap::new();
    let mut files: Vec<_> = std::fs::read_dir(dir)
        .map_err(|e| format!("{}: {e}", dir.display()))?
        .filter_map(|e| Some(e.ok()?.path()))
        .filter(|p| p.extension().is_some_and(|x| x == "rows"))
        .collect();
    files.sort();
    for f in files {
        let text = std::fs::read_to_string(&f).map_err(|e| format!("{}: {e}", f.display()))?;
        // a query asked twice is written twice: one row (two outputs of
        // one query stay two rows, which parse refuses)
        let lines: std::collections::BTreeSet<&str> = text.lines().collect();
        let text: String = lines.into_iter().map(|l| format!("{l}\n")).collect();
        let one = crate::cert_lock::parse(&text).map_err(|e| format!("{}: {e}", f.display()))?;
        for (k, o) in one.queries {
            match lock.queries.get(&k) {
                Some(was) if *was != o => {
                    return Err(format!(
                        "{}@{}: two outputs: {:?} and {:?}",
                        k.0, k.1, was, o
                    ));
                }
                _ => _ = lock.queries.insert(k, o),
            }
        }
        for r in one.certs {
            let (t, c, g, n) = r.group();
            let key = (
                t.to_string(),
                c.to_string(),
                g.to_string(),
                n.to_string(),
                r.key.clone(),
            );
            match rows.get(&key) {
                Some(was) if *was != r => {
                    return Err(format!(
                        "{t} {c} {n} {}@{}: two rows: {} and {}",
                        r.key.0,
                        r.key.1,
                        was.status.word(),
                        r.status.word()
                    ));
                }
                _ => _ = rows.insert(key, r),
            }
        }
    }
    let mut last: Option<(String, String, String, String)> = None;
    let mut n = 0;
    for ((t, c, g, name, _), mut r) in rows {
        let group = Some((t, c, g, name));
        n = if group == last { n + 1 } else { 0 };
        last = group;
        r.ordinal = n;
        lock.certs.push(r);
    }
    Ok(lock)
}

/// How the lock `kept` differs from the lock `now` that a record run wrote
/// (the tool's `verify` and its reproduction, #562): empty when the two
/// texts are the same, byte for byte; else every row of one not in the
/// other (20 of each at most), or that the rows are the same in another
/// order. Every row counts: query rows, certificate rows and the header.
pub fn differences(kept: &str, now: &str) -> Vec<String> {
    if kept == now {
        return Vec::new();
    }
    let (a, b): (Vec<&str>, Vec<&str>) = (kept.lines().collect(), now.lines().collect());
    let only = |x: &[&str], y: &[&str], what: &str| -> Vec<String> {
        x.iter()
            .filter(|l| !y.contains(l))
            .take(20)
            .map(|l| format!("{what}: {l:.200}"))
            .collect()
    };
    let mut out = only(&a, &b, "kept, not given again");
    out.extend(only(&b, &a, "given now, not kept"));
    if out.is_empty() {
        out.push("the same rows, in another order or another line form".to_string());
    }
    out
}
