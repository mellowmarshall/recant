//! `energy.lock` and its ratchet (#390, slice 1 of #24). The lock holds
//! each procedure's worst-case event counts (`recant_mir::cost`, which
//! states the classes) for the programs of [`crate::energy_programs`]. It
//! is generated (`recant-energy-lock`, run by scripts/generate/all.sh) and
//! never edited by hand: the counts come from the code, and the file is
//! their copy.
//!
//! **The format.** Comment lines start with `#`. Each other line is one
//! procedure: `PROGRAM PROCEDURE` and either the counts, one for each class
//! the columns line names ([`COLUMNS`]: every class of
//! `recant_mir::cost::CLASSES`, or [`parse`] refuses the lock), or
//! `unbounded` and the reason. Only the ratchet's base lock may name fewer
//! ([`parse_base`]): a class it does not name counts 0 there, so a base
//! written before a class was added reads with that class at 0. A bounded line may add a second column (#440): [`UNDER`] and as
//! many counts more,
//! the procedure's worst case under the lifter's entry contract
//! (`recant_mir::cost::under`), for a lifted `main` with a loop whose
//! pass count the lifter states (crates/recant-lift/src/trips.rs) and
//! recant-smt's `lift_trips` certificate proves. Budgets and the ratchet
//! read the general count only: [`parse`] gives it, and [`parse_under`]
//! gives the second column, for the reports.
//!
//! **The ratchet** ([`raises`], [`judge`]). Against the lock of the PR's
//! base, a PR may lower any count, drop a procedure, or give a bound to an
//! unbounded one, freely. A **raise** needs a declared line in the PR
//! body: a count that goes up, a bounded procedure that becomes unbounded,
//! or a procedure the base lock does not have (so a rename cannot hide a
//! raise). The lines are in the body's `## Energy Intent` section, in the
//! Contract Intent pattern:
//!
//! ```text
//! ## Energy Intent
//! - RAISE energy spec/lang/examples/dot_product.rc main (the copy is now two updates)
//! - RAISE energy spec/lang/examples/new.rc * (a new example)
//! ```
//!
//! `*` stands for every procedure of the program. Every `## Energy
//! Intent` section of the body counts, and a fenced block in it (an
//! example) never does. Each declared line must
//! cover a raise, and its reason must have at least [`MIN_WHY`]
//! characters. The section is not `## Contract Intent`: the playbook's
//! intent check reads that one, and it refuses a contract it does not know
//! (devtools' `pb_intent.NAMES`).

use recant_mir::cost::{CLASSES, Events, class};
use std::collections::BTreeMap;

/// The lock's place, from the repository root.
pub const PATH: &str = "energy.lock";

/// The body section of the declared raises.
pub const SECTION: &str = "## Energy Intent";

/// The word that starts a line's second column: the counts under the
/// entry contract.
pub const UNDER: &str = "contract";

/// The start of the comment line that names the classes of the counts.
pub const COLUMNS: &str = "# PROGRAM PROCEDURE ";

/// The shortest reason a declared line may give.
pub const MIN_WHY: usize = 5;

/// One procedure's locked worst case.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Entry {
    /// The counts.
    Bounded(Events),
    /// No worst case, and why.
    Unbounded(String),
}

/// A lock: each (program, procedure)'s entry.
pub type Lock = BTreeMap<(String, String), Entry>;

/// The second column: each (program, procedure)'s counts under the entry
/// contract, where it has them.
pub type Under = BTreeMap<(String, String), Events>;

/// The lock as its file holds it, with the second column `under`. A
/// second column on an unbounded procedure is not written: that line has
/// no general counts to stand beside (a loop that only the contract
/// bounds), and the ratchet and budgets read none there.
pub fn render(lock: &Lock, under: &Under) -> String {
    let classes = CLASSES.join(" ");
    let mut o = format!(
        "# GENERATED from crates/recant-mir/src/cost.rs by crates/recant-cli (recant-energy-lock); do not edit\n\
         # scripts/generate/all.sh regenerates it from the programs' R-MIR. The classes and the inference: crates/recant-mir/src/cost.rs;\n\
         # the programs, the format and the ratchet: crates/recant-cli/src/energy_programs.rs and src/energy_lock.rs.\n\
         # `{UNDER}`: the counts under the lifter's entry contract (#440); budgets and the ratchet read the general counts only.\n\
         {COLUMNS}{classes} [{UNDER} {classes}] | unbounded REASON\n"
    );
    let counts = |ev: &Events| ev.0.map(|n| n.to_string()).join(" ");
    for (key, e) in lock {
        let (prog, proc) = key;
        let rest = match (e, under.get(key)) {
            (Entry::Bounded(ev), None) => counts(ev),
            (Entry::Bounded(ev), Some(u)) => format!("{} {UNDER} {}", counts(ev), counts(u)),
            (Entry::Unbounded(why), _) => format!("unbounded {why}"),
        };
        o += &format!("{prog} {proc} {rest}\n");
    }
    o
}

/// Read a lock file: the general counts, the ones budgets and the ratchet
/// read (the second column is [`parse_under`]'s). Refused: a columns line
/// that does not name every class.
pub fn parse(text: &str) -> Result<Lock, String> {
    read(text, false).map(|(lock, _)| lock)
}

/// [`parse`] for the ratchet's base lock: a class its columns line does
/// not name counts 0.
pub fn parse_base(text: &str) -> Result<Lock, String> {
    read(text, true).map(|(lock, _)| lock)
}

/// The second column of a lock file, refused as [`parse`] refuses.
pub fn parse_under(text: &str) -> Result<Under, String> {
    read(text, false).map(|(_, under)| under)
}

/// The class index of each count, from the columns line of `text`
/// ([`COLUMNS`]); without one, `CLASSES`. Refused: a class not in
/// `CLASSES`, one named twice, and (unless `base`) a class not named.
fn columns(text: &str, base: bool) -> Result<Vec<usize>, String> {
    let Some(names) = text.lines().find_map(|l| l.strip_prefix(COLUMNS)) else {
        return Ok((0..CLASSES.len()).collect());
    };
    let mut ks = Vec::new();
    for name in names.split(' ').take_while(|w| !w.starts_with('[')) {
        let k = class(name).ok_or(format!("{PATH}: no class `{name}` in the columns line"))?;
        if ks.contains(&k) {
            return Err(format!("{PATH}: class `{name}` twice in the columns line"));
        }
        ks.push(k);
    }
    match CLASSES.iter().enumerate().find(|(k, _)| !ks.contains(k)) {
        Some((_, name)) if !base => Err(format!(
            "{PATH}: the columns line does not name class `{name}`"
        )),
        _ => Ok(ks),
    }
}

/// The counts of `text`, one for each class of `cols`.
fn counts(text: &str, cols: &[usize]) -> Option<Events> {
    let ns: Vec<u64> = text
        .split(' ')
        .map(str::parse)
        .collect::<Result<_, _>>()
        .ok()?;
    if ns.len() != cols.len() {
        return None;
    }
    let mut e = Events::default();
    for (k, n) in cols.iter().zip(ns) {
        e.0[*k] = n;
    }
    Some(e)
}

/// Read a lock file: both columns (`base`: [`parse_base`]'s rule).
fn read(text: &str, base: bool) -> Result<(Lock, Under), String> {
    let cols = columns(text, base)?;
    let of = |t: &str| counts(t, &cols);
    let mut lock = Lock::new();
    let mut under = Under::new();
    for (n, line) in text.lines().enumerate() {
        if line.trim().is_empty() || line.starts_with('#') {
            continue;
        }
        let bad = || {
            format!(
                "{PATH}:{}: not `PROGRAM PROCEDURE COUNTS [{UNDER} COUNTS]` or `... unbounded REASON`",
                n + 1
            )
        };
        let mut w = line.splitn(3, ' ');
        let (Some(prog), Some(proc), Some(rest)) = (w.next(), w.next(), w.next()) else {
            return Err(bad());
        };
        let key = (prog.to_string(), proc.to_string());
        let entry = match rest.strip_prefix("unbounded ") {
            Some(why) => Entry::Unbounded(why.to_string()),
            None => {
                let (general, second) = match rest.split_once(&format!(" {UNDER} ")) {
                    Some((g, u)) => (g, Some(of(u).ok_or_else(bad)?)),
                    None => (rest, None),
                };
                if let Some(u) = second {
                    under.insert(key.clone(), u);
                }
                Entry::Bounded(of(general).ok_or_else(bad)?)
            }
        };
        if lock.insert(key, entry).is_some() {
            return Err(format!("{PATH}:{}: {prog} {proc} twice", n + 1));
        }
    }
    Ok((lock, under))
}

/// A raise the ratchet needs a declared line for.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Raise {
    /// The program.
    pub program: String,
    /// The procedure.
    pub proc: String,
    /// What went up.
    pub what: String,
}

/// The raises from `base` to `head` (module doc).
pub fn raises(base: &Lock, head: &Lock) -> Vec<Raise> {
    let mut out = Vec::new();
    for ((prog, proc), now) in head {
        let what = match (base.get(&(prog.clone(), proc.clone())), now) {
            (None, _) => Some("a procedure the base lock does not have".to_string()),
            (Some(Entry::Bounded(_)), Entry::Unbounded(why)) => {
                Some(format!("bounded before, now unbounded: {why}"))
            }
            (Some(Entry::Bounded(was)), Entry::Bounded(is)) => {
                let up: Vec<String> = (0..CLASSES.len())
                    .filter(|k| is.0[*k] > was.0[*k])
                    .map(|k| format!("{} {} -> {}", CLASSES[k], was.0[k], is.0[k]))
                    .collect();
                (!up.is_empty()).then(|| up.join(", "))
            }
            (Some(Entry::Unbounded(_)), _) => None,
        };
        if let Some(what) = what {
            out.push(Raise {
                program: prog.clone(),
                proc: proc.clone(),
                what,
            });
        }
    }
    out
}

/// A declared raise: the program, the procedure (or `*`) and the reason.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Declared {
    /// The program.
    pub program: String,
    /// The procedure, or `*`.
    pub proc: String,
    /// The reason.
    pub why: String,
}

/// The declared lines of `body`'s [`SECTION`], and the lines in it that
/// are not one.
pub fn declared(body: &str) -> (Vec<Declared>, Vec<String>) {
    let (mut ok, mut bad) = (Vec::new(), Vec::new());
    let (mut inside, mut fenced) = (false, false);
    for line in body.lines().map(str::trim) {
        // a fenced block is an example, never a declaration
        if line.starts_with("```") || line.starts_with("~~~") {
            fenced = !fenced;
            continue;
        }
        if fenced {
            continue;
        }
        if line.starts_with('#') {
            // every `## Energy Intent` section counts; any other heading
            // ends one
            inside = line == SECTION;
            continue;
        }
        if !inside || line.is_empty() || line.starts_with("<!--") {
            continue;
        }
        let item = line
            .strip_prefix("- RAISE energy ")
            .and_then(|r| r.strip_suffix(')'))
            .and_then(|r| r.split_once(" ("))
            .and_then(|(item, why)| item.split_once(' ').map(|(p, q)| (p, q, why)));
        match item {
            Some((p, q, why)) if !q.contains(' ') && why.trim().len() >= MIN_WHY => {
                ok.push(Declared {
                    program: p.to_string(),
                    proc: q.to_string(),
                    why: why.trim().to_string(),
                })
            }
            _ => bad.push(line.to_string()),
        }
    }
    (ok, bad)
}

/// The ratchet's refusals of `raises` under `body`: each raise with no
/// declared line, each declared line that covers no raise, and each line
/// of the section that is not a declared line. None: the PR passes.
pub fn judge(raises: &[Raise], body: &str) -> Vec<String> {
    let (decls, bad) = declared(body);
    let covers =
        |d: &Declared, r: &Raise| d.program == r.program && (d.proc == "*" || d.proc == r.proc);
    let mut out: Vec<String> = bad
        .iter()
        .map(|l| format!("not a declared raise: \"{l}\"; write \"- RAISE energy PROGRAM PROCEDURE (why)\" under {SECTION}"))
        .collect();
    for r in raises
        .iter()
        .filter(|r| !decls.iter().any(|d| covers(d, r)))
    {
        out.push(format!(
            "{} {}: {}; a raise needs \"- RAISE energy {} {} (why)\" under {SECTION} in the PR body",
            r.program, r.proc, r.what, r.program, r.proc
        ));
    }
    for d in decls
        .iter()
        .filter(|d| !raises.iter().any(|r| covers(d, r)))
    {
        out.push(format!(
            "declared \"{} {}\" raises nothing: remove the line",
            d.program, d.proc
        ));
    }
    out
}
