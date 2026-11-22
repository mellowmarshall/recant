//! The acceptance rule's order (`recant_opt::pass::pick`, issue #340):
//! candidates are sampled cheapest first and the first that passes is
//! kept, so the order changes only how many are sampled, never which one
//! is kept: the cheapest that agrees, improves and is accepted. `accept`
//! (the `rewrite` certificate under `recant ... --opt`) is asked only for
//! those that agree and improve, in that order.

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

/// What [`pick`] did: the name kept (or given for the log), whether it
/// is kept, the names sampled and the names `accept` was asked for, each
/// in order.
#[derive(Debug, PartialEq, Eq)]
struct Picked {
    best: Option<&'static str>,
    kept: bool,
    sampled: Vec<&'static str>,
    asked: Vec<&'static str>,
}

/// [`pick`] on `cands` against `before`, with `accept`.
fn run(cands: &[Cand], before: &Cost, accept: &dyn Fn(&str) -> bool) -> Picked {
    let (mut sampled, mut asked) = (Vec::new(), Vec::new());
    let (best, kept) = pick(
        cands.to_vec(),
        |c| c.1,
        before,
        &mut |c| {
            sampled.push(c.0);
            c.2
        },
        &mut |c| {
            asked.push(c.0);
            accept(c.0)
        },
    );
    Picked {
        best: best.map(|c| c.0),
        kept,
        sampled,
        asked,
    }
}

/// `best`, kept, the only one sampled and asked.
fn only(best: &'static str) -> Picked {
    Picked {
        best: Some(best),
        kept: true,
        sampled: vec![best],
        asked: vec![best],
    }
}

/// Every candidate taken.
fn all(_: &str) -> bool {
    true
}

/// Of two candidates that pass, the cheaper is kept, wherever it is in
/// the candidates' order, and the costlier is not sampled.
#[test]
fn of_two_that_pass_the_cheaper_is_kept_and_the_other_not_sampled() {
    let costly = ("costly", cost(8, 90), true);
    let cheap = ("cheap", cost(9, 60), true);
    assert_eq!(run(&[costly, cheap], &BEFORE, &all), only("cheap"));
    assert_eq!(run(&[cheap, costly], &BEFORE, &all), only("cheap"));
    // PISA-T instructions first, then R-MIR operations
    let fewer_ops = ("fewer_ops", cost(7, 60), true);
    assert_eq!(run(&[cheap, fewer_ops], &BEFORE, &all), only("fewer_ops"));
}

/// A candidate that improves comes before one that does not, even when
/// the one that does not has fewer PISA-T instructions (its R-MIR
/// operations rise).
#[test]
fn one_that_improves_comes_before_a_cheaper_one_that_does_not() {
    let improves = ("improves", cost(9, 100), true);
    let more_ops = ("more_ops", cost(12, 60), true);
    assert_eq!(run(&[more_ops, improves], &BEFORE, &all), only("improves"));
    assert_eq!(run(&[improves, more_ops], &BEFORE, &all), only("improves"));
}

/// When the backend refuses the module before, a candidate it compiles
/// comes before one it refuses: a refused module counts as the most
/// PISA-T instructions, not the fewest.
#[test]
fn with_no_pisa_count_before_one_that_compiles_comes_first() {
    let refused = Cost {
        rmir: 10,
        pisa: None,
    };
    let compiles = ("compiles", cost(9, 90), true);
    let also_refused = (
        "also_refused",
        Cost {
            rmir: 9,
            pisa: None,
        },
        true,
    );
    let both = [also_refused, compiles];
    assert_eq!(run(&both, &refused, &all), only("compiles"));
    assert_eq!(
        run(&[compiles, also_refused], &refused, &all),
        only("compiles")
    );
}

/// When the cheapest fails the sampled check, the next cheapest that
/// passes is kept, and `accept` is not asked for the one that failed.
#[test]
fn when_the_cheapest_fails_sampling_the_next_is_kept() {
    let wrong = ("wrong", cost(5, 40), false);
    let cheap = ("cheap", cost(9, 60), true);
    let costly = ("costly", cost(8, 90), true);
    assert_eq!(
        run(&[costly, cheap, wrong], &BEFORE, &all),
        Picked {
            best: Some("cheap"),
            kept: true,
            sampled: vec!["wrong", "cheap"],
            asked: vec!["cheap"],
        }
    );
}

/// Candidates of the same cost keep the candidates' order: the first
/// that passes is kept.
#[test]
fn ties_keep_the_candidates_order() {
    let a = ("a", cost(9, 60), true);
    let b = ("b", cost(9, 60), true);
    assert_eq!(run(&[a, b], &BEFORE, &all), only("a"));
    assert_eq!(run(&[b, a], &BEFORE, &all), only("b"));
}

/// A candidate `accept` refuses is passed over for the next cheapest
/// that improves; `accept` is asked in cost order, only for those that
/// pass sampling and improve, until one is taken.
#[test]
fn a_refused_candidate_gives_way_to_the_next_cheapest() {
    let wrong = ("wrong", cost(5, 40), false);
    let cheap = ("cheap", cost(9, 60), true);
    let costly = ("costly", cost(8, 90), true);
    let costliest = ("costliest", cost(8, 95), true);
    let worse = ("worse", cost(12, 100), true);
    let cands = [worse, costliest, costly, cheap, wrong];
    let not_cheap = |n: &str| n != "cheap";
    assert_eq!(
        run(&cands, &BEFORE, &not_cheap),
        Picked {
            best: Some("costly"),
            kept: true,
            sampled: vec!["wrong", "cheap", "costly"],
            asked: vec!["cheap", "costly"],
        }
    );
    // none taken: the cheapest that agrees is given for the log, not
    // kept, and the one that does not improve is sampled, not asked
    let none = |_: &str| false;
    assert_eq!(
        run(&cands, &BEFORE, &none),
        Picked {
            best: Some("cheap"),
            kept: false,
            sampled: vec!["wrong", "cheap", "costly", "costliest", "worse"],
            asked: vec!["cheap", "costly", "costliest"],
        }
    );
}

/// When none improves, the cheapest that passes is given for the log,
/// not kept, and none after it is sampled; when none passes, there is
/// nothing. `accept` is never asked.
#[test]
fn with_no_improvement_the_cheapest_that_passes_is_logged() {
    let worse = ("worse", cost(12, 100), true);
    let worst = ("worst", cost(12, 140), true);
    let wrong = ("wrong", cost(11, 100), false);
    let improving_but_wrong = ("improving_but_wrong", cost(9, 60), false);
    assert_eq!(
        run(&[worst, worse, wrong, improving_but_wrong], &BEFORE, &all),
        Picked {
            best: Some("worse"),
            kept: false,
            sampled: vec!["improving_but_wrong", "wrong", "worse"],
            asked: vec![],
        }
    );
    assert_eq!(
        run(&[wrong, improving_but_wrong], &BEFORE, &all),
        Picked {
            best: None,
            kept: false,
            sampled: vec!["improving_but_wrong", "wrong"],
            asked: vec![],
        }
    );
}
