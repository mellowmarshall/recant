//! The recursion rule's tighter form (#424; `recant_mir::cost::worst_dir`):
//! `(A − 1) · T + H` for a chain of at most `A` activations, `T` the
//! heaviest activation through a self call and `H` the heaviest of all,
//! on the #417 re-check's programs (crates/recant-cli/tests/cost/
//! base_heavy.rc, arm_heavy.rc) and one whose directions differ
//! (rec_back_heavy.rc), and the review's blame programs (loop_rec.rc,
//! loop_rec_round.rc, tail_after.rc). Runs meet the form exactly, a run
//! refutes the near miss `A · T`, budgets at the worst case pass and one
//! below are refused, the figures on the worst run add up to the worst
//! case, and the
//! PISA-T worst case (`recant_backend::worst`) has the same form.

use crate::cost::root;
use crate::cost_loops::fixture;
use crate::cost_recur::run;
use recant_backend::worst;
use recant_backend::{Target, compile_mem};
use recant_cli::energy_budget::{check, parse as budgets};
use recant_cli::energy_programs::Costed;
use recant_core_model::uop::Class;
use recant_mir::cost::{over, statements, worst_in};
use recant_mir::ir::Dir;
use recant_mir::wf;

/// The chain's bound: 2^32 activations.
const A: u64 = 1 << 32;

/// base_heavy: `T` is two updates (k -= 1, k += 1), `H` the base case's
/// four, so `r` is `2 · (2^32 − 1) + 4` updates each way (the old form
/// took `4 · 2^32`). A run from k = j makes j + 1 activations and takes
/// `2 · j + 4` updates, the form with `A = j + 1` exactly, either way;
/// that is more than `(j + 1) · T`, so the near miss `A · T` is refuted.
#[test]
fn a_base_case_counts_once() {
    let c = fixture("base_heavy");
    let want = 2 * (A - 1) + 4;
    for dir in [Dir::Forward, Dir::Backward] {
        let r = worst_in(&c.module, &c.costs, Some(0), dir).expect("bounded");
        assert_eq!(r.0[0], want, "{dir:?}: {r:?}");
    }
    let r = c.costs.procs[0].clone().expect("bounded");
    assert_eq!(r.0[0], want, "{r:?}");
    assert!(r.0[0] < 4 * A, "below the old form");
    // control: the self call's path has four (the guard's end, the call,
    // the arm's end, the join's end), as many as any, so 4 · 2^32
    assert_eq!(r.0[5], 4 * (A - 1) + 4, "{r:?}");
    for j in [0u32, 3, 9] {
        let dirs = [(Dir::Forward, [j, 0]), (Dir::Backward, [j, 4])];
        for (dir, start) in dirs {
            let (n, e, done) = run(&c, dir, &start, j + 3);
            assert!(done && n == j as usize + 1, "{j} {dir:?}: {n}");
            let j = u64::from(j);
            assert_eq!(e.0[0], 2 * j + 4, "{j} {dir:?}: {e:?}");
            assert!(e.0[0] > 2 * (j + 1), "{j} {dir:?}: A · T holds");
        }
    }
}

/// arm_heavy: `T` is two updates, `H` the arm of seven, so `r` is `2 ·
/// (2^32 − 1) + 7` (the old form took `7 · 2^32`). Runs take less: `b`
/// is never written, so a chain of two or more activations has b = 0 in
/// each and ends at the base case (no update): from k = j, 2 · j; with
/// b != 0, one activation of seven. The true worst case, `2 · (2^32 −
/// 1)`, is 7 less; a path alone does not see that every activation takes
/// the same arm.
#[test]
fn a_heavy_arm_counts_once() {
    let c = fixture("arm_heavy");
    let want = 2 * (A - 1) + 7;
    for dir in [Dir::Forward, Dir::Backward] {
        let r = worst_in(&c.module, &c.costs, Some(0), dir).expect("bounded");
        assert_eq!(r.0[0], want, "{dir:?}: {r:?}");
    }
    for j in [1u32, 3, 9] {
        let (n, e, done) = run(&c, Dir::Forward, &[j, 0, 0], j + 3);
        assert!(done && n == j as usize + 1, "{j}: {n}");
        assert_eq!(e.0[0], 2 * u64::from(j), "{j}: {e:?}");
        let (n, e, done) = run(&c, Dir::Forward, &[j, 0, 1], j + 3);
        assert!(done && n == 1 && e.0[0] == 7, "{j}: {n} {e:?}");
    }
}

/// A budget on `r` and on `main` of both programs, at the worst case and
/// one below it, in `data` and `control`: refused exactly below it. Every
/// update of `r` is on the worst run's two paths, so the `data` figures
/// of its statements add up to its worst case.
#[test]
fn a_budget_at_the_tighter_worst_case_holds() {
    for name in ["base_heavy", "arm_heavy"] {
        let c = fixture(name);
        for (p, proc) in [(Some(0), "r"), (None, "main")] {
            let w = c.costs.of(p).clone().expect("bounded");
            for (k, class) in [(0, "data"), (5, "control")] {
                for (limit, over) in [(w.0[k], false), (w.0[k] - 1, true)] {
                    let text = format!("{id} {proc} {class}<={limit}\n", id = c.id);
                    let b = budgets(&text, "b").expect("a budget");
                    let notes = check(&c, &b).expect("checked");
                    let got = notes.len();
                    assert_eq!(got, usize::from(over), "{name} {proc} {class}<={limit}");
                }
            }
        }
        let figures = statements(&c.module, &c.costs, Some(0));
        let data = figures
            .iter()
            .map(|(_, e)| e.clone().expect("bounded").0[0])
            .sum::<u64>();
        assert_eq!(Some(data), c.costs.procs[0].as_ref().ok().map(|e| e.0[0]));
    }
}

/// base_heavy with a base case of `n` updates.
fn base_case(n: usize) -> Costed {
    let id = "crates/recant-cli/tests/cost/base_heavy.rc";
    let src = std::fs::read_to_string(root().join(id)).expect("readable");
    let four = "    a += 1;\n".repeat(3) + "    a += 1\n";
    let more = "    a += 1;\n".repeat(n - 1) + "    a += 1\n";
    assert!(src.contains(&four), "{id}");
    let p = recant_syntax::parse(&src.replace(&four, &more)).expect("parses");
    let m = recant_mir::lower::lower(&p).expect("lowers");
    Costed::new(format!("{id} ({n} updates)"), m, None)
}

/// rec_back_heavy: forward `2 · (2^32 − 1) + 2` updates, backward `2 ·
/// (2^32 − 1) + 6` (its base case's else arm, which only a backward run
/// takes). The statements' figures follow the backward run, so their
/// updates add up to the worst case. A backward run from k = j, b = 1
/// makes j + 1 activations and stops in the last, after its six
/// updates: the outer ones stay inside their self calls, so it takes
/// one update in each (j) and six, a prefix of the form's run.
#[test]
fn the_figures_follow_the_heavier_direction() {
    let c = fixture("rec_back_heavy");
    for (dir, last) in [(Dir::Forward, 2), (Dir::Backward, 6)] {
        let r = worst_in(&c.module, &c.costs, Some(0), dir).expect("bounded");
        assert_eq!(r.0[0], 2 * (A - 1) + last, "{dir:?}: {r:?}");
    }
    let figures = statements(&c.module, &c.costs, Some(0));
    let data = figures
        .iter()
        .map(|(_, e)| e.clone().expect("bounded").0[0]);
    assert_eq!(data.sum::<u64>(), 2 * (A - 1) + 6);
    for j in [0u32, 3] {
        let (n, e, done) = run(&c, Dir::Backward, &[j, 0, 1], j + 3);
        assert!(!done && n == j as usize + 1, "{j}: {n}");
        assert_eq!(e.0[0], u64::from(j) + 6, "{j}: {e:?}");
    }
}

/// The data figures of `r` of `c`, by line, and their sum.
fn data_by_line(c: &Costed) -> (Vec<(String, u64)>, u64) {
    let figures = statements(&c.module, &c.costs, Some(0));
    let lines: Vec<(String, u64)> = figures
        .iter()
        .map(|(s, e)| (c.place(Some(0), *s), e.clone().expect("bounded").0[0]))
        .collect();
    let sum = lines.iter().map(|x| x.1).sum();
    (lines, sum)
}

/// loop_rec (#424 review): a loop of five passes before each self call.
/// The worst case is 13 · 2^32 updates; the figure of each update in the
/// loop is its passes in the worst run, 5 · 2^32 (the loop's run counts
/// them: four rounds and a last pass, in each of 2^32 activations), so
/// the data figures add up to the worst case. A run from k = j makes j +
/// 1 activations and 13 · j updates.
#[test]
fn a_loop_s_statements_count_their_passes() {
    let c = fixture("loop_rec");
    let w = c.costs.procs[0].clone().expect("bounded");
    assert_eq!(w.0[0], 13 * A, "{w:?}");
    let (lines, sum) = data_by_line(&c);
    for line in ["line 19", "line 20"] {
        let at = lines.iter().find(|x| x.0 == line).map(|x| x.1);
        assert_eq!(at, Some(5 * A), "{line}: {lines:?}");
    }
    assert_eq!(sum, w.0[0], "{lines:?}");
    for j in [1u32, 3] {
        let (n, e, done) = run(&c, Dir::Forward, &[j, 0, 0], j + 5);
        assert!(done && n == j as usize + 1, "{j}: {n}");
        assert_eq!(e.0[0], 13 * u64::from(j), "{j}: {e:?}");
    }
}

/// loop_rec_round: loop_rec with an update in the loop's return part,
/// which runs on the four rounds and not on the last pass. So the do
/// part's updates count 5 · 2^32, the loop part's 4 · 2^32, and the data
/// figures add up to the worst case, 17 · 2^32. A run from k = j takes
/// 17 · j updates.
#[test]
fn a_loop_s_last_pass_counts_once() {
    let c = fixture("loop_rec_round");
    let w = c.costs.procs[0].clone().expect("bounded");
    assert_eq!(w.0[0], 17 * A, "{w:?}");
    let (lines, sum) = data_by_line(&c);
    for (line, n) in [("line 18", 5 * A), ("line 19", 5 * A), ("line 21", 4 * A)] {
        let at = lines.iter().find(|x| x.0 == line).map(|x| x.1);
        assert_eq!(at, Some(n), "{line}: {lines:?}");
    }
    assert_eq!(sum, w.0[0], "{lines:?}");
    let (_, e, done) = run(&c, Dir::Forward, &[3, 0, 0], 8);
    assert!(done && e.0[0] == 51, "{e:?}");
}

/// tail_after (#424 review): the self call's path (five updates) is the
/// heaviest, so every activation of the worst run takes it: 5 · 2^32. The
/// base case's update is off that run and keeps one pass, so all the data
/// figures add up to 5 · 2^32 + 1, and those on the run (all but that
/// one) to the worst case. A run from k = j takes 5 · j + 1 updates.
#[test]
fn only_the_worst_run_s_figures_add_up() {
    let c = fixture("tail_after");
    let w = c.costs.procs[0].clone().expect("bounded");
    assert_eq!(w.0[0], 5 * A, "{w:?}");
    let (lines, sum) = data_by_line(&c);
    let base = lines.iter().find(|x| x.0 == "line 15").map(|x| x.1);
    assert_eq!(base, Some(1), "{lines:?}");
    assert_eq!(sum, w.0[0] + 1, "{lines:?}");
    let (n, e, done) = run(&c, Dir::Forward, &[3, 0], 6);
    assert!(done && n == 4 && e.0[0] == 16, "{n} {e:?}");
}

/// Where a budget is first passed follows the chain's run: the outer
/// activations' steps to the self call (`k -= 1`, 2^32 − 1 times), then
/// the last activation's base case, then their steps back (`k += 1`). So
/// `r` of base_heavy passes `data <= 2^32 − 1` at the base case's first
/// update (line 15), and `data <= 2^33 + 1` at the last `k += 1` (line
/// 22).
#[test]
fn a_budget_is_first_passed_in_the_chain_s_order() {
    let c = fixture("base_heavy");
    for (limit, line, sum) in [(A - 1, 15, A), (2 * A + 1, 22, 2 * A + 2)] {
        let at = over(&c.module, &c.costs, Some(0), 0, limit).expect("over");
        assert_eq!(c.place(Some(0), at.0), format!("line {line}"), "{limit}");
        assert_eq!(at.1, sum, "{limit}");
    }
    assert_eq!(over(&c.module, &c.costs, Some(0), 0, 2 * A + 2), None);
}

/// The PISA-T worst case has the same form. At PISA-T the self call's
/// path has 12 adder instructions (the core's `Class::Add`), so base
/// cases of 20 and 24 updates are the heaviest paths (28 and 32 adds:
/// the procedure's own code adds 8); they run once, so the two worst
/// cases differ by 4 adds once, not 4 · 2^32.
#[test]
fn the_pisa_worst_case_counts_a_base_case_once() {
    let weigh = |i| [u64::from(Class::of(i) == Class::Add)];
    let adds = |n: usize| {
        let c = base_case(n);
        let checked = wf::check(&c.module).expect("well formed");
        let p = compile_mem(&checked, 0).expect("compiles");
        let all = worst::targets(&p, &c.module, &weigh);
        let r = all
            .iter()
            .find(|(t, _)| *t == Target::Proc(0, Dir::Forward));
        let r = r.and_then(|r| r.1.clone().ok()).expect("bounded")[0];
        // and the R-MIR worst case: 2 · (2^32 − 1) + n updates
        let w = c.costs.procs[0].clone().expect("bounded");
        assert_eq!(w.0[0], 2 * (A - 1) + n as u64, "{n}");
        r
    };
    let (twenty, more) = (adds(20), adds(24));
    assert_eq!(more - twenty, 4, "{twenty} {more}");
    assert_eq!(twenty, 12 * (A - 1) + 28, "{twenty}");
}
