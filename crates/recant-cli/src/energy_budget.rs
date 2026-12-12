//! Entry-point budgets (#390, part of #24): the only counts a person
//! sets. The owner edits the file [`PATH`]; it starts with no budget.
//! Each line names an entry point and a limit on some of its worst-case
//! event counts (`recant_mir::cost::CLASSES`):
//!
//! ```text
//! # PROGRAM PROCEDURE CLASS<=N [CLASS<=N ...]
//! spec/lang/examples/dot_product.rc main data<=12 erased_bits<=0
//! ```
//!
//! PROGRAM is the program's id in `energy.lock` (a native program's path
//! from the repository root, a lifted one's `CRATE_ROOT@PATH`). `recant
//! build` and `recant cost` find the repository root from the program's
//! own path ([`locate`]: the nearest directory above it that holds
//! [`PATH`]), so a program has one id however its path is spelled; they
//! read [`PATH`] there (or `--budgets FILE`), warn on a budget whose
//! program is not there, and refuse an entry point over its budget, as does
//! `recant-energy-lock` for every program the lock holds (so
//! scripts/generate/all.sh fails on one). An entry point with a budget
//! and no worst case is refused too: it cannot be shown within it.

use crate::energy_notes::{Note, words};
use crate::energy_programs::Costed;
use recant_ast::diag::Code;
use recant_mir::cost::{CLASSES, class, over};
use std::path::{Path, PathBuf};

/// The budget file's place, from the repository root.
pub const PATH: &str = "config/energy.budgets";

/// One entry point's budget.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Budget {
    /// The program's id.
    pub program: String,
    /// The procedure.
    pub proc: String,
    /// Each limited class (its index in `CLASSES`) and its limit.
    pub limits: Vec<(usize, u64)>,
    /// The budget file.
    pub file: String,
    /// Its line in the file.
    pub line: usize,
}

/// Read the text of the budget file `file`.
pub fn parse(text: &str, file: &str) -> Result<Vec<Budget>, String> {
    let mut out = Vec::new();
    for (n, line) in text.lines().enumerate() {
        let line = line.trim();
        if line.is_empty() || line.starts_with('#') {
            continue;
        }
        let bad = |what: &str| {
            format!(
                "{file}:{}: {what}; write `PROGRAM PROCEDURE CLASS<=N ...`",
                n + 1
            )
        };
        let mut w = line.split_whitespace();
        let (Some(program), Some(proc)) = (w.next(), w.next()) else {
            return Err(bad("no procedure"));
        };
        let mut limits = Vec::new();
        for item in w {
            let (c, v) = item
                .split_once("<=")
                .ok_or_else(|| bad(&format!("`{item}` is not CLASS<=N")))?;
            let k = class(c).ok_or_else(|| {
                bad(&format!(
                    "no class `{c}` (the classes: {})",
                    CLASSES.join(", ")
                ))
            })?;
            let v = v
                .parse()
                .map_err(|_| bad(&format!("`{v}` is not a count")))?;
            limits.push((k, v));
        }
        if limits.is_empty() {
            return Err(bad("no limit"));
        }
        out.push(Budget {
            program: program.to_string(),
            proc: proc.to_string(),
            limits,
            file: file.to_string(),
            line: n + 1,
        });
    }
    Ok(out)
}

/// The budgets of the file `path`; with `required` false, a missing file
/// has none.
pub fn read(path: &str, required: bool) -> Result<Vec<Budget>, String> {
    match std::fs::read_to_string(path) {
        Ok(t) => parse(&t, path),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound && !required => Ok(Vec::new()),
        Err(e) => Err(format!("{path}: {e}")),
    }
}

/// Where `b` is written: its file and line, or its file alone for a budget
/// a flag makes (line 0, as `--zero-burn`'s).
pub fn source(b: &Budget) -> String {
    if b.line == 0 {
        b.file.clone()
    } else {
        format!("{}:{}", b.file, b.line)
    }
}

/// The refusals of `c` under `budgets`: for each of its entry points
/// with a budget, an R-NRG-002 error when it has no worst case, and an
/// R-NRG-003 error per class over its limit, at the statement that takes
/// the count over on the run with the most of them (one R-NRG-002 per
/// procedure, however many budgets it has). A budget naming a procedure
/// `c` does not have is an `Err`.
pub fn check(c: &Costed, budgets: &[Budget]) -> Result<Vec<Note>, String> {
    let mut out: Vec<Note> = Vec::new();
    for b in budgets.iter().filter(|b| b.program == c.id) {
        let Some((p, _)) = c.procs().find(|(_, n)| *n == b.proc) else {
            return Err(format!(
                "{}: {} has no procedure `{}`",
                source(b),
                c.id,
                b.proc
            ));
        };
        let worst = match c.costs.of(p) {
            Ok(w) => *w,
            Err(_)
                if out
                    .iter()
                    .any(|n| n.code == Code::Unbounded && n.proc == b.proc) =>
            {
                continue;
            }
            Err(u) => {
                let msg = format!(
                    "`{}` has a budget ({}) and no worst case: {}: {}",
                    b.proc,
                    source(b),
                    c.place(p, u.site()),
                    u.reason(&c.module)
                );
                let mut n = Note::at(c, p, u.site(), Code::Unbounded, msg);
                n.error = true;
                out.push(n);
                continue;
            }
        };
        for &(k, limit) in &b.limits {
            if worst.0[k] <= limit {
                continue;
            }
            let Some((site, at)) = over(&c.module, &c.costs, p, k, limit) else {
                continue;
            };
            let msg = format!(
                "`{}` is over its budget {}<={limit} ({}): this statement takes {} to {at}; the worst case is {}",
                b.proc,
                CLASSES[k],
                source(b),
                CLASSES[k],
                words(&worst)
            );
            let mut n = Note::at(c, p, site, Code::OverBudget, msg);
            n.error = true;
            n.events = Some(worst);
            out.push(n);
        }
    }
    Ok(out)
}

/// The program's project root, or the nearest directory with the legacy
/// budget file, and its slash-separated path from that root. With neither,
/// the id is its absolute path.
pub fn locate(file: &str) -> (String, Option<PathBuf>) {
    let manifest = crate::project::for_file(file).ok().flatten();
    locate_with_manifest(file, manifest.as_ref())
}

pub(crate) fn locate_with_manifest(
    file: &str,
    manifest: Option<&recant_syntax::manifest::Manifest>,
) -> (String, Option<PathBuf>) {
    let abs = std::fs::canonicalize(file).unwrap_or_else(|_| PathBuf::from(file));
    locate_resolved(&abs, manifest)
}

pub(crate) fn locate_resolved(
    abs: &Path,
    manifest: Option<&recant_syntax::manifest::Manifest>,
) -> (String, Option<PathBuf>) {
    let root = manifest
        .map(recant_syntax::manifest::Manifest::root)
        .or_else(|| abs.ancestors().skip(1).find(|d| d.join(PATH).is_file()));
    match root {
        Some(r) => {
            let rel = abs.strip_prefix(r).unwrap_or(abs);
            (
                rel.to_string_lossy().replace('\\', "/"),
                Some(r.to_path_buf()),
            )
        }
        None => (abs.to_string_lossy().into_owned(), None),
    }
}

/// The budgets that name a program with no file under `root` (a lifted
/// one's crate root before its `@`): a misspelled program is never
/// checked, so it is warned of.
pub fn unmatched<'b>(budgets: &'b [Budget], root: &Path) -> Vec<&'b Budget> {
    let file = |b: &Budget| b.program.split('@').next().unwrap_or_default().to_string();
    budgets
        .iter()
        .filter(|b| !root.join(file(b)).is_file())
        .collect()
}
