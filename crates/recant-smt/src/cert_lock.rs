//! The certificates lock, `certs.lock` (#556): every query that the
//! recorded suites ask the solver, with the solver's whole output, and
//! every certificate those suites decide, with its verdict. CI has no
//! solver: its Tier 2 tests run the suites' own code against the lock
//! ([`Replay`], a solver handle that answers only from the lock), so a
//! suite's expectation is checked on the recorded answers, and a query
//! whose text is not in the lock fails. The crate README (The
//! certificates lock) states what this proves and what it does not.
//!
//! **The format.** Comment lines start with `#`; the first is the
//! GENERATED marker, and the [`SOLVER`] line names the checker version
//! and the pinned solver the answers are of. Then one row per line, tab
//! separated, sorted:
//!
//! - `Q HASH RLIMIT OUTPUT`: a query, by the first 32 hex digits of the
//!   SHA-256 of its text, the rlimit it was asked at (the limit, part of
//!   the key), and the solver's whole output ([`escape`]d).
//! - `C TEST CLAIM TARGET NAME ORDINAL HASH@RLIMIT STATUS ASKED LEMMAS
//!   PARTS`: a certificate a suite test decided, by [`cert_hash`] (of its
//!   query and its lemmas) and the rlimit it was decided at. The key is
//!   (test, claim, target, name, ordinal): one test may decide several
//!   certificates of one name (near misses), numbered in the order of
//!   their hashes. `ASKED` is the queries its own decision read (query
//!   rows), `LEMMAS` its lemmas' rows, `PARTS` the rows its verdict was split into (`s:` the
//!   fallback by steps, `r:` a half, `c:` the halves' coverage); each a
//!   comma list of `HASH@RLIMIT`, or `-`. [`crate::cert_lock_rules`]
//!   checks that each status follows from them.
//!
//! The lock is written by `recant-certs-lock write` (with Z3; the record
//! run, [`crate::cert_lock_record`]), never by hand.

use crate::cert::{Certificate, Outcome};
use crate::cert_cache::CHECKER_VERSION;
use crate::{sha256, solver};
use std::collections::{BTreeMap, HashMap};

/// The lock's place, from the repository root.
pub const PATH: &str = "certs.lock";

/// The command that writes the lock (with Z3).
pub const WRITE: &str = "cargo run --locked -p recant-smt --bin recant-certs-lock -- write";

/// The recorded tests (#564): each solver test whose rows the lock
/// holds, by the `recant-smt` test binary that runs it and the name its
/// rows carry (a certificate row's `test`). The tool's no-solver check
/// refuses a row of a test not listed here and a listed test with no
/// row (`crate::cert_lock_rules::listed`); in Tier 2 one test of each
/// binary runs that binary's listed bodies with a replay that records and
/// compares their rows with the lock's (a Tier 1 test of each binary holds
/// its list of bodies to this one).
pub const RECORDED: &[(&str, &str)] = &[
    (
        "backend_audit",
        "whole_function_backend_certificates_agree_with_the_structural_check",
    ),
    (
        "backend_audit",
        "suite_whole_function_backend_certificates_agree",
    ),
    (
        "backend_audit",
        "whole_function_lift_certificates_agree_with_the_structural_check",
    ),
    (
        "backend_audit",
        "lift_sim_certificates_agree_with_the_structural_check",
    ),
    (
        "backend_audit",
        "gaps_whole_run_backend_certificates_agree_with_the_simulation_forms",
    ),
    (
        "certs",
        "lift_sim_tops::in_place_loops_inside_unrolled_ones_prove_in_lift_sim",
    ),
    (
        "certs",
        "lift_sim_tops::gcd_with_v_not_even_on_its_entry_edge_is_not_proved",
    ),
    (
        "certs",
        "lift_sim_tops::shift_in_loop_one_iteration_too_short_is_not_proved",
    ),
];

/// The first line: the GENERATED marker (the playbook's generations gate).
pub const MARKER: &str = "# GENERATED from crates/recant-smt/src/cert_lock.rs by crates/recant-smt (recant-certs-lock write, with Z3); do not edit";

/// The start of the line that names the solver the answers are of.
pub const SOLVER: &str = "# solver: ";

/// The checker version and the solver pin the answers are of: a lock of
/// another is stale.
pub fn solver_line() -> String {
    format!("checker {CHECKER_VERSION}, z3 {}", solver::pin())
}

/// A query's key in the lock: the first 32 hex digits of its SHA-256.
pub fn hash(query: &str) -> String {
    sha256::hex(query.as_bytes())[..32].to_string()
}

/// A certificate's key in the lock: the [`hash`] of its query's hash and
/// its lemmas' keys (a claim that lives in its lemmas, such as
/// `lift-struct`'s, has one short query text for every function).
pub fn cert_hash(c: &Certificate) -> String {
    let mut text = hash(&c.query);
    for l in &c.lemmas {
        text += &format!(" {}", cert_hash(l));
    }
    hash(&text)
}

/// The most bytes of a counterexample's values a query row keeps.
pub const MAX_VALUES: usize = 4096;

/// The start of the line that stands for the values a row does not keep.
const CUT: &str = "values sha256:";

/// `output`, as a query row keeps it: whole, or, when its values (the
/// text after its `(check-sat)` answers) pass [`MAX_VALUES`] bytes, its
/// answers and a line `values sha256:HASH COUNT` (the values' [`hash`]
/// and their count). The verify run compares that line too.
pub fn cut(output: &str) -> String {
    let answers = ["sat", "unsat", "unknown", "timeout"];
    let n = output
        .lines()
        .take_while(|l| answers.contains(&l.trim()))
        .map(|l| l.len() + 1)
        .sum::<usize>();
    let (head, values) = output.split_at(n.min(output.len()));
    if values.len() <= MAX_VALUES {
        return output.to_string();
    }
    let count = crate::model::responses(values).map_or(0, |rs| {
        rs.iter()
            .map(|r| match r {
                crate::model::Response::Values(v) => v.len(),
                crate::model::Response::Status(_) => 0,
            })
            .sum()
    });
    format!("{head}{CUT}{} {count}\n", hash(values))
}

/// The answers of a kept output, and whether it printed values (kept, or
/// cut: [`cut`]); `None` when it is not one the solver prints.
pub fn answers(output: &str) -> Option<(Vec<String>, bool)> {
    let (text, cut) = match output.find(CUT) {
        Some(at) => (&output[..at], true),
        None => (output, false),
    };
    let rs = crate::model::responses(text).ok()?;
    let values = cut
        || rs
            .iter()
            .any(|r| matches!(r, crate::model::Response::Values(_)));
    let st = rs
        .into_iter()
        .filter_map(|r| match r {
            crate::model::Response::Status(s) => Some(s),
            crate::model::Response::Values(_) => None,
        })
        .collect();
    Some((st, values))
}

/// When the replayed `output` of the model query `query` is a cut row:
/// the error a read of its values gives.
pub(crate) fn cut_of(query: &str, output: &str) -> Option<String> {
    let line = output.lines().find(|l| l.starts_with(CUT))?;
    Some(format!(
        "{PATH} keeps no values of the counterexample of query {} ({line}: more than {MAX_VALUES} bytes): a reader of its values needs its row kept whole; ask the solver for it (cargo test with Z3) or keep the row whole in the writer ({WRITE})",
        hash(query)
    ))
}

/// A certificate's verdict, as a row holds it.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Status {
    /// Proved.
    Proved,
    /// Refuted, with a counterexample.
    Refuted,
    /// Undecided.
    Undecided,
    /// The premises alone are `unsat`.
    Vacuous,
}

impl Status {
    /// The status of an outcome.
    pub fn of(o: &Outcome) -> Status {
        match o {
            Outcome::Proved => Status::Proved,
            Outcome::Refuted(_) => Status::Refuted,
            Outcome::Unknown(_) => Status::Undecided,
            Outcome::Vacuous => Status::Vacuous,
        }
    }

    /// Its word in the lock.
    pub fn word(self) -> &'static str {
        match self {
            Status::Proved => "proved",
            Status::Refuted => "refuted",
            Status::Undecided => "undecided",
            Status::Vacuous => "vacuous",
        }
    }

    fn read(w: &str) -> Option<Status> {
        [
            Status::Proved,
            Status::Refuted,
            Status::Undecided,
            Status::Vacuous,
        ]
        .into_iter()
        .find(|s| s.word() == w)
    }
}

/// A row's reference to a query or a certificate: its hash and rlimit.
pub type Ref = (String, u64);

/// A certificate row.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub struct CertRow {
    /// The suite test that decided it.
    pub test: String,
    /// Its claim (`cert::Claim`'s name).
    pub claim: String,
    /// The target of the IR the test reads.
    pub target: String,
    /// The certificate's name.
    pub name: String,
    /// Its place among the rows of the same test, claim, target and name.
    pub ordinal: usize,
    /// Its [`cert_hash`] and the rlimit it was decided at.
    pub key: Ref,
    /// Its verdict.
    pub status: Status,
    /// The queries its own decision read.
    pub asked: Vec<Ref>,
    /// Its lemmas' rows.
    pub lemmas: Vec<Ref>,
    /// The rows its verdict was split into, with their kind (`s`, `r`, `c`).
    pub parts: Vec<(char, Ref)>,
}

impl CertRow {
    /// The row's key, without the ordinal.
    pub fn group(&self) -> (&str, &str, &str, &str) {
        (&self.test, &self.claim, &self.target, &self.name)
    }
}

/// A lock.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Lock {
    /// The solver line ([`solver_line`]) it was written with.
    pub solver: String,
    /// Each query's output.
    pub queries: BTreeMap<Ref, String>,
    /// The certificate rows, sorted.
    pub certs: Vec<CertRow>,
}

/// `s` on one line: `\`, newline and tab escaped.
pub fn escape(s: &str) -> String {
    s.replace('\\', "\\\\")
        .replace('\n', "\\n")
        .replace('\t', "\\t")
}

/// The text [`escape`] escaped.
pub fn unescape(s: &str) -> String {
    let (mut out, mut it) = (String::new(), s.chars());
    while let Some(c) = it.next() {
        match (c, c == '\\') {
            (_, true) => match it.next() {
                Some('n') => out.push('\n'),
                Some('t') => out.push('\t'),
                Some(o) => out.push(o),
                None => out.push('\\'),
            },
            (c, false) => out.push(c),
        }
    }
    out
}

fn refs(r: &[Ref]) -> String {
    match r.is_empty() {
        true => "-".into(),
        false => r
            .iter()
            .map(|(h, l)| format!("{h}@{l}"))
            .collect::<Vec<_>>()
            .join(","),
    }
}

fn read_ref(s: &str) -> Option<Ref> {
    let (h, l) = s.split_once('@')?;
    if h.len() != 32 || !h.bytes().all(|b| b.is_ascii_hexdigit()) {
        return None;
    }
    Some((h.to_string(), l.parse().ok()?))
}

fn read_refs(s: &str) -> Option<Vec<Ref>> {
    match s {
        "-" => Some(Vec::new()),
        _ => s.split(',').map(read_ref).collect(),
    }
}

/// The lock's text: the header, then the query rows and the certificate
/// rows, each sorted.
pub fn render(lock: &Lock) -> String {
    let mut out = format!(
        "{MARKER}\n# The solver's answers to the certificates of the recorded suites, read by their Tier 2 replay (crates/recant-smt/README.md, The certificates lock).\n# Write it again with Z3: {WRITE}\n{SOLVER}{}\n",
        lock.solver
    );
    for ((h, l), o) in &lock.queries {
        out += &format!("Q\t{h}\t{l}\t{}\n", escape(o));
    }
    let mut certs = lock.certs.clone();
    certs.sort();
    for c in &certs {
        let parts = match c.parts.is_empty() {
            true => "-".to_string(),
            false => c
                .parts
                .iter()
                .map(|(k, (h, l))| format!("{k}:{h}@{l}"))
                .collect::<Vec<_>>()
                .join(","),
        };
        out += &format!(
            "C\t{}\t{}\t{}\t{}\t{}\t{}@{}\t{}\t{}\t{}\t{parts}\n",
            c.test,
            c.claim,
            c.target,
            c.name,
            c.ordinal,
            c.key.0,
            c.key.1,
            c.status.word(),
            refs(&c.asked),
            refs(&c.lemmas),
        );
    }
    out
}

fn read_cert(f: &[&str]) -> Option<CertRow> {
    let [
        test,
        claim,
        target,
        name,
        ordinal,
        key,
        status,
        asked,
        lemmas,
        parts,
    ] = f
    else {
        return None;
    };
    let parts = match *parts {
        "-" => Vec::new(),
        p => p
            .split(',')
            .map(|x| {
                let (k, r) = x.split_once(':')?;
                let k = k
                    .chars()
                    .next()
                    .filter(|k| "src".contains(*k) && k.len_utf8() == 1)?;
                Some((k, read_ref(r)?))
            })
            .collect::<Option<_>>()?,
    };
    Some(CertRow {
        test: test.to_string(),
        claim: claim.to_string(),
        target: target.to_string(),
        name: name.to_string(),
        ordinal: ordinal.parse().ok()?,
        key: read_ref(key)?,
        status: Status::read(status)?,
        asked: read_refs(asked)?,
        lemmas: read_refs(lemmas)?,
        parts,
    })
}

/// Read a lock's text; an error names the first line that is not a row.
pub fn parse(text: &str) -> Result<Lock, String> {
    let mut lock = Lock::default();
    for (n, line) in text.lines().enumerate() {
        let bad = || format!("{PATH}:{}: not a row: {line:.80}", n + 1);
        if let Some(s) = line.strip_prefix(SOLVER) {
            lock.solver = s.to_string();
            continue;
        }
        if line.starts_with('#') {
            continue;
        }
        let f: Vec<&str> = line.split('\t').collect();
        match f.split_first() {
            Some((&"Q", [h, l, o])) => {
                let key = read_ref(&format!("{h}@{l}")).ok_or_else(bad)?;
                if lock.queries.insert(key, unescape(o)).is_some() {
                    return Err(format!("{PATH}:{}: a second row of {h}@{l}", n + 1));
                }
            }
            Some((&"C", rest)) => lock.certs.push(read_cert(rest).ok_or_else(bad)?),
            _ => return Err(bad()),
        }
    }
    Ok(lock)
}

/// The answers of a lock, for a replay handle (`solver::Z3::replay`):
/// each query's output by its hash and rlimit.
#[derive(Debug)]
pub struct Replay {
    outputs: HashMap<Ref, String>,
}

impl Replay {
    /// The replay of the lock `text`; an error when it does not parse or
    /// is of another checker version or solver.
    pub fn of(text: &str) -> Result<Replay, String> {
        let lock = parse(text)?;
        if lock.solver != solver_line() {
            return Err(format!(
                "{PATH} is of `{}`, not `{}`: write it again with Z3: {WRITE}",
                lock.solver,
                solver_line()
            ));
        }
        Ok(Replay {
            outputs: lock.queries.into_iter().collect(),
        })
    }

    /// The recorded output of `query` at `rlimit`; a miss is an error,
    /// never an answer.
    pub(crate) fn output(&self, query: &str, rlimit: u64) -> Result<String, String> {
        let h = hash(query);
        self.outputs.get(&(h.clone(), rlimit)).cloned().ok_or_else(|| {
            format!(
                "{PATH} has no row for the query {h} at rlimit {rlimit}: a certificate's text is new or changed; write the lock again with Z3: {WRITE}"
            )
        })
    }
}
