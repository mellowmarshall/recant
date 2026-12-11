//! In-source budgets (#1104, #33 S5; Law L5; spec/lang/README.md,
//! Attributes): `#[budget(CLASS <= N, ...)]` before a procedure limits its
//! static worst-case event counts (`recant_mir::cost`), with no run. The
//! reader resolves each limit (`recant_syntax::attrs`); here each budget
//! becomes an entry-point budget ([`crate::energy_budget::Budget`]) of every
//! R-MIR procedure that is the procedure or a specialization of it (its
//! name, or `Contracted::origins`), so a budget on a parameterized
//! procedure holds at every call site. [`crate::energy_budget::check`]
//! judges it as it judges the budget file: `R-NRG-002` when the procedure
//! has no static worst case, `R-NRG-003` at the statement that takes a
//! class over its limit.
//!
//! `recant check` reports each refusal as a diagnostic ([`diagnostics`]);
//! `recant cost`, `recant build`, `recant harness` and `recant-energy-lock`
//! judge the in-source budgets with the budget file's ([`read`]). A lifted
//! program has no source and no in-source budget.

use crate::energy_budget::{self, Budget};
use crate::energy_programs::Costed;
use crate::exit::Exit;
use crate::stages::fail;
use recant_ast::contracts::Contracted;
use recant_ast::diag::Diagnostic;
use recant_ast::span::{Lines, Span};
use recant_mir::cost::class;
use recant_mir::lower::lower_contracted;
use recant_syntax::contracts;
use std::path::Path;

/// Whether `src` may hold an attribute: a program with no `#` and no
/// `import` has none.
pub fn may_have(src: &str) -> bool {
    src.contains('#') || src.contains("import")
}

/// The limits of one source line: the line, the first limit's span, and
/// each limit's class (its index in `CLASSES`) and value.
type Group = (usize, Span, Vec<(usize, u64)>);

/// The in-source budgets of `k` (the program `file`, source `src`) on the
/// procedures of `c`: one per procedure and source line of limits (one
/// `#[budget(...)]`, or the `import` of an imported procedure), with the
/// span of its first limit.
fn of(file: &str, src: &str, k: &Contracted, c: &Costed) -> Vec<(Budget, Span)> {
    let lines = Lines::new(src);
    let mut out = Vec::new();
    for pb in &k.budgets {
        let mut groups: Vec<Group> = Vec::new();
        for l in &pb.limits {
            let (Some(k), line) = (class(&l.class), lines.pos(l.span.start).line as usize) else {
                continue;
            };
            match groups.iter_mut().find(|g| g.0 == line) {
                Some(g) => g.2.push((k, l.limit)),
                None => groups.push((line, l.span, vec![(k, l.limit)])),
            }
        }
        let is = |name: &str| {
            name == pb.proc.text || k.origins.get(name).is_some_and(|o| *o == pb.proc.text)
        };
        for (_, name) in c.procs().filter(|(_, n)| is(n)) {
            for (line, span, limits) in &groups {
                let b = Budget {
                    program: c.id.clone(),
                    proc: name.to_string(),
                    limits: limits.clone(),
                    file: file.to_string(),
                    line: *line,
                };
                out.push((b, *span));
            }
        }
    }
    out
}

/// The in-source budgets of the native program `file`, costed as `c`;
/// none for a lifted program or one that does not check.
pub fn read(file: &str, c: &Costed) -> Vec<Budget> {
    let Some((src, _)) = c.source.as_ref().filter(|(s, _)| may_have(s)) else {
        return Vec::new();
    };
    match contracts::parse_file(Path::new(file), src) {
        Ok(k) => read_contracted(file, src, &k, c),
        Err(_) => Vec::new(),
    }
}

#[doc = "The in-source budgets of the already-parsed `k` (file `file`, source `src`) on `c`."]
pub(crate) fn read_contracted(file: &str, src: &str, k: &Contracted, c: &Costed) -> Vec<Budget> {
    if k.budgets.is_empty() {
        return Vec::new();
    }
    of(file, src, k, c).into_iter().map(|(b, _)| b).collect()
}

/// Check the in-source budgets of `k` against the already-lowered `c` in memory.
pub fn diagnostics_checked(
    file: &str,
    src: &str,
    k: &Contracted,
    c: &Costed,
) -> Result<Vec<Diagnostic>, Exit> {
    if k.budgets.is_empty() {
        return Ok(Vec::new());
    }
    let (bs, spans): (Vec<Budget>, Vec<Span>) = of(file, src, k, c).into_iter().unzip();
    let notes = energy_budget::check(c, &bs).map_err(|e| fail(Exit::Usage, e))?;
    Ok(notes
        .into_iter()
        .map(|n| {
            let at = bs.iter().position(|b| b.proc == n.proc);
            Diagnostic {
                code: n.code,
                span: n.span.or(at.map(|i| spans[i])).unwrap_or_default(),
                message: n.message,
                expected: Vec::new(),
            }
        })
        .collect())
}

/// `recant check`'s gate of the clean program `file` (`src`): each
/// refusal as a diagnostic, at its statement (else at its first budget), and
/// whether the program has an in-source budget.
pub fn diagnostics(file: &str, src: &str) -> Result<(Vec<Diagnostic>, bool), Exit> {
    if !may_have(src) {
        return Ok((Vec::new(), false));
    }
    let k = match contracts::parse_file(Path::new(file), src) {
        Ok(k) if !k.budgets.is_empty() => k,
        _ => return Ok((Vec::new(), false)),
    };
    let (id, _) = energy_budget::locate(file);
    let (m, map) = lower_contracted(&k).map_err(|_| Exit::Internal)?;
    let c = Costed::new(id, m, Some((src.to_owned(), map)));
    Ok((diagnostics_checked(file, src, &k, &c)?, true))
}
