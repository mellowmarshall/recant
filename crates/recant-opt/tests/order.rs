//! The acceptance rule's order (`recant_opt::pass::pick`, issue #340):
//! candidates are sampled cheapest first and the first that passes is
//! kept, so the order changes only how many are sampled, never which one
//! is kept: the cheapest that agrees, improves and is accepted.

use recant_opt::cost::Cost;
use recant_opt::pass::pick;

/// The module's cost before the region is rewritten.
const BEFORE: Cost = Cost {
    rmir: 10,
    pisa: Some(100),
};

/// A candidate: its name, its module's cost, and whether the sampled
/// check passes it.
type Cand = (&'static str, Cost, bool);

fn cost(rmir: usize, pisa: usize) -> Cost {
    Cost {
        rmir,
        pisa: Some(pisa),
    }
}

/// [`pick`] on `cands` with `accept`: the name kept (or given for the
/// log), whether it is kept, and the names sampled, in order.
fn run(
    cands: &[Cand],
    accept: &dyn Fn(&str) -> bool,
) -> (Option<&'static str>, bool, Vec<&'static str>) {
    let mut sampled = Vec::new();
    let (best, kept) = pick(
        cands.to_vec(),
        |c| c.1,
        &BEFORE,
        &mut |c| {
            sampled.push(c.0);
            c.2
        },
        &mut |c| accept(c.0),
    );
    (best.map(|c| c.0), kept, sampled)
}

/// Of two candidates that pass, the cheaper is kept, wherever it is in
/// the candidates' order, and the costlier is not sampled.
#[test]
fn of_two_that_pass_the_cheaper_is_kept_and_the_other_not_sampled() {
    let all = |_: &str| true;
    let costly = ("costly", cost(8, 90), true);
    let cheap = ("cheap", cost(9, 60), true);
    assert_eq!(
        run(&[costly, cheap], &all),
        (Some("cheap"), true, vec!["cheap"])
    );
    assert_eq!(
        run(&[cheap, costly], &all),
        (Some("cheap"), true, vec!["cheap"])
    );
    // PISA-T instructions first, then R-MIR operations
    let fewer_ops = ("fewer_ops", cost(7, 60), true);
    assert_eq!(
        run(&[cheap, fewer_ops], &all),
        (Some("fewer_ops"), true, vec!["fewer_ops"])
    );
}

/// When the cheapest fails the sampled check, the next cheapest that
/// passes is kept.
#[test]
fn when_the_cheapest_fails_sampling_the_next_is_kept() {
    let all = |_: &str| true;
    let wrong = ("wrong", cost(5, 40), false);
    let cheap = ("cheap", cost(9, 60), true);
    let costly = ("costly", cost(8, 90), true);
    assert_eq!(
        run(&[costly, cheap, wrong], &all),
        (Some("cheap"), true, vec!["wrong", "cheap"])
    );
}

/// Candidates of the same cost keep the candidates' order: the first
/// that passes is kept.
#[test]
fn ties_keep_the_candidates_order() {
    let all = |_: &str| true;
    let a = ("a", cost(9, 60), true);
    let b = ("b", cost(9, 60), true);
    assert_eq!(run(&[a, b], &all), (Some("a"), true, vec!["a"]));
    assert_eq!(run(&[b, a], &all), (Some("b"), true, vec!["b"]));
}

/// A candidate `accept` refuses is passed over for the next cheapest
/// that improves; `accept` is asked in cost order.
#[test]
fn a_refused_candidate_gives_way_to_the_next_cheapest() {
    let cheap = ("cheap", cost(9, 60), true);
    let costly = ("costly", cost(8, 90), true);
    let not_cheap = |n: &str| n != "cheap";
    assert_eq!(
        run(&[costly, cheap], &not_cheap),
        (Some("costly"), true, vec!["cheap", "costly"])
    );
    // none taken: the cheapest that agrees is given for the log, not kept
    let none = |_: &str| false;
    assert_eq!(
        run(&[costly, cheap], &none),
        (Some("cheap"), false, vec!["cheap", "costly"])
    );
}

/// When none improves, the cheapest that passes is given for the log,
/// not kept, and none after it is sampled; when none passes, there is
/// nothing.
#[test]
fn with_no_improvement_the_cheapest_that_passes_is_logged() {
    let all = |_: &str| true;
    let worse = ("worse", cost(12, 100), true);
    let worst = ("worst", cost(12, 140), true);
    let wrong = ("wrong", cost(11, 100), false);
    let improving_but_wrong = ("improving_but_wrong", cost(9, 60), false);
    assert_eq!(
        run(&[worst, worse, wrong, improving_but_wrong], &all),
        (
            Some("worse"),
            false,
            vec!["improving_but_wrong", "wrong", "worse"]
        )
    );
    assert_eq!(
        run(&[wrong, improving_but_wrong], &all),
        (None, false, vec!["improving_but_wrong", "wrong"])
    );
}
