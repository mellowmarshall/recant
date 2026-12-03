use super::{Checked, Edit, Rule, idle, render::Report, rules};
use recant_mir::interp::{Stop, run};
use recant_mir::ir::{Dir, FlagOp, Instr, Module};
use recant_mir::{lower, wf};
use recant_syntax::runs::{DEFAULT_BUDGET, DEFAULT_FUEL, Outcome, Run, runs};
use std::borrow::Cow;
use std::path::Path;

impl Edit {
    pub(super) fn apply(&self, src: &str) -> String {
        let mut new = src.to_owned();
        new.replace_range(self.span.start..self.span.end, &self.replacement);
        new
    }
}

pub(super) fn lint(
    path: &Path,
    original: &str,
    mut checked: Checked,
    price: Option<&idle::Price>,
    fix: bool,
    report: &mut Report,
) -> Option<String> {
    let filename = path.to_string_lossy();
    let mut src = Cow::Borrowed(original);
    loop {
        let mut candidates = rules::scan(path, &src, &checked);
        let mut edited = None;
        if fix {
            for (i, finding) in candidates.findings.iter().enumerate() {
                let Some(edit) = &finding.edit else { continue };
                let next_src = edit.apply(&src);
                let Ok(next) = Checked::read(path, &next_src) else {
                    continue;
                };
                let valid = match finding.rule {
                    Rule::AvoidableBurn => {
                        (!checked.budgets_ok || next.budgets_ok)
                            && candidates
                                .burns
                                .get(&finding.span)
                                .and_then(|proof| proof.normalized(&checked.ast, finding.span))
                                .and_then(|program| lower::lower(&program).ok())
                                .is_some_and(|normalized| {
                                    normalized == next.mir
                                        && verify_burn(&src, &checked.mir, &next.mir)
                                })
                    }
                    _ => same_control_and_data(&checked, &next),
                };
                if valid {
                    edited = Some((i, next_src, next));
                    break;
                }
            }
        }
        let Some((i, next_src, next)) = edited else {
            let idle = price
                .into_iter()
                .flat_map(|price| idle::find(&checked, price));
            for finding in candidates.findings.into_iter().chain(idle) {
                report.push(&filename, &src, finding, false);
            }
            break;
        };
        report.push(&filename, &src, candidates.findings.swap_remove(i), true);
        src = Cow::Owned(next_src);
        checked = next;
    }
    match src {
        Cow::Borrowed(_) => None,
        Cow::Owned(fixed) => Some(fixed),
    }
}

pub(super) fn same_control_and_data(before: &Checked, after: &Checked) -> bool {
    before.mir == after.mir && (!before.budgets_ok || after.budgets_ok)
}

fn count_burns(m: &Module) -> usize {
    m.procs
        .iter()
        .chain([&m.main])
        .flat_map(|p| &p.blocks)
        .flat_map(|block| &block.body)
        .filter(|instr| {
            matches!(
                instr,
                Instr::Flag {
                    op: FlagOp::Burn,
                    ..
                }
            )
        })
        .count()
}

fn verify_burn(src: &str, original: &Module, fixed: &Module) -> bool {
    if count_burns(fixed) >= count_burns(original) {
        return false;
    }
    let (Ok(original), Ok(fixed), Ok(vectors)) = (wf::check(original), wf::check(fixed), runs(src))
    else {
        return false;
    };
    if vectors.is_empty() {
        let start = vec![0; original.module().vars.len()];
        return execution_matches(
            &original,
            &fixed,
            &start,
            DEFAULT_FUEL,
            DEFAULT_BUDGET,
            None,
        );
    }
    vectors
        .iter()
        .all(|v| execution_matches(&original, &fixed, &v.start, v.fuel, v.budget, Some(v)))
}

fn execution_matches(
    original: &wf::Checked,
    fixed: &wf::Checked,
    start: &[u32],
    fuel: u32,
    budget: u32,
    vector: Option<&Run>,
) -> bool {
    let before = run(original, Dir::Forward, fuel, budget, start);
    let after = run(fixed, Dir::Forward, fuel, budget, start);
    if before != after {
        return false;
    }
    if let Some(vector) = vector {
        let actual = match &after {
            Ok(end) => Outcome::Ok(end.clone()),
            Err(stop) => Outcome::Stop(stop.name().to_owned()),
        };
        if vector.want != actual {
            return false;
        }
    }
    let Ok(end) = after else { return true };
    let before = run(original, Dir::Backward, fuel, budget, &end);
    let after = run(fixed, Dir::Backward, fuel, budget, &end);
    if vector.is_some_and(|v| v.horizon) {
        return before == Err(Stop::Horizon) && after == before;
    }
    let recovers = after.as_deref() == Ok(start);
    (before == after || (before == Err(Stop::Horizon) && recovers))
        && (vector.is_none() || recovers)
}
