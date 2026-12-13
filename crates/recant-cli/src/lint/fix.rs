use super::{Checked, Edit, Rule, idle, render::Report, rules};
use crate::args_lint::LintCmd;
use recant_ast::runs::{DEFAULT_BUDGET, DEFAULT_FUEL, Outcome, Run};
use recant_mir::interp::{Stop, run};
use recant_mir::ir::{Dir, FlagOp, Instr, Module};
use recant_mir::{lower, wf};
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
    options: &LintCmd,
    report: &mut Report,
) -> Option<String> {
    let filename = path.to_string_lossy();
    let mut src = Cow::Borrowed(original);
    loop {
        let mut candidates = rules::scan(path, &src, &checked);
        let mut edited = None;
        candidates
            .findings
            .retain(|finding| options.rules.contains(&finding.rule));
        let unused: Vec<_> = candidates
            .findings
            .iter()
            .filter(|f| f.rule == Rule::UnusedLocal)
            .map(|f| f.span)
            .collect();
        candidates
            .findings
            .retain(|f| f.rule != Rule::ManualUncompute || !unused.contains(&f.span));
        if options.fix || options.diff {
            for (i, finding) in candidates.findings.iter().enumerate() {
                let Some(edit) = &finding.edit else { continue };
                let next_src = edit.apply(&src);
                let Ok(next) = checked.recheck(path, &next_src, true) else {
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
                                    normalized == next.mir && verify_burn(&src, &checked, &next.mir)
                                })
                    }
                    Rule::UnusedLocal => {
                        (!checked.budgets_ok || next.budgets_ok)
                            && count_burns(&next.mir) <= count_burns(&checked.mir)
                            && verify_projected(&src, &checked, &next.mir)
                    }
                    Rule::ZeroUpdate
                    | Rule::InversePair
                    | Rule::RedundantRotate
                    | Rule::SelfSwap
                    | Rule::DoubleSwap
                    | Rule::RedundantMatchGuard
                    | Rule::RedundantAssert
                    | Rule::DoubleNegation
                    | Rule::ZeroShift
                    | Rule::EmptyWith
                    | Rule::IdentityOp
                    | Rule::RedundantBoolCmp
                    | Rule::IdempotentOp
                    | Rule::RedundantBoolLogic
                    | Rule::NoopConstAssign => {
                        (!checked.budgets_ok || next.budgets_ok)
                            && count_burns(&next.mir) <= count_burns(&checked.mir)
                            && verify_execution(&src, &checked, &next.mir, false)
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
            for finding in candidates
                .findings
                .into_iter()
                .chain(idle)
                .filter(|finding| options.rules.contains(&finding.rule))
            {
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

fn verify_burn(src: &str, original: &Checked, fixed: &Module) -> bool {
    if count_burns(fixed) >= count_burns(&original.mir) {
        return false;
    }
    verify_execution(src, original, fixed, true)
}

fn verify_execution(src: &str, original: &Checked, fixed: &Module, burn: bool) -> bool {
    let vectors: Result<Vec<Run>, String> = if original.library && crate::named_runs::has_named(src)
    {
        Err(crate::named_runs::NO_MAIN.into())
    } else {
        crate::named_runs::runs_prepared(src, &original.mir, original.layout.as_ref()).and_then(
            |rs| {
                (rs.iter())
                    .map(|r| r.filled(&original.mir.vars, original.memory))
                    .collect()
            },
        )
    };
    let (Ok(original), Ok(fixed), Ok(vectors)) =
        (wf::check(&original.mir), wf::check(fixed), vectors)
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
            burn,
        );
    }
    vectors
        .iter()
        .all(|v| execution_matches(&original, &fixed, &v.start, v.fuel, v.budget, Some(v), burn))
}

fn execution_matches(
    original: &wf::Checked,
    fixed: &wf::Checked,
    start: &[u32],
    fuel: u32,
    budget: u32,
    vector: Option<&Run>,
    burn: bool,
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
    (before == after || (burn && before == Err(Stop::Horizon) && recovers))
        && (vector.is_none() || recovers)
}

fn verify_projected(src: &str, original: &Checked, fixed: &Module) -> bool {
    if original.mir.vars == fixed.vars {
        return verify_execution(src, original, fixed, false);
    }
    if src.lines().any(|line| line.starts_with("// run:")) {
        return false;
    }
    let Some(map) = fixed
        .vars
        .iter()
        .map(|name| original.mir.vars.iter().position(|v| v == name))
        .collect::<Option<Vec<_>>>()
    else {
        return false;
    };
    let (Ok(original), Ok(fixed)) = (wf::check(&original.mir), wf::check(fixed)) else {
        return false;
    };
    let n = original.module().vars.len();
    let start = vec![0; n];
    let projected = vec![0; map.len()];
    let before = run(
        &original,
        Dir::Forward,
        DEFAULT_FUEL,
        DEFAULT_BUDGET,
        &start,
    );
    let after = run(
        &fixed,
        Dir::Forward,
        DEFAULT_FUEL,
        DEFAULT_BUDGET,
        &projected,
    );
    match (before, after) {
        (Ok(before), Ok(after)) => {
            let kept = (0..n).all(|i| map.contains(&i) || before[i] == start[i]);
            let projected_before: Vec<u32> = map
                .iter()
                .map(|&i| before[i])
                .chain(before[n..].iter().copied())
                .collect();
            kept && after == projected_before
                && run(&fixed, Dir::Backward, DEFAULT_FUEL, DEFAULT_BUDGET, &after)
                    .is_ok_and(|back| back == projected)
        }
        (Err(before), Err(after)) => before == after,
        _ => false,
    }
}
