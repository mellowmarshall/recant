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
//! build` and `recant cost` read the file (from the working directory, or
//! `--budgets FILE`) and refuse an entry point over its budget, as does
//! `recant-energy-lock` for every program the lock holds (so
//! scripts/generate/all.sh fails on one). An entry point with a budget
//! and no worst case is refused too: it cannot be shown within it.

use crate::energy_notes::{Note, words};
use crate::energy_programs::Costed;
use recant_mir::cost::{CLASSES, class, over};
use recant_syntax::diag::Code;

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
    /// Its line in the file.
    pub line: usize,
}

/// Read a budget file's text.
pub fn parse(text: &str) -> Result<Vec<Budget>, String> {
    let mut out = Vec::new();
    for (n, line) in text.lines().enumerate() {
        let line = line.trim();
        if line.is_empty() || line.starts_with('#') {
            continue;
        }
        let bad = |what: &str| {
            format!(
                "{PATH}:{}: {what}; write `PROGRAM PROCEDURE CLASS<=N ...`",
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
            line: n + 1,
        });
    }
    Ok(out)
}

/// The budgets of the file `path`; with `required` false, a missing file
/// has none.
pub fn read(path: &str, required: bool) -> Result<Vec<Budget>, String> {
    match std::fs::read_to_string(path) {
        Ok(t) => parse(&t),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound && !required => Ok(Vec::new()),
        Err(e) => Err(format!("{path}: {e}")),
    }
}

/// The refusals of `c` under `budgets`: for each of its entry points
/// with a budget, an R-NRG-002 error when it has no worst case, and an
/// R-NRG-003 error per class over its limit, at the statement that takes
/// the count over on the run with the most of them. A budget naming a
/// procedure `c` does not have is an `Err`.
pub fn check(c: &Costed, budgets: &[Budget]) -> Result<Vec<Note>, String> {
    let mut out = Vec::new();
    for b in budgets.iter().filter(|b| b.program == c.id) {
        let Some((p, _)) = c.procs().find(|(_, n)| *n == b.proc) else {
            return Err(format!(
                "{PATH}:{}: {} has no procedure `{}`",
                b.line, c.id, b.proc
            ));
        };
        let worst = match c.costs.of(p) {
            Ok(w) => *w,
            Err(u) => {
                let msg = format!(
                    "`{}` has a budget ({PATH}:{}) and no worst case: {}: {}",
                    b.proc,
                    b.line,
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
            let Some((site, at)) = over(&c.module, &c.costs, p, k, limit) else {
                continue;
            };
            let msg = format!(
                "`{}` is over its budget {}<={limit} ({PATH}:{}): this statement takes {} to {at}; the worst case is {}",
                b.proc,
                CLASSES[k],
                b.line,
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
